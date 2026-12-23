//! Finds an installed GEM-X and runs it as a separate program.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const WORKER: &str = include_str!("gemx.py");
pub const HOW_TO_INSTALL: &str = "To take motion from a video, install GEM-X Studio as its page says \
(https://github.com/WoefulWolf/GEM-X-Studio), then name its folder once with `--gemx <folder>` or the variable AVIATO_GEMX. \
It needs an NVIDIA card with about 7 GB of free memory. Without GEM-X you can still put a [reference] video into a clip and pose after it.";

/// The folder of GEM-X and its own Python.
#[derive(Debug, Clone)]
pub struct Gemx {
    pub root: PathBuf,
    python: PathBuf,
}

/// What to take from the video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub video: PathBuf,
    /// Seconds.
    pub start: f64,
    pub duration: Option<f64>,
    pub moving_camera: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    gemx: Option<PathBuf>,
}

fn settings_path() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let folder = if cfg!(windows) {
        var("APPDATA")?
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(folder.join("aviato").join("video.json"))
}

impl Gemx {
    /// `folder` if given, or the variable `AVIATO_GEMX`, or the folder that was used last.
    pub fn find(folder: Option<&Path>) -> Result<Self> {
        let named = folder.map(Path::to_owned).or_else(|| std::env::var_os("AVIATO_GEMX").map(PathBuf::from));
        let remembered = || {
            let settings: Settings = serde_json::from_slice(&fs::read(settings_path()?).ok()?).ok()?;
            settings.gemx
        };
        let Some(root) = named.or_else(remembered) else { bail!("GEM-X is not set up. {HOW_TO_INSTALL}") };
        let python = [".venv/Scripts/python.exe", ".venv/bin/python", "venv/Scripts/python.exe", "venv/bin/python"]
            .iter()
            .map(|p| root.join(p))
            .find(|p| p.is_file());
        let Some(python) = python.filter(|_| root.join("gem").is_dir()) else {
            bail!("{} is not a folder with an installed GEM-X. {HOW_TO_INSTALL}", root.display());
        };
        Ok(Self { root: std::path::absolute(&root)?, python: std::path::absolute(python)? })
    }

    /// Next time this folder is found without being named.
    pub fn remember(&self) -> Result<()> {
        let Some(path) = settings_path() else { return Ok(()) };
        fs::create_dir_all(path.parent().expect("it is inside a folder"))?;
        fs::write(&path, serde_json::to_vec_pretty(&Settings { gemx: Some(self.root.clone()) })?)
            .with_context(|| format!("cannot write {}", path.display()))
    }

    /// Name of the device it will run on.
    pub fn check(&self) -> Result<String> {
        let mut device = String::new();
        self.start(&["--check".into()], &mut |kind, text| {
            if kind == "device" {
                device = text.to_owned();
            }
            true
        })?;
        Ok(device)
    }

    /// Writes the untouched motion to `out`. `tell` hears each stage, and twice a second an empty
    /// one. It returns whether to go on.
    pub fn run(&self, take: &Take, out: &Path, tell: &mut dyn FnMut(&str) -> bool) -> Result<()> {
        let mut args = vec!["--video".into(), take.video.clone().into_os_string(), "--out".into(), out.into()];
        args.extend(["--start".into(), take.start.to_string().into()]);
        if let Some(duration) = take.duration {
            args.extend(["--duration".into(), duration.to_string().into()]);
        }
        if take.moving_camera {
            args.extend(["--camera".into(), "background".into()]);
        }
        self.start(&args, &mut |kind, text| match kind {
            "device" => tell(&format!("Loading the model on {text}")),
            "stage" => tell(text),
            _ => tell(""),
        })?;
        if !out.is_file() {
            bail!("GEM-X finished without a result");
        }
        Ok(())
    }

    fn start(&self, args: &[std::ffi::OsString], tell: &mut dyn FnMut(&str, &str) -> bool) -> Result<()> {
        let folder = tempfile::tempdir()?;
        let script = folder.path().join("aviato_gemx.py");
        fs::write(&script, WORKER)?;
        let mut command = Command::new(&self.python);
        // -I: nothing from the current folder or the variables of the user gets into the model's Python.
        command.args(["-I", "-u", "-X", "utf8"]).arg(&script).arg("--root").arg(&self.root).args(args);
        command.current_dir(&self.root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        quiet(&mut command);
        let child = command.spawn().with_context(|| format!("cannot start {}", self.python.display()))?;
        let mut child = Running(child);

        let stdout = child.0.stdout.take().expect("it is piped");
        let mut stderr = child.0.stderr.take().expect("it is piped");
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).split(b'\n').map_while(|l| l.ok()) {
                if send.send(String::from_utf8_lossy(&line).trim_end().to_owned()).is_err() {
                    break;
                }
            }
        });
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        loop {
            let go_on = match lines.recv_timeout(Duration::from_millis(500)) {
                Ok(line) => match line.strip_prefix("aviato:").and_then(|l| l.split_once(':')) {
                    Some((kind, text)) => tell(kind, text),
                    // Libraries print here too.
                    None => true,
                },
                Err(RecvTimeoutError::Timeout) => tell("", ""),
                Err(RecvTimeoutError::Disconnected) => break,
            };
            if !go_on {
                bail!("stopped");
            }
        }
        let status = child.0.wait()?;
        if !status.success() {
            bail!("{}", explain(&errors.join().unwrap_or_default()));
        }
        Ok(())
    }
}

/// Keeps Windows from opening a console window for every program that is started.
pub(crate) fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Stops the program when the work is given up.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// The part of Python's error that tells what to do.
fn explain(errors: &str) -> String {
    if errors.contains("OutOfMemoryError") || errors.contains("CUDA out of memory") {
        return "the graphics card ran out of memory: close other programs that use it, or take a shorter part with start and duration".into();
    }
    let lines: Vec<&str> = errors.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    let last = lines.last().copied().unwrap_or("it gave no reason");
    if errors.contains("Traceback") {
        let tail = lines[lines.len().saturating_sub(6)..].join("\n");
        return format!("GEM-X failed: {last}\n{tail}");
    }
    last.to_owned()
}

#[cfg(test)]
mod tests {
    use super::explain;

    #[test]
    fn errors_are_short() {
        assert_eq!(explain("warning: old\nGEM-X lacks these files: a.pt\n"), "GEM-X lacks these files: a.pt");
        assert!(explain("Traceback\n torch.OutOfMemoryError: CUDA out of memory. Tried").contains("shorter part"));
        assert!(explain("Traceback (most recent call last):\n  File x\nValueError: no person").contains("no person"));
        assert_eq!(explain(""), "it gave no reason");
    }
}
