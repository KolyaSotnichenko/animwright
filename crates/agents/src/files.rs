use std::io::ErrorKind;
use std::path::Path;

use crate::Problem;

/// The text of a settings file, or None when there is none yet.
pub fn read(path: &Path) -> Result<Option<String>, Problem> {
    match std::fs::read_to_string(path) {
        // Some Windows editors put a mark at the start that no parser wants.
        Ok(text) => Ok(Some(text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Problem::File { path: path.to_owned(), error }),
    }
}

/// Replaces a file in one step, so that a failure halfway cannot leave a person without their settings.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), Problem> {
    let work = || {
        // Settings are often links into a folder with all dotfiles.
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".animwright-new");
        let new = path.with_file_name(name);
        std::fs::write(&new, bytes)?;
        if let Ok(data) = std::fs::metadata(&path) {
            std::fs::set_permissions(&new, data.permissions())?;
        }
        std::fs::rename(&new, &path).inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })
    };
    work().map_err(|error| Problem::File { path: path.to_owned(), error })
}
