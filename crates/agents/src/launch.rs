use std::io::Result;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Folders where agents are usually installed. A window that was not started from a terminal does not get
/// the PATH that the person has there.
pub fn usual_folders(home: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = [
        ".local/bin",
        ".claude/local",
        ".npm-global/bin",
        ".bun/bin",
        ".volta/bin",
        "Library/pnpm",
        ".local/share/pnpm",
        "AppData/Roaming/npm",
        "AppData/Local/pnpm",
    ]
    .iter()
    .map(|f| home.join(f))
    .collect();
    if cfg!(unix) {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    if let Ok(versions) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        folders.extend(versions.flatten().map(|v| v.path().join("bin")));
    }
    folders
}

pub fn find(folders: &[PathBuf], command: &str) -> Option<PathBuf> {
    // npm also puts a script without an ending there, which Windows cannot start.
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    folders.iter().flat_map(|f| endings.iter().map(move |e| f.join(format!("{command}{e}")))).find(|p| p.is_file())
}

#[cfg(windows)]
pub fn terminal(program: &Path, folder: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    // The console stays open after the agent ends, so that its last words can be read.
    Command::new("cmd").arg("/k").arg(program).current_dir(folder).creation_flags(CREATE_NEW_CONSOLE).spawn()?;
    Ok(())
}

/// A shell script that runs the agent with the PATH of the person's own terminal: npm's programs need `node` there.
#[cfg(unix)]
fn script(program: &Path, folder: &Path) -> String {
    let quote = |path: &Path| format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"));
    // The inner shell finds the path in a variable: every shell, fish too, reads it the same way.
    format!(
        "#!/bin/sh\ncd {} || exit 1\nclear\nexport ANIMWRIGHT_AGENT={}\nexec \"${{SHELL:-/bin/sh}}\" -ilc 'exec \"$ANIMWRIGHT_AGENT\"'\n",
        quote(folder),
        quote(program)
    )
}

#[cfg(unix)]
pub fn terminal(program: &Path, folder: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    // A name that others cannot guess or prepare, because the file is run.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let place = std::env::temp_dir().join(format!("animwright-{}-{stamp}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&place)?;
    let path = place.join("agent.command");
    std::fs::write(&path, script(program, folder))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
    if cfg!(target_os = "macos") {
        // Opens in the person's own terminal program.
        let status = Command::new("open").arg(&path).status()?;
        return if status.success() { Ok(()) } else { Err(std::io::Error::other("macOS did not open it")) };
    }
    let mut last = std::io::Error::other("no terminal is installed");
    for (terminal, flag) in
        [("x-terminal-emulator", "-e"), ("gnome-terminal", "--"), ("konsole", "-e"), ("xterm", "-e")]
    {
        match Command::new(terminal).arg(flag).arg(&path).spawn() {
            Ok(_) => return Ok(()),
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn the_agent_starts_in_a_folder_with_an_awkward_name() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("it's a \"$HOME\" folder");
        std::fs::create_dir(&folder).unwrap();
        let agent = folder.join("agent");
        std::fs::write(&agent, "#!/bin/sh\npwd > seen\n").unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o700)).unwrap();
        let run = place.path().join("run");
        std::fs::write(&run, script(&agent, &folder)).unwrap();
        let status = Command::new("sh").arg(&run).env("SHELL", "/bin/bash").env("TERM", "xterm").status().unwrap();
        assert!(status.success());
        let seen = std::fs::read_to_string(folder.join("seen")).unwrap();
        assert_eq!(Path::new(seen.trim_end()).canonicalize().unwrap(), folder.canonicalize().unwrap());
    }
}
