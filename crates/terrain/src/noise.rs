use glam::Vec2;

/// Seeded 2D gradient noise. Inputs are in lattice units, with no small repeat table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Noise {
    pub seed: u64,
}

// SplitMix64 finalizer, shared by the noise lattice and spatial scatter.
pub(crate) fn hash(seed: u64, x: i32, z: i32) -> u64 {
    let key = ((x as u32 as u64) << 32) | z as u32 as u64;
    let mut v = (key ^ seed.wrapping_mul(0xd6e8feb86659fd93)).wrapping_add(0x9e3779b97f4a7c15);
    v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
    v ^ (v >> 31)
}

pub(crate) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Noise {
    pub const fn new(seed: u64) -> Self {
        Self { seed }
    }

    /// Quintic interpolation, approximately zero mean, clamped to [-1, 1].
    /// Returns zero for non-finite inputs.
    pub fn sample(self, point: Vec2) -> f32 {
        if !point.is_finite() {
            return 0.0;
        }
        let floor = point.floor();
        let f = point - floor;
        let cell = floor.as_ivec2();
        let gradient = |x: i32, y: i32| {
            let dx = f.x - x as f32;
            let dy = f.y - y as f32;
            let key = hash(self.seed, cell.x.wrapping_add(x), cell.y.wrapping_add(y));
            let a = if key & 1 == 0 { dx } else { -dx };
            let b = if key & 2 == 0 { dy } else { -dy };
            match (key >> 2) & 3 {
                0 => a,
                1 => b,
                _ => (a + b) * std::f32::consts::FRAC_1_SQRT_2,
            }
        };
        let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let row = |y| gradient(0, y) * (1.0 - fade.x) + gradient(1, y) * fade.x;
        ((row(0) * (1.0 - fade.y) + row(1) * fade.y) * std::f32::consts::SQRT_2).clamp(-1.0, 1.0)
    }

    /// Normalized fractal Brownian motion in [-1, 1]. Up to 16 octaves.
    pub fn fbm(self, point: Vec2, octaves: u8) -> f32 {
        self.fractal(point, octaves, false)
    }

    /// Folded noise with sharp ridgelines in [0, 1]. Up to 16 octaves.
    pub fn ridged(self, point: Vec2, octaves: u8) -> f32 {
        self.fractal(point, octaves, true)
    }

    fn fractal(self, mut point: Vec2, octaves: u8, ridges: bool) -> f32 {
        if octaves == 0 || !point.is_finite() {
            return 0.0;
        }
        let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
        for _ in 0..octaves.min(16) {
            let n = self.sample(point);
            let ridge = 1.0 - n.abs();
            sum += weight * if ridges { ridge * ridge } else { n };
            total += weight;
            weight *= 0.5;
            // Double frequency and rotate to suppress axis-aligned artifacts.
            point = Vec2::new(1.6 * point.x - 1.2 * point.y, 1.2 * point.x + 1.6 * point.y)
                + Vec2::new(13.31, 37.79);
        }
        sum / total
    }
}
