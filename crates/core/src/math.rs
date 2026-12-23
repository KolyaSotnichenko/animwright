use glam::{DMat3, DVec3};
use serde::{Deserialize, Serialize};

/// Converts an authored `[left, forward, up]` vector to engine space.
pub fn authored(v: &[f64]) -> DVec3 {
    DVec3::new(v[0], -v[1], v[2])
}

/// Rotation from `[pitch forward, yaw left, roll left]` in degrees.
pub fn turn(v: &[f64]) -> DMat3 {
    DMat3::from_rotation_z(v[1].to_radians())
        * DMat3::from_rotation_x(v[0].to_radians())
        * DMat3::from_rotation_y(v[2].to_radians())
}

/// Orthonormal basis with the first axis along `main` and the second as close
/// to `side` as possible.
pub fn frame(main: DVec3, side: DVec3) -> DMat3 {
    let x = main.normalize_or(DVec3::X);
    let y = (side - x * side.dot(x)).normalize_or(x.any_orthonormal_vector());
    DMat3::from_cols(x, y, x.cross(y))
}

/// Smallest rotation that takes unit vector `a` to unit vector `b`.
pub fn swing(a: DVec3, b: DVec3) -> DMat3 {
    let v = a.cross(b);
    let k = DMat3::from_cols(DVec3::new(0.0, v.z, -v.y), DVec3::new(-v.z, 0.0, v.x), DVec3::new(v.y, -v.x, 0.0));
    DMat3::IDENTITY + k + k * k * (1.0 / (1.0 + a.dot(b)).max(0.02))
}

pub struct Limb {
    pub middle: DVec3,
    pub end: DVec3,
    /// How far the target was out of reach. Zero when it was reached.
    pub missed_by: f64,
}

/// Two-bone IK. `pole` is the direction in which the middle joint bends.
pub fn two_bone(root: DVec3, target: DVec3, upper: f64, lower: f64, pole: DVec3) -> Limb {
    let to_target = target - root;
    let distance = to_target.length();
    let reach = distance.clamp((upper - lower).abs() + 0.01, (upper + lower) * 0.998);
    let u = to_target.normalize_or(DVec3::NEG_Z);
    let along = (upper * upper - lower * lower + reach * reach) / (2.0 * reach);
    let height = (upper * upper - along * along).max(0.0).sqrt();
    let bend = (pole - u * pole.dot(u)).normalize_or(u.any_orthonormal_vector());
    Limb { middle: root + u * along + bend * height, end: root + u * reach, missed_by: distance - reach }
}

/// How a value goes from one key to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ease {
    /// Through the keys without a corner, and without going past them.
    #[default]
    Smooth,
    /// At an even speed, as a motor turns.
    Linear,
    /// Faster and faster, as something falls or slams shut.
    In,
    /// Slower and slower, as something runs out of speed.
    Out,
    /// Stays, and jumps at the next key.
    Hold,
}

/// Shape-preserving cubic interpolation (Fritsch-Carlson): it never overshoots
/// a key, so a planted foot stays planted.
pub struct Curve {
    frames: Vec<f64>,
    values: Vec<Vec<f64>>,
    slopes: Vec<Vec<f64>>,
    eases: Vec<Ease>,
}

impl Curve {
    /// A smooth curve. `keys` must be sorted by frame, without duplicates. `period` makes it repeat.
    pub fn new(keys: &[(f64, Vec<f64>)], period: Option<f64>) -> Self {
        let keys: Vec<_> = keys.iter().map(|(frame, value)| (*frame, value.clone(), Ease::Smooth)).collect();
        Self::eased(&keys, period, None)
    }

    /// `advance` is how much the curve grows with every period.
    pub fn eased(keys: &[(f64, Vec<f64>, Ease)], period: Option<f64>, advance: Option<&[f64]>) -> Self {
        let mut frames = Vec::new();
        let mut values: Vec<Vec<f64>> = Vec::new();
        let mut eases = Vec::new();
        let shifts: &[f64] = if period.is_some() { &[-1.0, 0.0, 1.0, 2.0] } else { &[0.0] };
        for shift in shifts {
            for (frame, value, ease) in keys {
                frames.push(frame + shift * period.unwrap_or(0.0));
                let grown = |d: usize| shift * advance.map_or(0.0, |a| a[d]);
                values.push(value.iter().enumerate().map(|(d, v)| v + grown(d)).collect());
                eases.push(*ease);
            }
        }
        let n = frames.len();
        let dims = values.first().map_or(0, Vec::len);
        let mut slopes = vec![vec![0.0; dims]; n];
        for i in 1..n.saturating_sub(1) {
            let before = frames[i] - frames[i - 1];
            let after = frames[i + 1] - frames[i];
            for d in 0..dims {
                let a = (values[i][d] - values[i - 1][d]) / before;
                let b = (values[i + 1][d] - values[i][d]) / after;
                if a * b > 0.0 {
                    let (w1, w2) = (2.0 * after + before, after + 2.0 * before);
                    slopes[i][d] = (w1 + w2) / (w1 / a + w2 / b);
                }
            }
        }
        Self { frames, values, slopes, eases }
    }

    pub fn at(&self, frame: f64) -> Vec<f64> {
        let n = self.frames.len();
        if n == 1 {
            return self.values[0].clone();
        }
        let i = self.frames.partition_point(|f| *f <= frame).saturating_sub(1).min(n - 2);
        let h = self.frames[i + 1] - self.frames[i];
        let t = ((frame - self.frames[i]) / h).clamp(0.0, 1.0);
        let share = match self.eases[i] {
            Ease::Smooth => None,
            Ease::Linear => Some(t),
            Ease::In => Some(t * t),
            Ease::Out => Some(t * (2.0 - t)),
            Ease::Hold => Some(if t < 1.0 { 0.0 } else { 1.0 }),
        };
        if let Some(share) = share {
            return self.values[i].iter().zip(&self.values[i + 1]).map(|(a, b)| a + (b - a) * share).collect();
        }
        let (t2, t3) = (t * t, t * t * t);
        (0..self.values[i].len())
            .map(|d| {
                (2.0 * t3 - 3.0 * t2 + 1.0) * self.values[i][d]
                    + (t3 - 2.0 * t2 + t) * h * self.slopes[i][d]
                    + (3.0 * t2 - 2.0 * t3) * self.values[i + 1][d]
                    + (t3 - t2) * h * self.slopes[i + 1][d]
            })
            .collect()
    }
}
