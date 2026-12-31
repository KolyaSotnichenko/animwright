//! The characters that were open lately, and those that agents made meanwhile, for the launch screen.

use std::path::{Path, PathBuf};

use animwright_project::shelf::Made;
use animwright_project::{CHARACTER, Project, now};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MOST: usize = 12;

#[derive(Serialize, Deserialize)]
struct Seen {
    root: PathBuf,
    picture: String,
    /// When it was opened, in milliseconds since 1970. Missing in lists from before version 0.4.
    #[serde(default)]
    at: u64,
}

fn read(list: &Path) -> Vec<Seen> {
    std::fs::read(list).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn write(list: &Path, all: &[Seen]) -> Result<()> {
    std::fs::create_dir_all(list.parent().unwrap_or(Path::new("")))?;
    Ok(std::fs::write(list, serde_json::to_vec(all)?)?)
}

/// Puts a character at the top of the list. Without a picture it keeps the one it had.
pub fn add(list: &Path, root: &Path, picture: String) -> Result<()> {
    let mut all = read(list);
    let before = all.iter().position(|seen| seen.root == root).map(|i| all.remove(i).picture);
    let picture = if picture.is_empty() { before.unwrap_or_default() } else { picture };
    all.insert(0, Seen { root: root.to_owned(), picture, at: now() });
    all.truncate(MOST);
    write(list, &all)
}

/// The latest first. Folders that were moved or deleted are left out, but stay in the file: a disk may
/// only be unplugged. What an agent did after the character was open last is news, unless it is `open` now.
pub fn show(list: &Path, made: &[Made], open: Option<&Path>) -> Vec<Value> {
    let mut seen = read(list);
    if let Some(now_open) = seen.iter_mut().find(|s| Some(s.root.as_path()) == open)
        && made.iter().any(|m| m.root == now_open.root && m.at > now_open.at)
    {
        now_open.at = now();
        // Only a convenience, so a full disk is no reason to stop.
        let _ = write(list, &seen);
    }
    let new = made.iter().filter(|m| seen.iter().all(|s| s.root != m.root));
    let mut all: Vec<(u64, Value)> = Vec::new();
    for (root, picture, opened) in
        seen.iter().map(|s| (&s.root, s.picture.as_str(), s.at)).chain(new.map(|m| (&m.root, "", 0)))
    {
        let Some(clips) = root.join(CHARACTER).is_file().then(|| Project::glance(root).and_then(|p| p.clips())) else {
            continue;
        };
        // The person keeps a copy of it elsewhere, and that one is in the list.
        if Project::glance(root).is_ok_and(|p| p.moved().is_some()) {
            continue;
        }
        let clips = clips.unwrap_or_default();
        let work = made.iter().find(|m| m.root == *root && m.at > opened);
        let clip = work.and_then(|m| m.clip.as_ref()).filter(|clip| clips.contains(clip));
        all.push((
            work.map_or(opened, |m| m.at),
            json!({
                "root": root,
                "name": root.file_name().map(|n| n.to_string_lossy()),
                "clips": clips.len(),
                "picture": picture,
                "news": work.map(|m| json!({ "agent": m.agent, "clip": clip, "at": m.at })),
            }),
        ));
    }
    // Entries without a time keep their order.
    all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    all.into_iter().take(MOST).map(|(_, one)| one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_opened_is_first_and_a_lost_folder_is_not_shown() {
        let place = tempfile::tempdir().unwrap();
        let list = place.path().join("settings/recent.json");
        assert!(show(&list, &[], None).is_empty());
        for name in ["a", "b", "gone", "a"] {
            let root = place.path().join(name);
            if name != "gone" {
                std::fs::create_dir_all(&root).unwrap();
                std::fs::write(root.join(CHARACTER), "").unwrap();
            }
            add(&list, &root, String::new()).unwrap();
        }
        let made =
            |name: &str, at| Made { root: place.path().join(name), at, agent: "x".into(), clip: None, shown: false };
        let names = |made: &[Made], open: Option<&Path>| -> Vec<(String, bool)> {
            let all = show(&list, made, open);
            all.iter().map(|s| (s["name"].as_str().unwrap().to_owned(), !s["news"].is_null())).collect()
        };
        let order = |all: &[(&str, bool)]| all.iter().map(|(n, new)| ((*n).to_owned(), *new)).collect::<Vec<_>>();
        assert_eq!(names(&[], None), order(&[("a", false), ("b", false)]));

        // An agent went on with one of them later, and made another that was never open.
        std::fs::create_dir_all(place.path().join("c")).unwrap();
        std::fs::write(place.path().join("c").join(CHARACTER), "").unwrap();
        let later = now() + 1_000;
        let work = [made("b", later), made("c", later + 1), made("a", 1)];
        assert_eq!(names(&work, None), order(&[("c", true), ("b", true), ("a", false)]));

        // The person watched it. The pauses keep the three times apart, which count in milliseconds.
        let pause = || std::thread::sleep(std::time::Duration::from_millis(5));
        pause();
        let work = [made("b", now())];
        pause();
        names(&work, Some(&place.path().join("b")));
        assert_eq!(names(&work, None)[0], ("b".to_owned(), false));
    }
}
