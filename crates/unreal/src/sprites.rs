//! Adds an import script to a folder of sprite sheets.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{stem, unreal_path};

const SCRIPT: &str = include_str!("aviato_sprites.py");
pub const SPRITE_SCRIPT_NAME: &str = "aviato_sprites.py";
const SETTINGS: &str = "aviato_sprites.json";
const RESULT: &str = "imported_sprites.json";

/// Prepares every sheet in the folder for Unreal. Returns the script and the sheets' names.
pub fn add_sprite_import(folder: &Path, to: Option<&str>) -> Result<(PathBuf, Vec<String>)> {
    let to = unreal_path(to.unwrap_or("/Game/Aviato/Sprites"))?;
    let mut sheets = Vec::new();
    for entry in fs::read_dir(folder).with_context(|| format!("cannot open {}", folder.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json") && is_sheet(&path) {
            sheets.push(stem(&path));
        }
    }
    if sheets.is_empty() {
        bail!("{} has no sprite sheets, make them with `aviato sprites`", folder.display());
    }
    sheets.sort();
    let write = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))
    };
    let settings = json!({"id": aviato_project::now(), "to": to, "sheets": sheets});
    write(SETTINGS, &serde_json::to_vec_pretty(&settings)?)?;
    write(SPRITE_SCRIPT_NAME, SCRIPT.as_bytes())?;
    Ok((std::path::absolute(folder)?.join(SPRITE_SCRIPT_NAME), sheets))
}

fn is_sheet(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else { return false };
    serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v["meta"]["aviato"].is_object() && v["animations"].is_array())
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
