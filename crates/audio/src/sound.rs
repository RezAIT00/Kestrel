use crate::{AudioError, Frame, require, validate_rate};
use std::{fmt, sync::Arc};

/// Immutable stereo PCM in RAM. Clones and playing voices share the samples.
#[derive(Clone)]
pub struct Sound {
    sample_rate: u32,
    frames: Arc<Vec<Frame>>,
}

impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sound")
            .field("sample_rate", &self.sample_rate)
            .field("frames", &self.frames.len())
            .finish()
    }
}

impl Sound {
    /// Expand finite mono samples to both channels, clipping to -1..=1.
    pub fn from_mono(sample_rate: u32, samples: &[f32]) -> Result<Self, AudioError> {
        Self::collect(sample_rate, samples.iter().map(|&s| [s, s]))
    }

    /// Copy finite left/right frames, clipping to -1..=1.
    pub fn from_stereo(sample_rate: u32, frames: &[[f32; 2]]) -> Result<Self, AudioError> {
        Self::collect(sample_rate, frames.iter().copied())
    }

    pub(crate) fn collect(
        sample_rate: u32,
        input: impl ExactSizeIterator<Item = Frame>,
    ) -> Result<Self, AudioError> {
        validate_rate(sample_rate)?;
        if input.len() == 0 {
            return Err(AudioError::EmptySound);
        }
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(input.len())
            .map_err(|_| AudioError::AllocationFailed)?;
        for [left, right] in input {
            require(left.is_finite() && right.is_finite(), "sample")?;
            frames.push([left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0)]);
        }
        Ok(Self {
            sample_rate,
            frames: Arc::new(frames),
        })
    }

    /// Decode a little-endian RIFF/WAVE file. Supports mono/stereo PCM
    /// (8/16/24/32 bit), IEEE float (32/64 bit), and their extensible forms.
    pub fn from_wav(bytes: &[u8]) -> Result<Self, AudioError> {
        use AudioError::InvalidWav;
        if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(InvalidWav("expected RIFF/WAVE header"));
        }
        let mut chunks = bytes[8..]
            .get(4..le32(&bytes[4..]) as usize)
            .ok_or(InvalidWav("invalid RIFF length"))?;
        let (mut format, mut data) = (None, None);
        while !chunks.is_empty() {
            let (header, rest) = chunks
                .split_at_checked(8)
                .ok_or(InvalidWav("short chunk header"))?;
            let len = le32(&header[4..]) as usize;
            let (body, tail) = rest
                .split_at_checked(len)
                .ok_or(InvalidWav("truncated chunk"))?;
            match &header[..4] {
                b"fmt " if format.replace(body).is_some() => {
                    return Err(InvalidWav("duplicate fmt chunk"));
                }
                b"data" if data.replace(body).is_some() => {
                    return Err(InvalidWav("duplicate data chunk"));
                }
                _ => {}
            }
            // RIFF aligns chunks to words. Some encoders omit the last pad byte.
            chunks = if len % 2 == 1 && !tail.is_empty() {
                &tail[1..]
            } else {
                tail
            };
        }
        let fmt = format.ok_or(InvalidWav("missing fmt chunk"))?;
        let data = data.ok_or(InvalidWav("missing data chunk"))?;
        if fmt.len() < 16 {
            return Err(InvalidWav("short fmt chunk"));
        }
        let mut format = le16(fmt);
        let channels = le16(&fmt[2..]);
        let sample_rate = le32(&fmt[4..]);
        let byte_rate = le32(&fmt[8..]);
        let align = le16(&fmt[12..]);
        let bits = le16(&fmt[14..]);
        validate_rate(sample_rate)?;
        if format == 0xfffe {
            // WAVEFORMATEXTENSIBLE stores a low-word format tag inside a GUID.
            const GUID_TAIL: [u8; 14] =
                [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
            if fmt.len() < 40
                || le16(&fmt[16..]) < 22
                || 18 + usize::from(le16(&fmt[16..])) > fmt.len()
            {
                return Err(InvalidWav("truncated extensible fmt"));
            }
            let valid_bits = le16(&fmt[18..]);
            if fmt[26..40] == GUID_TAIL && valid_bits <= bits {
                // A smaller valid PCM width is left-aligned in its container.
                format = le16(&fmt[24..]);
            }
        }
        if channels != 1 && channels != 2
            || !matches!((format, bits), (1, 8 | 16 | 24 | 32) | (3, 32 | 64))
        {
            return Err(AudioError::UnsupportedWav {
                format,
                channels,
                bits,
            });
        }
        let width = bits / 8;
        if align != width * channels || byte_rate != sample_rate * u32::from(align) {
            return Err(InvalidWav("inconsistent block alignment or byte rate"));
        }
        if !data.len().is_multiple_of(usize::from(align)) {
            return Err(InvalidWav("incomplete frame"));
        }
        let decode = |s: &[u8]| match (format, bits) {
            (1, 8) => (f32::from(s[0]) - 128.0) / 128.0,
            (1, 16) => (le16(s) as i16) as f32 / 32768.0,
            (1, 24) => i32::from_le_bytes([0, s[0], s[1], s[2]]) as f32 / 2147483648.0,
            (1, 32) => (le32(s) as i32) as f32 / 2147483648.0,
            (3, 32) => f32::from_bits(le32(s)),
            (3, 64) => f64::from_le_bytes(s[..8].try_into().unwrap()) as f32,
            _ => unreachable!(),
        };
        Self::collect(
            sample_rate,
            data.chunks_exact(usize::from(align)).map(|frame| {
                let left = decode(frame);
                let right = if channels == 1 {
                    left
                } else {
                    decode(&frame[usize::from(width)..])
                };
                [left, right]
            }),
        )
    }

    /// Source frames per second.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Decoded stereo frames, each ordered left then right.
    pub fn frames(&self) -> &[[f32; 2]] {
        &self.frames
    }

    /// Length in seconds at normal pitch.
    pub fn duration(&self) -> f32 {
        self.frames.len() as f32 / self.sample_rate as f32
    }
}

fn le16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}
