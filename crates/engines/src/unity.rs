//! Unity: two scripts, shared by all characters of a project, that build clips with events, an
//! Animator Controller and a prefab out of a GLB, and the same out of sprite sheets.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::shared::write;

/// The Unity project that holds the folder, which must be under its Assets.
pub fn project(folder: &Path) -> Result<PathBuf> {
    let home = folder.ancestors().skip(1).find(|f| f.join("ProjectSettings").is_dir() && f.join("Assets").is_dir());
    match home {
        Some(home) if folder.strip_prefix(home.join("Assets")).is_ok_and(|f| f.components().next().is_some()) => {
            Ok(home.to_owned())
        }
        _ => bail!("{} is not inside a Unity project. Write to a folder under its Assets", folder.display()),
    }
}

pub fn prepare(home: &Path) -> Result<()> {
    let scripts = home.join("Assets/Animwright");
    let editor = scripts.join("Editor");
    fs::create_dir_all(&editor).with_context(|| format!("cannot create {}", editor.display()))?;
    write(&scripts, "AnimwrightEvents.cs", include_bytes!("unity/AnimwrightEvents.cs"))?;
    write(&editor, "AnimwrightImport.cs", include_bytes!("unity/AnimwrightImport.cs"))
}

pub fn next(model: &str) -> String {
    let made = Path::new(model).with_extension("prefab");
    format!(
        "Unity builds {} by itself when its window is next in front. It needs the package com.unity.cloud.gltfast and offers to add it. \
The prefab has an Animator with a state for each clip, and AnimwrightEvents, whose `onEvent` tells of strikes and steps. This import has not been tried in a running Unity editor yet, so read `imported` afterwards.",
        made.display()
    )
}
