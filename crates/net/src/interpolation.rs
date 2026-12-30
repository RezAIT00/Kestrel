use std::collections::VecDeque;

use crate::Tick;

/// A bounded history for rendering remote state a few ticks in the past.
/// Samples may arrive out of order. The newest distinct ticks are retained.
#[derive(Debug, Clone)]
pub struct InterpolationBuffer<T> {
    samples: VecDeque<(Tick, T)>,
    capacity: usize,
}

impl<T> InterpolationBuffer<T> {
    /// Create a history. Capacity is clamped to at least one sample.
    pub fn new(capacity: usize) -> Self {
        Self {
            samples: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    /// Number of retained ticks.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether any sample is available.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Clear the history, for example on a teleport or connection reset.
    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// Insert or replace a tick. Returns false if it is already too old.
    pub fn insert(&mut self, tick: Tick, state: T) -> bool {
        let mut index = self.samples.partition_point(|(t, _)| *t < tick);
        if let Some((t, existing)) = self.samples.get_mut(index)
            && *t == tick
        {
            *existing = state;
            return true;
        }
        if self.len() == self.capacity {
            if index == 0 {
                return false;
            }
            self.samples.pop_front();
            index -= 1;
        }
        self.samples.insert(index, (tick, state));
        true
    }

    /// Sample at `tick + fraction` using the actual spacing of the available
    /// ticks. Clamp outside the history, with no extrapolation. Returns None
    /// if empty or if the fraction is outside 0..=1 (including NaN).
    ///
    /// ```
    /// use kestrel_net::InterpolationBuffer;
    /// let mut positions = InterpolationBuffer::new(8);
    /// positions.insert(10, 1.0);
    /// positions.insert(13, 4.0);
    /// assert_eq!(positions.sample(11, 0.5, |a, b, t| a + (b - a) * t), Some(2.5));
    /// ```
    pub fn sample(
        &self,
        tick: Tick,
        fraction: f32,
        interpolate: impl FnOnce(&T, &T, f32) -> T,
    ) -> Option<T>
    where
        T: Clone,
    {
        if !(0.0..=1.0).contains(&fraction) {
            return None;
        }
        let index = self.samples.partition_point(|(t, _)| *t <= tick);
        if index == 0 {
            return Some(self.samples.front()?.1.clone());
        }
        let (a_tick, a) = &self.samples[index - 1];
        let Some((b_tick, b)) = self.samples.get(index) else {
            return Some(a.clone());
        };
        if tick == *a_tick && fraction == 0.0 {
            return Some(a.clone());
        }
        // Subtract while still in integer space to preserve sub-tick precision
        // for long-running sessions.
        let alpha = ((tick - a_tick) as f32 + fraction) / (b_tick - a_tick) as f32;
        Some(interpolate(a, b, alpha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_reorders_replaces_and_evicts() {
        let mut samples = InterpolationBuffer::new(2);
        let lerp = |a: &f32, b: &f32, t: f32| a + (b - a) * t;
        assert_eq!(samples.sample(0, 0.0, lerp), None);
        let start = Tick::MAX - 8;
        assert!(samples.insert(start + 4, 8.0));
        assert!(samples.insert(start, 1.0));
        assert!(samples.insert(start, 0.0));
        assert_eq!(samples.sample(start + 1, 0.5, lerp), Some(3.0));
        assert_eq!(samples.sample(0, 0.0, lerp), Some(0.0));
        assert_eq!(samples.sample(Tick::MAX, 0.5, lerp), Some(8.0));
        assert_eq!(samples.sample(start, f32::NAN, lerp), None);
        assert!(samples.insert(start + 2, 5.0));
        assert!(!samples.insert(start, -1.0));
        assert_eq!(samples.sample(start, 0.0, lerp), Some(5.0));
        samples.clear();
        assert!(samples.is_empty());
    }
}
