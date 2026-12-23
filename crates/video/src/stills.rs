//! Single pictures of a video, for looking at it beside the result. Needs FFmpeg, but no model.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Result, bail};

use crate::gemx::{Gemx, quiet};

/// Takes pictures out of one video.
#[derive(Debug, Clone)]
pub struct Stills {
    ffmpeg: PathBuf,
    video: PathBuf,
}

impl Stills {
    pub fn open(video: &Path) -> Result<Self> {
        Ok(Self { ffmpeg: ffmpeg()?, video: video.to_owned() })
    }

    /// The picture at a second as red, green and blue bytes of a square, with bars where the video
    /// is not square. `None` after the end.
    pub fn at(&self, second: f64, size: u32) -> Option<Vec<u8>> {
        let shape = format!(
            "scale={size}:{size}:force_original_aspect_ratio=decrease:force_divisible_by=2,\
             pad={size}:{size}:(ow-iw)/2:(oh-ih)/2:color=0x24272b"
        );
        let mut command = Command::new(&self.ffmpeg);
        command.args(["-v", "error", "-nostdin", "-ss", &format!("{second:.4}"), "-i"]).arg(&self.video);
        command.args(["-frames:v", "1", "-an", "-vf", &shape, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
        let out = quiet(&mut command).stdin(Stdio::null()).output().ok()?;
        (out.stdout.len() == (size * size * 3) as usize).then_some(out.stdout)
    }
}

/// The FFmpeg of the system, or the one that GEM-X Studio brings.
fn ffmpeg() -> Result<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut places: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    // Programs that are started from the Dock do not get the PATH of the terminal.
    places.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    places.extend(Gemx::find(None).ok().map(|g| g.root.join("studio_data").join("bin")));
    match places.into_iter().map(|p| p.join(name)).find(|p| p.is_file()) {
        Some(found) => Ok(found),
        None => bail!("FFmpeg is needed to show pictures of the video, and it is not installed"),
    }
}
