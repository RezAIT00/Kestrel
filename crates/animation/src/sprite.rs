use crate::{AnimationError, Marker, Playback, Playhead, Result, Step, Timeline, duration, time};

/// An atlas or texture ID held for a positive duration in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteFrame {
    pub index: u32,
    pub duration: f32,
}

impl SpriteFrame {
    pub fn new(index: u32, duration: f32) -> Self {
        Self { index, duration }
    }
}

#[derive(Clone, Debug)]
pub struct SpriteClip {
    frames: Vec<SpriteFrame>,
    ends: Vec<f32>,
    timeline: Timeline,
}

impl SpriteClip {
    pub fn new(frames: Vec<SpriteFrame>) -> Result<Self> {
        Self::build(frames, None)
    }

    fn build(frames: Vec<SpriteFrame>, fps: Option<f32>) -> Result<Self> {
        if frames.is_empty() {
            return Err(AnimationError::Empty("sprite clip"));
        }
        let mut total = 0.0_f64;
        let mut ends = Vec::with_capacity(frames.len());
        for (i, frame) in frames.iter().enumerate() {
            duration(frame.duration)?;
            total = match fps {
                Some(rate) => (i + 1) as f64 / rate as f64,
                None => total + frame.duration as f64,
            };
            let end = total as f32;
            if ends.last().is_some_and(|prev| end <= *prev) {
                return Err(AnimationError::InvalidDuration);
            }
            ends.push(end);
        }
        Ok(Self {
            frames,
            ends,
            timeline: Timeline::new(total as f32)?,
        })
    }

    pub fn uniform(indices: impl IntoIterator<Item = u32>, fps: f32) -> Result<Self> {
        duration(fps)?;
        Self::build(
            indices
                .into_iter()
                .map(|i| SpriteFrame::new(i, fps.recip()))
                .collect(),
            Some(fps),
        )
    }

    pub fn with_markers(mut self, markers: Vec<Marker>) -> Result<Self> {
        self.timeline = self.timeline.with_markers(markers)?;
        Ok(self)
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    pub fn frames(&self) -> &[SpriteFrame] {
        &self.frames
    }

    pub fn play(&self, mode: Playback) -> SpritePlayer<'_> {
        SpritePlayer {
            clip: self,
            head: self.timeline.play(mode),
            position: 0,
        }
    }

    fn position(&self, t: f32) -> usize {
        self.ends
            .partition_point(|&end| end <= t)
            .min(self.frames.len() - 1)
    }

    /// Clamped sampling. A frame owns its start time and the final frame holds at the end.
    pub fn sample(&self, seconds: f32) -> Result<u32> {
        time(seconds)?;
        Ok(self.frames[self.position(seconds)].index)
    }
}

#[derive(Clone, Debug)]
pub struct SpritePlayer<'a> {
    clip: &'a SpriteClip,
    head: Playhead<'a>,
    position: usize,
}

impl<'a> SpritePlayer<'a> {
    pub fn frame(&self) -> u32 {
        self.clip.frames[self.position].index
    }

    pub fn time(&self) -> f32 {
        self.head.time()
    }

    pub fn is_finished(&self) -> bool {
        self.head.is_finished()
    }

    pub fn seek(&mut self, seconds: f32) -> Result<()> {
        self.head.seek(seconds)?;
        self.position = self.clip.position(self.time());
        Ok(())
    }

    pub fn advance(&mut self, delta: f32) -> Result<Step<'a>> {
        let step = self.head.advance(delta)?;
        let t = step.time();
        let ends = &self.clip.ends;
        if t >= ends[self.position] || (self.position > 0 && t < ends[self.position - 1]) {
            self.position = self.clip.position(t);
        }
        Ok(step)
    }
}
