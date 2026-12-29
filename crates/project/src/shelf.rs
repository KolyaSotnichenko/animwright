//! What agents made lately and where, so that the window can offer it although it has never opened it.
//!
//! A character in a folder that goes away, such as an agent's throwaway test, is offered only when
//! the agent asked for the person to see it.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{CHARACTER, now, write};

/// The window's own folder has this name too.
pub const IDENTIFIER: &str = "app.animwright.desktop";
const MOST: usize = 12;

/// A character that an agent worked on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub root: PathBuf,
    /// Milliseconds since 1970.
    pub at: u64,
    pub agent: String,
    pub clip: Option<String>,
    /// The agent asked for the person to see it.
    #[serde(default)]
    pub shown: bool,
}

fn list() -> Option<PathBuf> {
    let folder = match std::env::var_os("ANIMWRIGHT_SETTINGS") {
        Some(folder) => folder.into(),
        None => dirs::config_dir()?.join(IDENTIFIER),
    };
    Some(folder.join("made.json"))
}

/// The latest first.
pub fn made() -> Vec<Made> {
    list().map(|list| read(&list)).unwrap_or_default()
}

/// Puts a character that an agent worked on at the top of the list. One in a temporary folder gets
/// there only through `shown`.
pub fn note(root: &Path, agent: &str, clip: Option<&str>) -> Result<()> {
    put(root, agent, clip, false)
}

/// Like `note`, for a character that the agent shows to the person.
pub fn shown(root: &Path, agent: &str, clip: Option<&str>) -> Result<()> {
    put(root, agent, clip, true)
}

fn put(root: &Path, agent: &str, clip: Option<&str>, shown: bool) -> Result<()> {
    let list = list().context("this computer has no folder for settings")?;
    note_in(&list, Made { root: root.into(), at: now(), agent: agent.into(), clip: clip.map(Into::into), shown })
}

/// Those that are still there and that the person should be offered.
fn read(list: &Path) -> Vec<Made> {
    let all: Vec<Made> = fs::read(list).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    all.into_iter().filter(|made| made.root.is_dir() && (made.shown || !temporary(&made.root))).collect()
}

fn note_in(list: &Path, mut new: Made) -> Result<()> {
    let mut all = read(list);
    // Once shown, later work on it is news too.
    new.shown |= all.iter().any(|made| made.root == new.root && made.shown);
    if !new.shown && temporary(&new.root) {
        return Ok(());
    }
    all.retain(|made| made.root != new.root);
    all.insert(0, new);
    all.truncate(MOST);
    write(list, &serde_json::to_vec(&all)?)
}

/// Folders, each inside the one before, where coding agents keep the workspace of one conversation,
/// and caches. Other dot-folders may well be a person's own lasting place, and so may a git worktree
/// that an agent made: it is a checkout of the game's own repository.
const PASSING: [&[&str]; 8] = [
    &[".claude", "workspaces"],
    &["claude", "scratch-workspaces"],
    &["claude", "local-agent-mode-sessions"],
    &[".codex", ".tmp"],
    &[".gemini", "tmp"],
    &[".cache"],
    &["library", "caches"],
    &["appdata", "local", "temp"],
];

/// Whether the folder goes away by itself: a system folder for temporary files, a cache, or the
/// workspace that an agent gets for one conversation.
pub fn temporary(root: &Path) -> bool {
    let system =
        [std::env::temp_dir(), "/tmp".into(), "/var/tmp".into(), "/private/tmp".into(), "/private/var/folders".into()];
    let inside = |folder: &PathBuf| {
        root.starts_with(folder) || dunce::canonicalize(folder).is_ok_and(|folder| root.starts_with(folder))
    };
    let names: Vec<String> = root.components().filter_map(|c| c.as_os_str().to_str()).map(str::to_lowercase).collect();
    let passing = |place: &&[&str]| names.windows(place.len()).any(|some| some.iter().eq(place.iter()));
    system.iter().any(inside) || PASSING.iter().any(passing)
}

/// The folder for characters that have no better place.
pub fn home() -> Option<PathBuf> {
    Some(dirs::document_dir().or_else(dirs::home_dir)?.join("Animwright"))
}

/// Folders with a character in this one or a few levels below it.
pub fn characters_in(folder: &Path) -> Vec<PathBuf> {
    const DEEPEST: usize = 5;
    const SKIPPED: [&str; 6] = ["node_modules", "target", "Library", "Intermediate", "DerivedDataCache", "Saved"];
    let mut found = Vec::new();
    let mut level = vec![folder.to_owned()];
    // A whole disk may have been picked.
    let mut left = 20_000;
    for _ in 0..=DEEPEST {
        let mut below = Vec::new();
        for folder in level {
            if folder.join(CHARACTER).is_file() {
                found.push(folder);
                continue;
            }
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten().take(left) {
                left -= 1;
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let wanted = !name.starts_with('.') && !SKIPPED.contains(&&*name);
                if wanted && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    below.push(entry.path());
                }
            }
        }
        level = below;
    }
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made_of(root: &Path, at: u64, shown: bool) -> Made {
        Made { root: root.into(), at, agent: "x".into(), clip: Some("jump.toml".into()), shown }
    }

    #[test]
    fn the_latest_work_is_first_and_listed_once() {
        let place = tempfile::tempdir().unwrap();
        let list = place.path().join("settings/made.json");
        assert!(read(&list).is_empty());
        for (at, name) in ["a", "b", "a"].into_iter().enumerate() {
            let root = place.path().join(name);
            fs::create_dir_all(&root).unwrap();
            note_in(&list, made_of(&root, at as u64, true)).unwrap();
        }
        let roots: Vec<_> = read(&list).into_iter().map(|made| (made.root, made.at)).collect();
        assert_eq!(roots, [(place.path().join("a"), 2), (place.path().join("b"), 1)]);
        // A folder that is gone is not offered any more.
        fs::remove_dir(place.path().join("a")).unwrap();
        assert_eq!(read(&list).len(), 1);
    }

    #[test]
    fn a_temporary_folder_is_listed_only_when_shown() {
        let place = tempfile::tempdir().unwrap();
        let list = place.path().join("settings/made.json");
        // Something in the repository's own target folder counts as lasting.
        let lasting = Path::new(env!("CARGO_MANIFEST_DIR"));
        let passing = dunce::canonicalize(place.path()).unwrap().join("zoo");
        fs::create_dir_all(&passing).unwrap();
        assert!(temporary(&passing) && !temporary(lasting));
        let roots = || read(&list).into_iter().map(|made| made.root).collect::<Vec<_>>();
        note_in(&list, made_of(lasting, 1, false)).unwrap();
        note_in(&list, made_of(&passing, 2, false)).unwrap();
        assert_eq!(roots(), [lasting]);
        note_in(&list, made_of(&passing, 3, true)).unwrap();
        assert_eq!(roots(), [passing.as_path(), lasting]);
        // Work on it afterwards keeps it there.
        note_in(&list, made_of(&passing, 4, false)).unwrap();
        assert_eq!(read(&list)[0].at, 4);
        // What an older version wrote about a temporary folder says nothing of showing.
        let old = serde_json::json!([{ "root": passing, "at": 1, "agent": "x", "clip": null }]);
        fs::write(&list, old.to_string()).unwrap();
        assert!(roots().is_empty());
    }

    #[test]
    fn a_folder_that_goes_away_is_known() {
        let place = tempfile::tempdir().unwrap();
        assert!(temporary(&dunce::canonicalize(place.path()).unwrap()));
        assert!(temporary(Path::new("/Users/me/.claude/workspaces/1/zoo")));
        assert!(temporary(Path::new("/Users/me/Library/Application Support/Claude/scratch-workspaces/1/zoo")));
        assert!(!temporary(Path::new("/Users/me/Documents/Animwright/zoo")));
        assert!(!temporary(Path::new("/Users/me/Desktop/3d models/zoo")));
        for passing in [
            "/home/me/.codex/.tmp/1a2b/zoo",
            "/home/me/.gemini/tmp/9f8e/zoo",
            "/home/me/.cache/agent/zoo",
            "/Users/me/Library/Caches/agent/zoo",
        ] {
            assert!(temporary(Path::new(passing)), "{passing}");
        }
        for lasting in [
            "/home/me/.local/share/mygame/hero",
            "/Users/me/dev/.worktrees/game/hero",
            "/home/me/game/.claude/worktrees/fix/zoo",
            "/home/me/.codex/worktrees/1a2b/game/zoo",
            "/home/me/.cursor/worktrees/game/x1/zoo",
            "/Users/me/Games/Scratchy Cat/hero",
            "/home/me/.claude/projects-of-mine/hero",
        ] {
            assert!(!temporary(Path::new(lasting)), "{lasting}");
        }
    }

    #[test]
    fn characters_are_found_below_a_folder() {
        let place = tempfile::tempdir().unwrap();
        for name in ["art/zoo", "art/knight", "node_modules/x", ".hidden/y", "art/zoo/sprites/deeper"] {
            fs::create_dir_all(place.path().join(name)).unwrap();
            fs::write(place.path().join(name).join(CHARACTER), "").unwrap();
        }
        let art = place.path().join("art");
        assert_eq!(characters_in(place.path()), [art.join("knight"), art.join("zoo")]);
        assert_eq!(characters_in(&art.join("zoo")), [art.join("zoo")]);
    }
}
