use crate::{
    AudioError, BLOCK, Bus, BusId, Frame, SILENCE, Sound, Spatial, bus::Gain, require,
    spatial::Listeners, validate_rate,
};
use glam::{Quat, Vec2, Vec3};

/// Playback boundaries in source frames. Interpolation wraps across loop seams.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Loop {
    /// Stop at the end of the sound.
    #[default]
    Once,
    /// Repeat the entire sound.
    Full,
    /// Play from zero once, then repeat `start..end`, excluding `end`.
    Region {
        /// First frame of the repeating section.
        start: usize,
        /// First frame outside the repeating section.
        end: usize,
    },
}

impl Loop {
    fn bounds(self, length: usize) -> Result<(Option<usize>, usize), AudioError> {
        match self {
            Self::Once => Ok((None, length)),
            Self::Full => Ok((Some(0), length)),
            Self::Region { start, end } if start < end && end <= length => Ok((Some(start), end)),
            Self::Region { .. } => Err(AudioError::InvalidLoop),
        }
    }
}

/// Initial voice parameters. Defaults to one-shot stereo at normal pitch and gain.
#[derive(Debug, Clone, Copy)]
pub struct PlayOptions {
    /// Linear gain from 0 to 16.
    pub volume: f32,
    /// Playback speed and pitch multiplier from 1/256 to 256.
    pub pitch: f32,
    /// Stereo balance from -1 (left) to +1 (right), added to spatial pan.
    pub pan: f32,
    /// Duration in seconds to fade in from silence.
    pub fade_in: f32,
    /// Playback boundaries.
    pub looping: Loop,
    /// Destination mixer bus.
    pub bus: BusId,
    /// Positional playback. Point sources are collapsed to mono before panning.
    pub spatial: Spatial,
}

impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pitch: 1.0,
            pan: 0.0,
            fade_in: 0.0,
            looping: Loop::Once,
            bus: BusId::MASTER,
            spatial: Spatial::None,
        }
    }
}

/// A playback handle scoped to its originating mixer. Finishing another
/// voice or reusing its storage never changes this handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VoiceId(u64);

/// One playback instance. Obtain through [`Mixer::voice`] or [`Mixer::voice_mut`].
pub struct Voice {
    id: VoiceId,
    sound: Sound,
    rate: u32,
    // Units of 1 / output_rate source frames. Whole-Hz increments at pitch
    // 1 remain exact, including e.g. 44.1 kHz to 48 kHz boundaries.
    cursor: f64,
    step: f64,
    repeat: Option<usize>,
    end: usize,
    gain: Gain,
    stop_after_fade: bool,
    paused: bool,
    pan: f32,
    spatial: Spatial,
    bus: BusId,
}

impl Voice {
    /// Fractional source frame that will play next.
    pub fn position(&self) -> f64 {
        self.cursor / f64::from(self.rate)
    }

    /// Jump to a source frame before the current end boundary.
    pub fn seek(&mut self, frame: usize) -> Result<(), AudioError> {
        require(frame < self.end, "seek frame")?;
        self.cursor = frame as f64 * f64::from(self.rate);
        Ok(())
    }

    /// Change playback speed and pitch, keeping the current fractional position.
    pub fn set_pitch(&mut self, pitch: f32) -> Result<(), AudioError> {
        require((1.0 / 256.0..=256.0).contains(&pitch), "pitch")?;
        self.step = f64::from(pitch) * f64::from(self.sound.sample_rate());
        Ok(())
    }

    /// Set balance in -1..=1. Center preserves both channels at unity.
    pub fn set_pan(&mut self, pan: f32) -> Result<(), AudioError> {
        require((-1.0..=1.0).contains(&pan), "pan")?;
        self.pan = pan;
        Ok(())
    }

    /// Move a point source or switch between positional and stereo playback.
    pub fn set_spatial(&mut self, spatial: Spatial) -> Result<(), AudioError> {
        spatial.validate()?;
        self.spatial = spatial;
        Ok(())
    }

    /// Change loop boundaries. Positions past a new loop end wrap immediately.
    pub fn set_loop(&mut self, looping: Loop) -> Result<(), AudioError> {
        (self.repeat, self.end) = looping.bounds(self.sound.frames().len())?;
        self.wrap();
        Ok(())
    }

    /// Pause or resume both playback and voice fades.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Whether this voice's playhead is frozen.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Current linear gain before spatial attenuation and bus processing.
    pub fn volume(&self) -> f32 {
        self.gain.value()
    }

    /// Set gain in 0..=16 immediately, canceling any fade.
    pub fn set_volume(&mut self, volume: f32) -> Result<(), AudioError> {
        self.fade_to(volume, 0.0)
    }

    /// Linearly ramp to a new gain. Replaces any existing fade, including a fade-out.
    pub fn fade_to(&mut self, volume: f32, seconds: f32) -> Result<(), AudioError> {
        self.gain.fade(volume, seconds, self.rate)?;
        self.stop_after_fade = false;
        Ok(())
    }

    /// Fade to silence and finish the voice. Zero stops on the next mix.
    pub fn fade_out(&mut self, seconds: f32) -> Result<(), AudioError> {
        self.fade_to(0.0, seconds)?;
        self.stop_after_fade = true;
        Ok(())
    }

    fn wrap(&mut self) {
        let rate = f64::from(self.rate);
        let end = self.end as f64 * rate;
        if self.cursor >= end
            && let Some(start) = self.repeat
        {
            self.cursor =
                start as f64 * rate + (self.cursor - end) % ((self.end - start) as f64 * rate);
        }
    }

    fn finished(&self) -> bool {
        self.cursor >= self.end as f64 * f64::from(self.rate)
            || (self.stop_after_fade && !self.gain.fading())
    }

    fn mix_into(&mut self, out: &mut [Frame], listeners: &Listeners) {
        if self.paused || self.finished() {
            return;
        }
        let [left, right] = listeners.gains(self.spatial, self.pan);
        let point = self.spatial != Spatial::None;
        let seam = self.repeat.unwrap_or(self.end - 1);
        let rate = f64::from(self.rate);
        // Common case: consume contiguous runs without a per-frame resampler.
        if self.step == rate && self.cursor % rate == 0.0 && !self.gain.fading() && !point {
            let mut rest = out;
            let gains = [left * self.gain.value(), right * self.gain.value()];
            while !rest.is_empty() && !self.finished() {
                let first = self.position() as usize;
                let len = rest.len().min(self.end - first);
                let src = &self.sound.frames()[first..first + len];
                for (dst, s) in rest.iter_mut().zip(src) {
                    dst[0] += s[0] * gains[0];
                    dst[1] += s[1] * gains[1];
                }
                self.cursor += len as f64 * rate;
                self.wrap();
                rest = &mut rest[len..];
            }
            return;
        }
        for dst in out {
            let position = self.position();
            let frame = position as usize;
            let frac = (position - frame as f64) as f32;
            let src = self.sound.frames();
            let a = src[frame];
            let b = src[if frame + 1 == self.end {
                seam
            } else {
                frame + 1
            }];
            let mut l = a[0] + (b[0] - a[0]) * frac;
            let mut r = a[1] + (b[1] - a[1]) * frac;
            if point {
                l = (l + r) * 0.5;
                r = l;
            }
            let gain = self.gain.next();
            dst[0] += l * (left * gain);
            dst[1] += r * (right * gain);
            self.cursor += self.step;
            self.wrap();
            if self.finished() {
                break;
            }
        }
    }
}

/// A headless stereo mixer. Time advances only when [`mix`](Self::mix) is called.
/// Voices with different source rates share one output clock.
pub struct Mixer {
    sample_rate: u32,
    voices: Vec<Voice>,
    next_id: u64,
    buses: Vec<Bus>,
    listeners: Listeners,
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new(48_000).expect("valid default sample rate")
    }
}

impl Mixer {
    /// Create an empty mixer at the given output sample rate in Hz.
    pub fn new(sample_rate: u32) -> Result<Self, AudioError> {
        validate_rate(sample_rate)?;
        Ok(Self {
            sample_rate,
            voices: Vec::new(),
            next_id: 0,
            buses: vec![Bus::new(sample_rate)],
            listeners: Listeners::default(),
        })
    }

    /// Output frames per second.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Set the screen listener in pixels and clockwise radians. Defaults to the origin at zero.
    pub fn set_listener_2d(&mut self, position: Vec2, angle: f32) -> Result<(), AudioError> {
        self.listeners.set_2d(position, angle)
    }

    /// Set world listener in meters. Rotation transforms local axes to world
    /// space, with +X right and -Z forward. Defaults to identity at the origin.
    pub fn set_listener_3d(&mut self, position: Vec3, rotation: Quat) -> Result<(), AudioError> {
        self.listeners.set_3d(position, rotation)
    }

    /// Add an independent effects strip feeding the master.
    pub fn add_bus(&mut self) -> BusId {
        let id = BusId(self.buses.len());
        self.buses.push(Bus::new(self.sample_rate));
        id
    }

    /// Get a bus by index. Bus IDs are local to a mixer.
    pub fn bus(&self, id: BusId) -> Option<&Bus> {
        self.buses.get(id.0)
    }

    /// Adjust a bus by index.
    pub fn bus_mut(&mut self, id: BusId) -> Option<&mut Bus> {
        self.buses.get_mut(id.0)
    }

    /// Adjust the master strip.
    pub fn master_mut(&mut self) -> &mut Bus {
        &mut self.buses[0]
    }

    /// Play a one-shot at normal pitch and unity gain on the master.
    pub fn play(&mut self, sound: &Sound) -> VoiceId {
        self.play_with(sound, PlayOptions::default())
            .expect("valid default voice")
    }

    /// Start an independent voice on the next frame. Invalid options leave the mixer unchanged.
    pub fn play_with(
        &mut self,
        sound: &Sound,
        options: PlayOptions,
    ) -> Result<VoiceId, AudioError> {
        self.bus(options.bus).ok_or(AudioError::InvalidBus)?;
        let (repeat, end) = options.looping.bounds(sound.frames().len())?;
        let id = VoiceId(self.next_id);
        let mut voice = Voice {
            id,
            sound: sound.clone(),
            rate: self.sample_rate,
            cursor: 0.0,
            step: 0.0,
            repeat,
            end,
            gain: Gain::new(0.0),
            stop_after_fade: false,
            paused: false,
            pan: 0.0,
            spatial: Spatial::None,
            bus: options.bus,
        };
        voice.set_spatial(options.spatial)?;
        voice.set_pitch(options.pitch)?;
        voice.set_pan(options.pan)?;
        voice.fade_to(options.volume, options.fade_in)?;
        self.voices.push(voice);
        self.next_id = self.next_id.wrapping_add(1);
        Ok(id)
    }

    /// Number of live voices, including paused voices.
    pub fn active_voices(&self) -> usize {
        self.voices.len()
    }

    /// Get a live voice, or None once stopped or finished.
    pub fn voice(&self, id: VoiceId) -> Option<&Voice> {
        self.voices.iter().find(|voice| voice.id == id)
    }

    /// Modify a live voice.
    pub fn voice_mut(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|voice| voice.id == id)
    }

    /// Immediately remove a voice. Returns false for stale handles.
    pub fn stop(&mut self, id: VoiceId) -> bool {
        if let Some(index) = self.voices.iter().position(|voice| voice.id == id) {
            self.voices.swap_remove(index);
            return true;
        }
        false
    }

    /// Remove all voices. Existing bus effect tails will continue to decay.
    pub fn stop_all(&mut self) {
        self.voices.clear();
    }

    /// Overwrite interleaved left/right samples with the mix, clipped to -1..=1.
    /// An odd trailing sample is zeroed and does not advance the clock.
    /// Internal buffers are preallocated. Finishing voices can release shared PCM.
    pub fn mix(&mut self, stereo: &mut [f32]) {
        let (out, tail) = stereo.as_chunks_mut::<2>();
        tail.fill(0.0);
        for block in out.chunks_mut(BLOCK) {
            let n = block.len();
            for bus in &mut self.buses {
                bus.buffer[..n].fill(SILENCE);
            }
            for voice in &mut self.voices {
                voice.mix_into(&mut self.buses[voice.bus.0].buffer[..n], &self.listeners);
            }
            let (master, inputs) = self.buses.split_first_mut().unwrap();
            for bus in inputs {
                for (dst, src) in master.buffer.iter_mut().zip(bus.process(n)) {
                    dst[0] += src[0];
                    dst[1] += src[1];
                }
            }
            block.copy_from_slice(master.process(n));
            for frame in block {
                *frame = frame.map(|v| {
                    if v.is_finite() {
                        v.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                });
            }
        }
        self.voices.retain(|voice| !voice.finished());
    }
}
