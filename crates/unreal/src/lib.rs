//! Hands clips over to Unreal Engine.
//!
//! `export` writes a folder: the character and each clip as GLB, `animwright.json` with everything
//! that a GLB cannot say (strikes, steps, montages), and a script that imports it all. The script
//! measures what Unreal made of it and leaves `imported.json`, which `imported` reads.

use std::fs;
use std::path::{Path, PathBuf};

use animwright_engines::shared::{MANIFEST, gather, list, write};
use anyhow::{Context, Result, bail};
use glam::DVec3;
use serde::Serialize;

pub use animwright_engines::shared::{Event, Imported, ImportedClip, Item, imported};

mod sprites;

pub use sprites::{SPRITE_SCRIPT_NAME, add_sprite_import, imported_sprites};

const SCRIPT: &str = include_str!("animwright_import.py");
pub const SCRIPT_NAME: &str = "animwright_import.py";

#[derive(Debug, Clone)]
pub struct Options {
    /// Unreal folder for the assets, such as `/Game/Animwright/Knight`. Named after the model if not given.
    pub to: Option<String>,
    /// Skeleton that is already in the Unreal project. Then only animations are imported.
    pub skeleton: Option<String>,
    /// Let the root bone carry a character that travels.
    pub root_motion: bool,
    /// Export clips that the person has not accepted too, as they are now.
    pub drafts: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { to: None, skeleton: None, root_motion: true, drafts: false }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Manifest {
    /// Tells apart the results of different exports.
    id: u64,
    to: String,
    character: String,
    model: String,
    /// Every joint of the model.
    bones: Vec<String>,
    /// Two opposite corners of the box around the model at rest, in centimetres.
    corners: [[f64; 3]; 2],
    skeleton: Option<String>,
    clips: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct Exported {
    pub folder: PathBuf,
    pub to: String,
    pub clips: Vec<Item>,
    /// Name and reason.
    pub skipped: Vec<(String, String)>,
    /// What was read otherwise than it was given.
    pub notes: Vec<String>,
}

/// Writes the folder. Without `clips` it takes every clip beside the character.
pub fn export(character_file: &Path, clips: &[PathBuf], out: &Path, options: &Options) -> Result<Exported> {
    let shared = animwright_engines::Options { root_motion: options.root_motion, drafts: options.drafts };
    let cast = gather(character_file, clips, &shared, |name| format!("A_{name}.glb"), unreal_place)?;
    let mut notes = Vec::new();
    let mut read = |given: &str| {
        unreal_path(given).map(|(path, note)| {
            notes.extend(note);
            path
        })
    };
    let to = match &options.to {
        Some(to) => read(to)?,
        None => format!("/Game/Animwright/{}", cast.name),
    };
    let skeleton = options.skeleton.as_deref().map(read).transpose()?;

    fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    let exporter = &cast.exporter;
    for (item, motion) in &cast.clips {
        write(out, &item.file, &exporter.clip(&item.name, motion, item.fps, item.root_motion))?;
    }
    let items: Vec<Item> = cast.clips.into_iter().map(|(item, _)| item).collect();
    let name = cast.name;
    let model = format!("SK_{name}.glb");
    write(out, &model, &exporter.character())?;
    let manifest = Manifest {
        id: animwright_project::now(),
        to: to.clone(),
        character: name,
        model,
        bones: exporter.joints().map(|(name, _)| name.to_owned()).collect(),
        corners: exporter.bounds().map(unreal_place),
        skeleton,
        clips: items.clone(),
    };
    write(out, MANIFEST, &serde_json::to_vec_pretty(&manifest)?)?;
    write(out, SCRIPT_NAME, SCRIPT.as_bytes())?;
    // Not `canonicalize`: on Windows it gives a path that file dialogs do not take.
    Ok(Exported { folder: std::path::absolute(out)?, to, clips: items, skipped: cast.skipped, notes })
}

/// Centimetres, with Unreal's axes.
fn unreal_place(v: DVec3) -> [f64; 3] {
    [v.x, -v.y, v.z].map(|n| (n * 1e4).round() / 100.0)
}

/// Every path in an Unreal project that comes from outside is read here.
/// Returns the path, and a note if it is not what was given.
fn unreal_path(given: &str) -> Result<(String, Option<String>)> {
    let recovered = before_the_shell(given, |folder| Path::new(&format!("{folder}/usr")).is_dir());
    let path = match &recovered {
        Some(path) => path.as_str(),
        // `//Game` is typed to stop Git Bash from rewriting. Other shells pass both slashes on.
        None if given.starts_with("//Game/") => &given[1..],
        None => given,
    };
    let path = path.trim_end_matches('/');
    let good = path.starts_with("/Game/")
        && path[1..]
            .split('/')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.'));
    if !good {
        if recovered.is_none() && on_a_drive(given) {
            bail!(
                "\"{given}\" is a Windows path, not a place in an Unreal project. Git Bash rewrites an argument \
                 that starts with / into such a path. Put MSYS_NO_PATHCONV=1 before the command, or write //Game/X \
                 instead of /Game/X"
            );
        }
        bail!("\"{path}\" is not a place in an Unreal project. Write it like /Game/Characters/Knight");
    }
    let path = path.to_owned();
    let note = recovered.as_ref().map(|_| {
        format!("\"{given}\" was read as {path}: Git Bash rewrites an argument that starts with / into a Windows path")
    });
    Ok((path, note))
}

/// Such as `C:/...` or `C:\...`.
fn on_a_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

/// Git Bash on Windows turns `/Game/X` into `C:/Program Files/Git/Game/X`. This gives back `/Game/X`.
///
/// The shell puts its own folder in front, and that folder has `usr` in it. So the `/Game/` right after
/// such a folder is where the written path starts, even if the path has another `Game` folder further on.
/// If no such folder is found, the last `/Game/` is taken, as the shell's folder may be inside a `Game` too.
fn before_the_shell(path: &str, is_shell_folder: impl Fn(&str) -> bool) -> Option<String> {
    if !on_a_drive(path) {
        return None;
    }
    let path = path.replace('\\', "/");
    let mut starts = path.match_indices('/').map(|(at, _)| at).filter(|&at| path[at..].starts_with("/Game/"));
    let last = starts.clone().next_back()?;
    let at = starts.find(|&at| is_shell_folder(&path[..at])).unwrap_or(last);
    Some(path[at..].to_owned())
}

impl Exported {
    pub fn summary(&self) -> String {
        let notes: String = self.notes.iter().map(|note| format!("note: {note}\n")).collect();
        format!(
            "{notes}{}\nIn Unreal, run {} (Tools > Execute Python Script). The assets go to {}.",
            list(&self.clips, &self.skipped, Some("montage")),
            self.folder.join(SCRIPT_NAME).display(),
            self.to
        )
    }
}

/// Everything that Unreal has imported from this folder, clips or sprites: whether all is well, and
/// what was found. Missing until a script has run on what the folder holds now.
pub fn result(folder: &Path) -> Result<Option<(bool, String)>> {
    let clips = if folder.join(MANIFEST).exists() { imported(folder)? } else { None };
    let sprites = imported_sprites(folder)?;
    let all: Vec<_> = clips
        .map(|c| (c.passed(), c.summary()))
        .into_iter()
        .chain(sprites.map(|s| (s.passed(), s.summary())))
        .collect();
    let text: Vec<_> = all.iter().map(|(_, text)| text.as_str()).collect();
    Ok((!all.is_empty()).then(|| (all.iter().all(|(ok, _)| *ok), text.join("\n"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(given: &str) -> String {
        unreal_path(given).unwrap().0
    }

    #[test]
    fn a_path_in_the_project_stays_as_it_is() {
        for path in ["/Game/Characters/Knight", "/Game/A/Game/B"] {
            assert_eq!(unreal_path(path).unwrap(), (path.to_owned(), None));
        }
        assert_eq!(unreal_path("/Game/Characters/").unwrap(), ("/Game/Characters".to_owned(), None));
        assert_eq!(unreal_path("//Game/Characters/Knight").unwrap(), ("/Game/Characters/Knight".to_owned(), None));
    }

    #[test]
    fn what_git_bash_rewrote_is_read_as_written() {
        for given in [
            "C:/Program Files/Git/Game/Characters/Knight",
            r"C:\Program Files\Git\Game\Characters\Knight",
            r"d:\msys64/Game\Characters/Knight/",
        ] {
            let (path, note) = unreal_path(given).unwrap();
            assert_eq!(path, "/Game/Characters/Knight", "{given}");
            let note = note.unwrap();
            assert!(note.contains(given) && note.contains("read as /Game/Characters/Knight"), "{note}");
        }
    }

    #[test]
    fn of_two_game_folders_the_one_after_the_shell_counts() {
        let shell = |root: &'static str| move |folder: &str| folder == root;
        let inside = "C:/Git/Game/Mods/Game/Knight";
        assert_eq!(before_the_shell(inside, shell("C:/Git")).unwrap(), "/Game/Mods/Game/Knight");
        let outside = "D:/Game/Git/Game/Knight";
        assert_eq!(before_the_shell(outside, shell("D:/Game/Git")).unwrap(), "/Game/Knight");
        assert_eq!(before_the_shell("C:/Git/Game/Game/Knight", shell("C:/Git")).unwrap(), "/Game/Game/Knight");
        // With no such folder on this computer, the last one.
        assert_eq!(read(outside), "/Game/Knight");
        assert_eq!(read("C:/Git/Game/Game/Knight"), "/Game/Knight");
    }

    #[test]
    fn a_windows_path_without_game_says_what_to_do() {
        for given in ["C:/Program Files/Git/", r"C:\Program Files\Git\Content\Knight", "C:/Program Files/Git/Game"] {
            let said = unreal_path(given).unwrap_err().to_string();
            assert!(said.contains(given) && said.contains("MSYS_NO_PATHCONV=1") && said.contains("//Game/X"), "{said}");
        }
    }

    #[test]
    fn wrong_paths_are_still_refused() {
        for given in [
            "/Engine/Knight",
            "Game/Knight",
            "/Game",
            "/Game/My Knight",
            "/Game//Knight",
            "///Game/Knight",
            r"/Game/A\B",
            "C:/Program Files/Git/Game/My Knight",
            "C:/Program Files/Git/Game/",
        ] {
            let said = unreal_path(given).unwrap_err().to_string();
            assert!(said.contains("is not a place in an Unreal project") && !said.contains("MSYS"), "{said}");
        }
    }
}
