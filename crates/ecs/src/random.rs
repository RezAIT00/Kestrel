/// A reproducible SplitMix64 stream for gameplay and procedural content.
/// Store it as a world resource to give each simulation its own sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rng(u64);
impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1. / 16_777_216.)
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        let t = self.unit();
        a * (1. - t) + b * t
    }
    pub fn index(&mut self, len: usize) -> Option<usize> {
        let n = len as u64;
        if n == 0 {
            return None;
        }
        let threshold = n.wrapping_neg() % n;
        loop {
            let r = self.next_u64();
            if r >= threshold {
                return Some((r % n) as usize);
            }
        }
    }
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.index(i + 1).unwrap();
            items.swap(i, j);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeatable_bounds() {
        let mut rng = Rng::new(0);
        assert_eq!(rng.index(0), None);
        let mut other = rng;
        for _ in 0..1000 {
            assert_eq!(rng.next_u64(), other.next_u64());
            let v = rng.unit();
            assert!((0.0..1.0).contains(&v));
            assert_eq!(v, other.unit());
        }
    }
}
