//! What the window and the agents share about a folder of clips.
//!
//! The agent's MCP server and the window are separate programs that may start and stop at any
//! time, so they meet in files under `.animwright`, beside the character.

pub mod shelf;

use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const DATA: &str = ".animwright";
/// What that folder was called before version 0.2.
const OLD_DATA: &str = ".aviato";
pub const CHARACTER: &str = "character.toml";

/// The character's file, when the folder that holds it was named instead.
pub fn character_file(path: &Path) -> PathBuf {
    if path.is_dir() { path.join(CHARACTER) } else { path.to_owned() }
}

#[derive(Debug, Clone)]
pub struct Project {
    root: PathBuf,
}

/// Who made a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    Agent,
    Person,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub number: u32,
    /// Milliseconds since 1970.
    pub at: u64,
    pub by: Author,
    /// What was seen and changed.
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub versions: Vec<Version>,
    pub accepted: Option<u32>,
}

/// A remark of the person at one moment of a clip.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mark {
    #[serde(default)]
    pub id: u32,
    pub clip: String,
    pub frame: usize,
    /// Engine name of a body part, or "weapon". Without it the remark is about the whole pose.
    pub part: Option<String>,
    /// Phase of the key at that frame, so that the remark still makes sense if the key moves.
    pub phase: Option<String>,
    pub text: String,
    /// What the agent did about it. Set when the remark is closed.
    #[serde(default)]
    pub answer: Option<String>,
}

/// The latest thing an agent did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Activity {
    pub at: u64,
    pub agent: String,
    pub tool: String,
    pub clip: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Variants {
    pub clip: String,
    /// Version of the clip that they were made from.
    pub from: Option<u32>,
    pub tried: usize,
    pub passed: usize,
    pub items: Vec<VariantFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariantFile {
    pub file: PathBuf,
    /// Name and value of everything that was varied.
    pub values: Vec<(String, f64)>,
    /// Why the person turned it down.
    #[serde(default)]
    pub rejected: Option<String>,
}

/// One thing that the person likes or does not like in motion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Taste {
    pub liked: bool,
    pub text: String,
}

impl Project {
    /// `root` is the folder that holds `character.toml`.
    pub fn open(root: &Path) -> Result<Self> {
        let project = Self::glance(root)?;
        let (old, new) = (project.root.join(OLD_DATA), project.root.join(DATA));
        if old.is_dir()
            && !new.exists()
            && let Err(error) = fs::rename(&old, &new)
            // The window and an agent may open the folder at the same moment.
            && !new.exists()
        {
            return Err(error).with_context(|| format!("cannot rename {} to {DATA}", old.display()));
        }
        Ok(project)
    }

    /// Like `open`, for a look at the clips: a folder from an older version stays as it is.
    pub fn glance(root: &Path) -> Result<Self> {
        let root = dunce::canonicalize(root).with_context(|| format!("cannot open {}", root.display()))?;
        if !root.join(CHARACTER).is_file() {
            bail!("{} has no {CHARACTER}", root.display());
        }
        Ok(Self { root })
    }

    /// The project of a character file, unless that file has another name.
    pub fn of_character(character: &Path) -> Option<Self> {
        let path = dunce::canonicalize(character).ok()?;
        (path.file_name()? == CHARACTER).then(|| Self { root: path.parent().unwrap_or(Path::new("")).to_owned() })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn character(&self) -> PathBuf {
        self.root.join(CHARACTER)
    }

    /// Clips in the folder and in its `clips` subfolder, by name. Broken clips are listed too, also one
    /// that is only half written: whoever reads it says what is wrong with it.
    pub fn clips(&self) -> Result<Vec<String>> {
        let mut found = Vec::new();
        for (folder, prefix) in [(self.root.clone(), ""), (self.root.join("clips"), "clips/")] {
            let Ok(entries) = fs::read_dir(&folder) else { continue };
            for entry in entries {
                let path = entry?.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if name.ends_with(".toml") && path.is_file() && (!prefix.is_empty() || is_clip(name, &path)) {
                    found.push(format!("{prefix}{name}"));
                }
            }
        }
        found.sort();
        Ok(found)
    }

    /// Name of a clip file inside the project, as used in all the calls below.
    pub fn clip_name(&self, path: &Path) -> Option<String> {
        let path = dunce::canonicalize(path).ok()?;
        let inside = path.strip_prefix(&self.root).ok()?;
        let parts: Vec<_> = inside.components().map(|c| c.as_os_str().to_str()).collect::<Option<_>>()?;
        (parts.len() == 1 || (parts.len() == 2 && parts[0] == "clips")).then(|| parts.join("/"))
    }

    pub fn clip_path(&self, clip: &str) -> Result<PathBuf> {
        let path = Path::new(clip);
        if !clip.ends_with(".toml") || !path.components().all(|c| matches!(c, Component::Normal(_))) {
            bail!("\"{clip}\" is not a clip of this project");
        }
        Ok(self.root.join(path))
    }

    pub fn history(&self, clip: &str) -> Result<History> {
        self.read(&self.history_folder(clip)?.join("versions.json"))
    }

    pub fn version_path(&self, clip: &str, number: u32) -> Result<PathBuf> {
        Ok(self.history_folder(clip)?.join(format!("{number}.toml")))
    }

    /// Keeps the clip as it is now. Returns its version, which is an earlier one if nothing changed.
    pub fn record(&self, clip: &str, by: Author, note: &str) -> Result<u32> {
        let text = fs::read_to_string(self.clip_path(clip)?).with_context(|| format!("cannot read {clip}"))?;
        self.locked(|| self.add_version(clip, &text, by, note))
    }

    /// Puts an earlier version, or a variant, in place of the clip.
    pub fn replace(&self, clip: &str, with: &Path, by: Author, note: &str) -> Result<u32> {
        let text = fs::read_to_string(with).with_context(|| format!("cannot read {}", with.display()))?;
        let path = self.clip_path(clip)?;
        self.locked(|| {
            // The clip may hold work that nobody has looked at yet.
            if let Ok(current) = fs::read_to_string(&path) {
                self.add_version(clip, &current, Author::Agent, "")?;
            }
            write(&path, text.as_bytes())?;
            self.add_version(clip, &text, by, note)
        })
    }

    pub fn accept(&self, clip: &str, version: Option<u32>) -> Result<()> {
        self.locked(|| {
            let mut history = self.history(clip)?;
            history.accepted = version;
            self.write(&self.history_folder(clip)?.join("versions.json"), &history)
        })
    }

    pub fn marks(&self) -> Result<Vec<Mark>> {
        self.read(&self.data().join("marks.json"))
    }

    pub fn add_mark(&self, mut mark: Mark) -> Result<u32> {
        self.locked(|| {
            let mut marks = self.marks()?;
            mark.id = marks.iter().map(|m| m.id).max().unwrap_or(0) + 1;
            let id = mark.id;
            marks.push(mark);
            self.write(&self.data().join("marks.json"), &marks)?;
            Ok(id)
        })
    }

    pub fn remove_mark(&self, id: u32) -> Result<()> {
        self.locked(|| {
            let mut marks = self.marks()?;
            marks.retain(|m| m.id != id);
            self.write(&self.data().join("marks.json"), &marks)
        })
    }

    pub fn answer_mark(&self, id: u32, answer: &str) -> Result<Mark> {
        self.locked(|| {
            let mut marks = self.marks()?;
            let Some(mark) = marks.iter_mut().find(|m| m.id == id) else { bail!("there is no mark {id}") };
            mark.answer = Some(answer.to_owned());
            let answered = mark.clone();
            self.write(&self.data().join("marks.json"), &marks)?;
            Ok(answered)
        })
    }

    pub fn activity(&self) -> Result<Activity> {
        self.read(&self.data().join("activity.json"))
    }

    pub fn report_activity(&self, agent: &str, tool: &str, clip: Option<String>, note: &str) -> Result<()> {
        let activity = Activity { at: now(), agent: agent.into(), tool: tool.into(), clip, note: note.into() };
        self.locked(|| self.write(&self.data().join("activity.json"), &activity))
    }

    /// Whether the person asked the agent to stop after its current step.
    pub fn on_hold(&self) -> bool {
        self.data().join("hold").exists()
    }

    pub fn hold(&self, on: bool) -> Result<()> {
        let path = self.data().join("hold");
        self.locked(|| match on {
            true => write(&path, b""),
            false if path.exists() => Ok(fs::remove_file(&path)?),
            false => Ok(()),
        })
    }

    /// Tells the agents that the person sees this character now.
    pub fn report_shown(&self) -> Result<()> {
        self.write(&self.data().join("shown.json"), &now())
    }

    /// When the window opened this character the last time, or 0.
    pub fn shown(&self) -> Result<u64> {
        self.read(&self.data().join("shown.json"))
    }

    /// Copies everything to a new folder.
    pub fn copy_to(&self, folder: &Path) -> Result<()> {
        if folder.starts_with(&self.root) {
            bail!("{} is inside the character's own folder", folder.display());
        }
        copy(&self.root, folder)
    }

    /// Leaves word for an agent that goes on in this folder although the person works in another now.
    pub fn report_moved(&self, folder: &Path) -> Result<()> {
        self.write(&self.data().join("moved.json"), &Some(folder))
    }

    /// Where the person keeps the character now, if not here.
    pub fn moved(&self) -> Option<PathBuf> {
        self.read::<Option<PathBuf>>(&self.data().join("moved.json")).ok()?.filter(|f| f.join(CHARACTER).is_file())
    }

    pub fn variants(&self, clip: &str) -> Result<Option<Variants>> {
        self.read(&self.variants_path(clip)?)
    }

    pub fn set_variants(&self, variants: &Variants) -> Result<()> {
        self.locked(|| self.write(&self.variants_path(&variants.clip)?, variants))
    }

    pub fn taste(&self) -> Result<Vec<Taste>> {
        self.read(&self.data().join("taste.json"))
    }

    pub fn set_taste(&self, change: impl FnOnce(&mut Vec<Taste>)) -> Result<()> {
        self.locked(|| {
            let mut taste = self.taste()?;
            change(&mut taste);
            self.write(&self.data().join("taste.json"), &taste)
        })
    }

    fn data(&self) -> PathBuf {
        self.root.join(DATA)
    }

    fn history_folder(&self, clip: &str) -> Result<PathBuf> {
        self.clip_path(clip)?;
        Ok(self.data().join("history").join(clip.trim_end_matches(".toml")))
    }

    fn variants_path(&self, clip: &str) -> Result<PathBuf> {
        self.clip_path(clip)?;
        Ok(self.data().join("variants").join(format!("{}.json", clip.trim_end_matches(".toml"))))
    }

    fn add_version(&self, clip: &str, text: &str, by: Author, note: &str) -> Result<u32> {
        let mut history = self.history(clip)?;
        if let Some(last) = history.versions.last_mut()
            && fs::read_to_string(self.version_path(clip, last.number)?).is_ok_and(|t| t == text)
        {
            let number = last.number;
            if last.note.is_empty() && !note.is_empty() {
                last.note = note.to_owned();
                last.by = by;
                self.write(&self.history_folder(clip)?.join("versions.json"), &history)?;
            }
            return Ok(number);
        }
        let number = history.versions.last().map_or(1, |v| v.number + 1);
        write(&self.version_path(clip, number)?, text.as_bytes())?;
        history.versions.push(Version { number, at: now(), by, note: note.to_owned() });
        self.write(&self.history_folder(clip)?.join("versions.json"), &history)?;
        Ok(number)
    }

    /// Runs a change while no other program changes the same files.
    fn locked<T>(&self, change: impl FnOnce() -> Result<T>) -> Result<T> {
        let folder = self.data();
        fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
        let lock = File::create(folder.join("lock"))?;
        lock.lock()?;
        change()
    }

    fn read<T: DeserializeOwned + Default>(&self, path: &Path) -> Result<T> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{} is damaged", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    fn write(&self, path: &Path, value: &impl Serialize) -> Result<()> {
        write(path, &serde_json::to_vec_pretty(value)?)
    }
}

/// Whether a TOML file beside the character is meant to be a clip. Everything in `clips` is.
fn is_clip(name: &str, path: &Path) -> bool {
    if name == CHARACTER || name == "sprites.toml" || name.ends_with(".rig.toml") {
        return false;
    }
    let Ok(text) = fs::read_to_string(path) else { return true };
    let starts = |words: &[&str]| text.lines().any(|line| words.iter().any(|w| line.trim_start().starts_with(w)));
    match toml::from_str::<toml::Table>(&text) {
        // A file with nothing in it is one that is being written.
        Ok(table) => text.trim().is_empty() || table.contains_key("key") || table.contains_key("frames"),
        // Not the job of `align`, which names its pictures.
        Err(_) => starts(&["[[key]]"]) || !starts(&["images", "sheet"]),
    }
}

/// Replaces a file in one step, so that a reader never sees half of it.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().context("a file needs a folder")?;
    fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let temporary = path.with_extension(format!("new{}", std::process::id()));
    fs::write(&temporary, bytes)
        .and_then(|()| fs::rename(&temporary, path))
        .with_context(|| format!("cannot write {}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).with_context(|| format!("cannot create {}", to.display()))?;
    for entry in fs::read_dir(from).with_context(|| format!("cannot open {}", from.display()))? {
        let entry = entry?;
        let (old, new) = (entry.path(), to.join(entry.file_name()));
        // What a link leads to is not part of the character.
        match entry.file_type()? {
            kind if kind.is_dir() => copy(&old, &new)?,
            kind if kind.is_file() && entry.file_name() != "lock" => {
                fs::copy(&old, &new).with_context(|| format!("cannot copy {}", old.display()))?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_that_cannot_be_read_is_listed_all_the_same() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("clips")).unwrap();
        let put = |name: &str, text: &[u8]| fs::write(folder.path().join(name), text).unwrap();
        put(CHARACTER, b"model = 'a.glb'");
        put("good.toml", b"name = 'good'\nframes = 4\n[[key]]\nframe = 0\n");
        // Cut off in the middle of being written, or just begun.
        put("begun.toml", b"name = \"wal");
        put("empty.toml", b"");
        put("short.toml", b"name = 'x'\nframes = 4\n");
        put("bytes.toml", &[0xff, 0xfe, 0x00]);
        put("clips/anything.toml", b"name = 'y'\n");
        // Other files of a character are no clips.
        put("sprites.toml", b"size = 64\n");
        put("hero.rig.toml", b"model = \"a");
        put("job.toml", b"name = 'walk'\nimages = ['a.png']\n");
        put("broken-job.toml", b"name = 'walk'\nsheet = \"a");
        put("notes.toml", b"title = 'mine'\n");
        let clips = Project::open(folder.path()).unwrap().clips().unwrap();
        assert_eq!(clips, ["begun.toml", "bytes.toml", "clips/anything.toml", "empty.toml", "good.toml", "short.toml"]);
    }
}
