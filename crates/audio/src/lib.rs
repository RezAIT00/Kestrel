//! Stereo game audio with a device-independent, sample-clocked mixer.
//!
//! ```
//! use kestrel_audio::{Mixer, Sfx};
//!
//! let mut mixer = Mixer::default();
//! let click = Sfx::click().render(mixer.sample_rate())?;
//! let id = mixer.play(&click);
//! mixer.voice_mut(id).unwrap().set_pan(-0.5)?;
//! let mut stereo = [0.0; 1024];
//! mixer.mix(&mut stereo);
//! # Ok::<(), kestrel_audio::AudioError>(())
//! ```
//!
//! For playback, call [`Output::pump`] each frame instead of mixing by hand.
//! The browser host must load [`WEB_PLUGIN`] after miniquad's gl.js, before load().

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod bus;
mod mixer;
mod output;
mod sfx;
mod sound;
mod spatial;

pub use bus::{Bus, BusId, Effect};
pub use mixer::{Loop, Mixer, PlayOptions, Voice, VoiceId};
pub use output::{Output, OutputError, WEB_PLUGIN};
pub use sfx::Sfx;
pub use sound::Sound;
pub use spatial::Spatial;

use std::fmt;

/// Configuration and input errors. Device errors use [`OutputError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    /// Sample rates are in Hz, from 1 through 384,000.
    InvalidSampleRate,
    /// Invalid or non-finite parameter. The payload names the failing field.
    InvalidParameter(&'static str),
    /// No complete frames in the input.
    EmptySound,
    /// Inconsistent, duplicated or missing WAV data.
    InvalidWav(&'static str),
    /// Unsupported WAV format tag, channel count or bit depth.
    UnsupportedWav {
        /// Numeric WAV format tag.
        format: u16,
        /// Number of channels.
        channels: u16,
        /// Storage bits per sample.
        bits: u16,
    },
    /// PCM or effect storage exceeds the available capacity.
    AllocationFailed,
    /// The supplied bus index does not exist in this mixer.
    InvalidBus,
    /// Loop must contain at least one frame and fit within the clip.
    InvalidLoop,
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate => write!(f, "expected a sample rate of 1..=384000 Hz"),
            Self::InvalidParameter(name) => write!(f, "invalid audio parameter {name}"),
            Self::EmptySound => write!(f, "sound contains no frames"),
            Self::InvalidWav(reason) => write!(f, "invalid WAV ({reason})"),
            Self::UnsupportedWav {
                format,
                channels,
                bits,
            } => write!(
                f,
                "unsupported WAV format {format}, {channels} channel(s), {bits} bits"
            ),
            Self::AllocationFailed => write!(f, "insufficient audio buffer capacity"),
            Self::InvalidBus => write!(f, "no such audio bus"),
            Self::InvalidLoop => write!(f, "loop range is empty or outside this sound"),
        }
    }
}

impl std::error::Error for AudioError {}

fn validate_rate(rate: u32) -> Result<(), AudioError> {
    if (1..=384_000).contains(&rate) {
        Ok(())
    } else {
        Err(AudioError::InvalidSampleRate)
    }
}

fn require(valid: bool, name: &'static str) -> Result<(), AudioError> {
    valid
        .then_some(())
        .ok_or(AudioError::InvalidParameter(name))
}

type Frame = [f32; 2];
const SILENCE: Frame = [0.0; 2];
const BLOCK: usize = 256;
