use crate::Mixer;
use std::fmt;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;
#[cfg(windows)]
use windows::Backend;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[allow(unsafe_code)]
mod web;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web::Backend;

/// Plain JS for miniquad. Load as a classic script after gl.js and before load().
pub const WEB_PLUGIN: &str = include_str!("../../js/kestrel_audio.js");
const BLOCKS: usize = 4;

/// Failure to open or refill a platform output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputError {
    /// Playback requires a sample rate in 8000..=96000 Hz.
    InvalidRate,
    /// Mixer and output sample rates differ.
    RateMismatch,
    /// Platform has no built-in playback backend.
    Unsupported,
    /// Web Audio/plugin missing, closed or unavailable.
    WebUnavailable,
    /// WinMM operation and MMRESULT code.
    Windows(&'static str, u32),
}

impl fmt::Display for OutputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRate => write!(f, "output sample rate must be 8000..=96000 Hz"),
            Self::RateMismatch => write!(f, "mixer and output sample rates differ"),
            Self::Unsupported => write!(f, "no built-in audio output on this platform"),
            Self::WebUnavailable => write!(f, "Web Audio unavailable (check the miniquad plugin)"),
            Self::Windows(operation, code) => write!(f, "{operation} failed with MMRESULT {code}"),
        }
    }
}

impl std::error::Error for OutputError {}

/// Optional game-thread playback. Refill every frame, ideally at 30 Hz or faster.
/// Dropping the output stops queued audio and releases the device.
pub struct Output {
    backend: Backend,
    rate: u32,
    buffer: Vec<f32>,
}

impl Output {
    /// Open the default Windows or Web Audio output at the mixer's rate.
    /// Browsers may defer playback until a user gesture.
    pub fn open(sample_rate: u32) -> Result<Self, OutputError> {
        if !(8000..=96_000).contains(&sample_rate) {
            return Err(OutputError::InvalidRate);
        }
        let samples = sample_rate.div_ceil(80) as usize * 2;
        Ok(Self {
            backend: Backend::open(sample_rate, samples)?,
            rate: sample_rate,
            buffer: vec![0.0; samples],
        })
    }

    /// Queue up to four ~12.5 ms blocks, returning the number of stereo frames
    /// submitted. A full queue or suspended context returns zero. On a write
    /// error the mixer may already have advanced by one unsent block.
    pub fn pump(&mut self, mixer: &mut Mixer) -> Result<usize, OutputError> {
        if self.rate != mixer.sample_rate() {
            return Err(OutputError::RateMismatch);
        }
        let mut frames = 0;
        for _ in 0..BLOCKS {
            if !self.backend.ready()? {
                break;
            }
            mixer.mix(&mut self.buffer);
            self.backend.write(&self.buffer)?;
            frames += self.buffer.len() / 2;
        }
        Ok(frames)
    }
}

#[cfg(not(any(windows, all(target_arch = "wasm32", target_os = "unknown"))))]
enum Backend {}

#[cfg(not(any(windows, all(target_arch = "wasm32", target_os = "unknown"))))]
impl Backend {
    fn open(_: u32, _: usize) -> Result<Self, OutputError> {
        Err(OutputError::Unsupported)
    }

    fn ready(&mut self) -> Result<bool, OutputError> {
        match *self {}
    }

    fn write(&mut self, _: &[f32]) -> Result<(), OutputError> {
        match *self {}
    }
}
