use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub const FILE: &str = "sprites.toml";
/// Pixels from the ground point that a frame can still hold.
const FARTHEST: f64 = 4096.0;

/// Where the character faces on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
    Up,
    UpRight,
}

impl Direction {
    pub const ALL: [Self; 8] =
        [Self::Right, Self::DownRight, Self::Down, Self::DownLeft, Self::Left, Self::UpLeft, Self::Up, Self::UpRight];

    pub fn name(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::DownRight => "down_right",
            Self::Down => "down",
            Self::DownLeft => "down_left",
            Self::Left => "left",
            Self::UpLeft => "up_left",
            Self::Up => "up",
            Self::UpRight => "up_right",
        }
    }

    /// Degrees by which the camera goes round the character, from its front to its right.
    pub fn turn(self) -> f64 {
        90.0 - 45.0 * self as u8 as f64
    }
}

/// `sprites.toml` beside the character. One for the whole set, so that a character keeps its size
/// and look from clip to clip.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// Side of a frame in pixels. A clip that does not fit gets larger frames, not a smaller character.
    pub size: u32,
    /// Height of the standing character in pixels. Half of `size` if left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// How many frames to keep of a motion. The hit and the named phases are kept first.
    pub frames: usize,
    pub directions: Vec<Direction>,
    /// Degrees by which the camera looks down: 0 for a side view, about 30 for a view from above.
    pub tilt: f64,
    /// Every pixel is solid or empty, for games that show pixels without smoothing.
    pub pixel: bool,
    /// Limits the whole clip to this many colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<usize>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            size: 96,
            height: None,
            frames: 12,
            directions: Direction::ALL.to_vec(),
            tilt: 30.0,
            pixel: true,
            colors: None,
        }
    }
}

impl Settings {
    /// Settings of the character in this folder. Without a file these are the defaults.
    pub fn load(folder: &Path) -> Result<Self> {
        let path = folder.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let settings: Self = toml::from_str(&text).with_context(|| format!("cannot use {}", path.display()))?;
        settings.validate().with_context(|| format!("cannot use {}", path.display()))?;
        Ok(settings)
    }

    pub fn save(&self, folder: &Path) -> Result<()> {
        self.validate()?;
        let path = folder.join(FILE);
        // In one step, so that a reader never sees half of it.
        let temporary = path.with_extension(format!("new{}", std::process::id()));
        std::fs::write(&temporary, toml::to_string(self)?)
            .and_then(|()| std::fs::rename(&temporary, &path))
            .with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn validate(&self) -> Result<()> {
        if !(16..=1024).contains(&self.size) {
            bail!("size must be from 16 to 1024 pixels");
        }
        if self.height.is_some_and(|h| !(4.0..=2048.0).contains(&h)) {
            bail!("height must be from 4 to 2048 pixels");
        }
        if self.frames < 2 {
            bail!("frames must be at least 2");
        }
        if !(0.0..=89.0).contains(&self.tilt) {
            bail!("tilt must be from 0 to 89 degrees");
        }
        if self.colors.is_some_and(|c| !(2..=256).contains(&c)) {
            bail!("colors must be from 2 to 256");
        }
        if self.directions.is_empty() {
            bail!("directions must name at least one direction");
        }
        if self.directions.iter().enumerate().any(|(i, d)| self.directions[..i].contains(d)) {
            bail!("directions names one direction twice");
        }
        Ok(())
    }

    pub fn height(&self) -> f64 {
        self.height.unwrap_or(f64::from(self.size) / 2.0)
    }

    /// Side of a frame that holds what reaches this many pixels to the left, right, up and down of
    /// the pivot, and the pivot in it.
    pub(crate) fn cell(&self, reach: [f64; 4]) -> Result<(u32, [u32; 2])> {
        // A wrong number in a pose would ask for more memory than there is.
        if !reach.iter().all(|r| *r <= FARTHEST) {
            bail!(
                "the motion reaches more than {FARTHEST} pixels from the ground point: look for a wrong number in the clip, or set a smaller height in {FILE}"
            );
        }
        // An empty pixel around, so that neighbours in the atlas never show at the edge.
        let [left, right, up, down] = reach.map(|r| r.ceil() as u32 + 1);
        let need = (2 * left.max(right)).max(up + down);
        let cell = if need <= self.size { self.size } else { need.next_multiple_of(8) };
        let usual = cell - cell / 5;
        Ok((cell, [cell / 2, usual.clamp(up, cell - down)]))
    }
}

/// Which frames of a motion to keep, and for how many frames each of them stays on the screen.
/// `last` is the index of the last frame; in a loop it repeats frame 0. `important` frames are kept
/// if they fit, the first ones before the others.
pub fn thin(last: usize, looped: bool, count: usize, important: &[usize]) -> Vec<(usize, usize)> {
    let all = if looped { last } else { last + 1 };
    let count = count.clamp(1, all);
    let step = if looped { last as f64 / count as f64 } else { last as f64 / (count.max(2) - 1) as f64 };
    let mut keep: Vec<(usize, bool)> = (0..count).map(|i| ((i as f64 * step).round() as usize, false)).collect();
    keep[0].1 = true;
    if !looped && let Some(end) = keep.last_mut() {
        end.1 = true;
    }
    for frame in important.iter().map(|f| if looped { f % last } else { (*f).min(last) }) {
        if let Some(same) = keep.iter_mut().find(|k| k.0 == frame) {
            same.1 = true;
        } else if let Some(near) = keep.iter_mut().filter(|k| !k.1).min_by_key(|k| k.0.abs_diff(frame)) {
            *near = (frame, true);
        }
    }
    keep.sort_unstable();
    keep.dedup_by_key(|k| k.0);
    let end = all;
    (0..keep.len()).map(|i| (keep[i].0, keep.get(i + 1).map_or(end, |k| k.0) - keep[i].0)).collect()
}

/// The kept frames at which something begins that lasts for some frames of the motion, such as a
/// foot that stands. What goes on from before the start of the clip does not begin in it.
pub(crate) fn begins(on: &[bool], kept: &[(usize, usize)], looped: bool) -> Vec<usize> {
    // The last frame of a loop is its first one again.
    let on = if looped { &on[..on.len() - 1] } else { on };
    let before = |f: usize| if f > 0 { on[f - 1] } else { !looped || on[on.len() - 1] };
    let mut found: Vec<usize> =
        (0..on.len()).filter(|f| on[*f] && !before(*f)).filter_map(|f| kept.iter().rposition(|k| k.0 <= f)).collect();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thinned_motion_keeps_its_length_and_its_hit() {
        for (last, looped, count) in [(26, false, 6), (26, false, 8), (26, false, 100), (16, true, 6), (4, true, 12)] {
            let kept = thin(last, looped, count, &[12, 7]);
            assert_eq!(kept[0].0, 0);
            assert_eq!(kept.iter().map(|k| k.1).sum::<usize>(), if looped { last } else { last + 1 });
            assert!(kept.iter().all(|k| k.1 > 0) && kept.len() <= count, "{kept:?}");
            assert!(last < 12 || kept.iter().any(|k| k.0 == 12), "{kept:?}");
            assert!(looped || kept.last().unwrap().0 == last);
        }
    }

    #[test]
    fn a_step_begins_where_the_foot_comes_down() {
        let on = [true, true, false, false, true, true, true];
        assert_eq!(begins(&on, &[(0, 2), (2, 3), (5, 2)], false), [1]);
        assert_eq!(begins(&[true, false, false, true, true], &[(0, 1), (1, 2), (3, 1)], true), [2]);
        assert!(begins(&[true; 5], &[(0, 4)], true).is_empty());
    }

    #[test]
    fn a_large_motion_gets_a_larger_cell_with_the_pivot_inside() {
        let settings = Settings::default();
        assert_eq!(settings.cell([20.0, 30.0, 50.0, 8.0]).unwrap(), (96, [48, 77]));
        assert!(settings.cell([1e12, 0.0, 0.0, 0.0]).is_err());
        let (cell, pivot) = settings.cell([20.0, 70.0, 50.0, 40.0]).unwrap();
        assert_eq!((cell, pivot[0]), (144, 72));
        assert!(pivot[1] >= 51 && cell - pivot[1] >= 41);
    }
}
