//! Shows the person what was made: opens the Animwright window on a character, or turns the open one to it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use animwright_project::{CHARACTER, Project, now, shelf};
use anyhow::{Context, Result, bail};

const PROGRAM: &str = "animwright-app";
const DOWNLOAD: &str = "https://github.com/KolyaSotnichenko/animwright/releases/latest";
/// A heavy model takes this long to open.
const PATIENCE: Duration = Duration::from_secs(40);

/// Opens the character, on this clip if one is given. Says whether the person sees it now.
pub fn show(character: &Path, clip: Option<&Path>) -> Result<String> {
    let file = if character.is_dir() { character.join(CHARACTER) } else { character.to_owned() };
    let project =
        Project::of_character(&file).with_context(|| format!("{} is not a character.toml", character.display()))?;
    let clip = clip
        .map(|path| {
            let name = project.clip_name(path).filter(|name| project.clip_path(name).is_ok());
            name.with_context(|| format!("{} is not a clip beside the character", path.display()))
        })
        .transpose()?;
    let folder = project.root().display();
    let Some(program) = program() else {
        bail!(
            "the Animwright window is not installed on this computer. Tell the person that it is at {DOWNLOAD}, and that the folder to open in it is {folder}"
        );
    };
    let asked = now();
    start(&program, project.root(), clip.as_deref())?;
    let since = Instant::now();
    while since.elapsed() < PATIENCE {
        if project.shown().is_ok_and(|at| at >= asked) {
            return Ok(format!("the Animwright window shows it now, from {folder}{}", advice(&project)));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok(format!(
        "the Animwright window was asked to show it, but has not done so yet: the model may be heavy, or the person is busy there with something else. Tell them that it is first in the list on the launch screen, a click on the name Animwright, and that its folder is {folder}{}",
        advice(&project)
    ))
}

/// What an agent has to know about the place of the character.
pub fn advice(project: &Project) -> String {
    let root = project.root();
    if let Some(folder) = project.moved() {
        return format!(
            "\nTHE PERSON KEEPS THIS CHARACTER IN {} NOW: go on there, changes in {} are not seen",
            folder.display(),
            root.display()
        );
    }
    let home = shelf::home().filter(|_| shelf::temporary(root));
    let name = root.file_name().unwrap_or_default();
    home.map_or(String::new(), |home| {
        format!(
            "\n{} is a temporary folder and may be deleted together with this conversation: copy the character's folder, with the model that character.toml names, to a lasting place such as {}, go on there, and tell the person where it is",
            root.display(),
            home.join(name).display()
        )
    })
}

fn program() -> Option<PathBuf> {
    let file = format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    let this = std::env::current_exe().ok()?;
    if this.file_name().is_some_and(|name| name == file.as_str()) {
        return Some(this);
    }
    let mut places = vec![this.with_file_name(&file)];
    if cfg!(target_os = "macos") {
        let homes = [Some(PathBuf::from("/")), std::env::home_dir()];
        places.extend(
            homes.into_iter().flatten().map(|home| home.join("Applications/Animwright.app/Contents/MacOS").join(&file)),
        );
    } else if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        places.extend(local.map(|folder| folder.join("Animwright").join(&file)));
    } else {
        places.push(Path::new("/usr/bin").join(&file));
    }
    places.into_iter().find(|place| place.is_file())
}

/// Starts the window apart from this program, so that it stays when the agent ends. A window that is
/// open already takes over what the new one was given.
fn start(program: &Path, root: &Path, clip: Option<&str>) -> Result<()> {
    let bundle = program.ancestors().find(|folder| folder.extension().is_some_and(|e| e == "app"));
    let mut command = match bundle.filter(|_| cfg!(target_os = "macos")) {
        Some(bundle) => {
            let mut open = Command::new("/usr/bin/open");
            // Without -n the system only brings the open window forward and drops what comes after --args.
            open.arg("-n").arg("-a").arg(bundle).arg("--args");
            open
        }
        None => Command::new(program),
    };
    command.arg(root).args(clip).current_dir(root);
    // The agent listens to what this program writes, and must not hear the window.
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        const DETACHED: u32 = 0x8;
        const NEW_GROUP: u32 = 0x200;
        std::os::windows::process::CommandExt::creation_flags(&mut command, DETACHED | NEW_GROUP);
    }
    let mut window = command.spawn().with_context(|| format!("cannot start {}", program.display()))?;
    // Somebody has to wait for it, or a closed window stays as a dead process on Unix.
    std::thread::spawn(move || window.wait());
    Ok(())
}
