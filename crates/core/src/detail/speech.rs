//! Moves the mouth with spoken words. It works from the letters, which is exact enough for a game
//! in languages that are written as they are spoken, such as Ukrainian, and passable in English.

use serde::{Deserialize, Serialize};

use crate::clip::Clip;

/// Words that are spoken between two frames.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    pub from: f64,
    pub to: f64,
    pub text: String,
    /// 1 is ordinary speech, less is a mumble, more is a shout.
    #[serde(default = "one")]
    pub loud: f64,
}

fn one() -> f64 {
    1.0
}

/// What speech adds to the pose of the mouth.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mouth {
    pub jaw: f64,
    /// Above 0 round, as in "o". Below 0 wide, as in "ee".
    pub round: f64,
    /// Lips together.
    pub press: f64,
    /// Lower lip under the teeth, as in "f".
    pub bite: f64,
}

/// How a letter looks and how long it takes compared with a vowel.
fn letter(c: char) -> (Mouth, f64) {
    let mouth = |jaw, round, press, bite| Mouth { jaw, round, press, bite };
    match c.to_lowercase().next().unwrap_or(c) {
        'a' | 'а' | 'я' => (mouth(0.62, 0.0, 0.0, 0.0), 1.0),
        'o' | 'о' | 'ё' => (mouth(0.42, 0.65, 0.0, 0.0), 1.0),
        'u' | 'у' | 'ю' | 'w' => (mouth(0.18, 1.0, 0.0, 0.0), 1.0),
        'e' | 'е' | 'є' | 'э' => (mouth(0.40, -0.35, 0.0, 0.0), 1.0),
        'i' | 'y' | 'і' | 'ї' | 'и' | 'ы' => (mouth(0.18, -0.6, 0.0, 0.0), 1.0),
        'm' | 'b' | 'p' | 'м' | 'б' | 'п' => (mouth(0.0, 0.0, 1.0, 0.0), 0.7),
        'f' | 'v' | 'ф' | 'в' => (mouth(0.08, 0.0, 0.0, 0.9), 0.7),
        'ш' | 'щ' | 'ж' | 'ч' | 'j' | 'q' => (mouth(0.12, 0.5, 0.0, 0.0), 0.7),
        'ь' | 'ъ' | '\'' | '’' | 'ʼ' => (mouth(0.12, 0.0, 0.0, 0.0), 0.0),
        ' ' | '-' | '–' | '—' => (mouth(0.06, 0.0, 0.0, 0.0), 0.5),
        c if c.is_alphabetic() => (mouth(0.15, -0.1, 0.0, 0.0), 0.6),
        _ => (Mouth::default(), 1.4),
    }
}

impl Say {
    fn at(&self, frame: f64, fps: f64) -> Mouth {
        // The mouth gets ready for a sound before it comes, and is still leaving it afterwards.
        let reach = 0.055 * fps;
        if frame < self.from - reach * 2.0 || frame > self.to + reach * 2.0 {
            return Mouth::default();
        }
        let letters: Vec<(Mouth, f64)> = self.text.chars().map(letter).filter(|(_, long)| *long > 0.0).collect();
        let whole: f64 = letters.iter().map(|(_, long)| long).sum();
        let frames = (self.to - self.from) / whole.max(1e-9);
        let mut out = Mouth::default();
        let mut sum = 0.0;
        let mut start = self.from;
        let mut add = |mouth: Mouth, share: f64| {
            out.jaw += mouth.jaw * share;
            out.round += mouth.round * share;
            out.bite += mouth.bite * share;
            sum += share;
        };
        let mut press: f64 = 0.0;
        // Silence around the words.
        add(Mouth::default(), (1.0 - (frame - self.from + reach).max(0.0) / reach).max(0.0));
        add(Mouth::default(), (1.0 - (self.to + reach - frame).max(0.0) / reach).max(0.0));
        for (mouth, long) in letters {
            let end = start + long * frames;
            let away = (start - frame).max(frame - end).max(0.0);
            let share = (1.0 - away / reach).max(0.0);
            add(mouth, share * share);
            // Lips have to meet for "m", so it is not averaged away by its neighbours.
            press = press.max(mouth.press * (1.0 - away / (reach * 0.8)).max(0.0));
            start = end;
        }
        let sum = sum.max(1e-9);
        let loud = self.loud;
        Mouth { jaw: out.jaw / sum * loud, round: out.round / sum, bite: out.bite / sum, press: press.min(1.0) }
    }
}

/// The mouth in one frame of a clip.
pub fn mouth(clip: &Clip, frame: f64) -> Mouth {
    clip.say.iter().map(|say| say.at(frame, clip.fps)).fold(Mouth::default(), |a, b| Mouth {
        jaw: a.jaw.max(b.jaw),
        round: a.round + b.round,
        press: a.press.max(b.press),
        bite: a.bite.max(b.bite),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lips_meet_for_m_and_open_for_a() {
        let say = Say { from: 0.0, to: 24.0, text: "мама".into(), loud: 1.0 };
        let mouths: Vec<Mouth> = (0..=24).map(|f| say.at(f64::from(f), 24.0)).collect();
        let shut = mouths.iter().filter(|m| m.press > 0.9).count();
        let open = mouths.iter().map(|m| m.jaw).fold(0.0, f64::max);
        assert!(shut >= 2 && open > 0.5, "{shut} {open}");
        assert_eq!(say.at(40.0, 24.0), Mouth::default());
    }
}
