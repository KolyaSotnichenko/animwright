//! What a program outside asks the window to show.

use std::path::{Path, PathBuf};

use animwright_project::CHARACTER;
use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
pub struct Asked {
    root: PathBuf,
    /// Name of a clip of that character.
    clip: Option<String>,
}

impl Asked {
    /// `path` is a folder, or the character.toml in it.
    pub fn new(path: PathBuf, clip: Option<String>) -> Self {
        let root = match path.parent() {
            Some(folder) if path.file_name().is_some_and(|name| name == CHARACTER) => folder.to_owned(),
            _ => path,
        };
        Self { root, clip }
    }

    /// What the folder of the character is called.
    pub fn name(&self) -> Option<String> {
        self.root.file_name().map(|name| name.to_string_lossy().into_owned())
    }

    /// The words after the program's name, given in the folder `here`: a folder and perhaps a clip.
    pub fn from_args(args: &[String], here: &Path) -> Option<Self> {
        // The system may add words of its own that start with a dash.
        let mut words = args.iter().filter(|word| !word.starts_with('-'));
        let path = here.join(words.next()?);
        Some(Self::new(path, words.next().cloned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_or_its_character_may_be_given() {
        let args = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let here = Path::new("/games");
        assert_eq!(Asked::from_args(&args(""), here), None);
        assert_eq!(Asked::from_args(&args("-psn_0_1"), here), None);
        let zoo = |clip: Option<&str>| Some(Asked { root: "/games/zoo".into(), clip: clip.map(Into::into) });
        assert_eq!(Asked::from_args(&args("zoo"), here), zoo(None));
        assert_eq!(Asked::from_args(&args("/games/zoo/character.toml flip.toml"), here), zoo(Some("flip.toml")));
    }
}
