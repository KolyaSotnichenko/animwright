//! The characters that were open lately, for the launch screen.

use std::path::{Path, PathBuf};

use animwright_project::{CHARACTER, Project};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MOST: usize = 12;

#[derive(Serialize, Deserialize)]
struct Seen {
    root: PathBuf,
    picture: String,
}

fn read(list: &Path) -> Vec<Seen> {
    std::fs::read(list).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Puts a character at the top of the list.
pub fn add(list: &Path, root: &Path, picture: String) -> Result<()> {
    let mut all = read(list);
    all.retain(|seen| seen.root != root);
    all.insert(0, Seen { root: root.to_owned(), picture });
    all.truncate(MOST);
    std::fs::create_dir_all(list.parent().unwrap_or(Path::new("")))?;
    std::fs::write(list, serde_json::to_vec(&all)?)?;
    Ok(())
}

/// Folders that were moved or deleted are left out, but stay in the file: a disk may only be unplugged.
pub fn show(list: &Path) -> Vec<Value> {
    let there = read(list).into_iter().filter(|seen| seen.root.join(CHARACTER).is_file());
    there
        .map(|seen| {
            json!({
                "root": seen.root,
                "name": seen.root.file_name().map(|n| n.to_string_lossy()),
                "clips": Project::glance(&seen.root).and_then(|p| p.clips()).map_or(0, |c| c.len()),
                "picture": seen.picture,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_opened_is_first_and_a_lost_folder_is_not_shown() {
        let place = tempfile::tempdir().unwrap();
        let list = place.path().join("settings/recent.json");
        assert!(show(&list).is_empty());
        for name in ["a", "b", "gone", "a"] {
            let root = place.path().join(name);
            if name != "gone" {
                std::fs::create_dir_all(&root).unwrap();
                std::fs::write(root.join(CHARACTER), "").unwrap();
            }
            add(&list, &root, String::new()).unwrap();
        }
        let names: Vec<_> = show(&list).iter().map(|s| s["name"].as_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
