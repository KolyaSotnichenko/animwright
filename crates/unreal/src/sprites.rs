//! Adds an import script to a folder of sprite sheets.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use animwright_engines::sprites::sheets;

use crate::unreal_path;

const SCRIPT: &str = include_str!("animwright_sprites.py");
pub const SPRITE_SCRIPT_NAME: &str = "animwright_sprites.py";
const SETTINGS: &str = "animwright_sprites.json";
const RESULT: &str = "imported_sprites.json";

/// Prepares every sheet in the folder for Unreal. Returns the script, the sheets' names, and a note if `to`
/// was read otherwise than it was given.
pub fn add_sprite_import(folder: &Path, to: Option<&str>) -> Result<(PathBuf, Vec<String>, Option<String>)> {
    let (to, note) = unreal_path(to.unwrap_or("/Game/Animwright/Sprites"))?;
    let sheets = sheets(folder)?;
    let write = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))
    };
    let settings = json!({"id": animwright_project::now(), "to": to, "sheets": sheets});
    write(SETTINGS, &serde_json::to_vec_pretty(&settings)?)?;
    write(SPRITE_SCRIPT_NAME, SCRIPT.as_bytes())?;
    Ok((std::path::absolute(folder)?.join(SPRITE_SCRIPT_NAME), sheets, note))
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportedSprites {
    id: u64,
    pub engine: String,
    pub sheets: Vec<ImportedSheet>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportedSheet {
    pub name: String,
    pub texture: Option<String>,
    pub flipbooks: Vec<String>,
    pub problems: Vec<String>,
}

/// Missing until the script has run on these very sheets.
pub fn imported_sprites(folder: &Path) -> Result<Option<ImportedSprites>> {
    let (Ok(settings), Ok(found)) = (fs::read(folder.join(SETTINGS)), fs::read(folder.join(RESULT))) else {
        return Ok(None);
    };
    let wanted: Value = serde_json::from_slice(&settings).with_context(|| format!("{SETTINGS} is damaged"))?;
    let found: ImportedSprites = serde_json::from_slice(&found).with_context(|| format!("{RESULT} is damaged"))?;
    Ok((wanted["id"] == found.id).then_some(found))
}

impl ImportedSprites {
    pub fn passed(&self) -> bool {
        self.sheets.iter().all(|s| s.problems.is_empty())
    }

    pub fn summary(&self) -> String {
        let mut lines = vec![format!("Unreal {}", self.engine)];
        for sheet in &self.sheets {
            lines.push(format!("{} {}", if sheet.problems.is_empty() { "ok  " } else { "FAIL" }, sheet.name));
            let details = sheet.texture.iter().chain(&sheet.flipbooks).chain(&sheet.problems);
            lines.extend(details.map(|d| format!("     {d}")));
        }
        lines.join("\n")
    }
}
