use std::fmt;

use crate::{CodecError, Decoder, Encoder, MAX_PAYLOAD_SIZE, Tick};

/// Largest state that fits in a full snapshot message. The header holds a
/// format byte, a u64 tick and a u16 body length.
pub const MAX_SNAPSHOT_SIZE: usize = MAX_PAYLOAD_SIZE - 11;

const FULL: u8 = 0;
const DELTA: u8 = 1;

/// A snapshot could not be built or reconstructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotError {
    /// Invalid or oversized snapshot.
    Codec(CodecError),
    /// A delta needs the exact baseline tick and length used by the sender.
    BaselineRequired(Tick),
}

impl From<CodecError> for SnapshotError {
    fn from(error: CodecError) -> Self {
        Self::Codec(error)
    }
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(error) => error.fmt(f),
            Self::BaselineRequired(tick) => write!(f, "missing matching baseline at tick {tick}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Immutable, application-encoded world state after one tick.
///
/// Keep field order stable to make changed byte ranges small. The application
/// must associate each baseline tick with exactly one byte representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    tick: Tick,
    bytes: Vec<u8>,
}

impl Snapshot {
    /// Capture at most [`MAX_SNAPSHOT_SIZE`] bytes of state.
    pub fn new(tick: Tick, bytes: &[u8]) -> Result<Self, SnapshotError> {
        if bytes.len() > MAX_SNAPSHOT_SIZE {
            return Err(CodecError::LimitExceeded.into());
        }
        Ok(Self {
            tick,
            bytes: bytes.to_vec(),
        })
    }

    /// Captured simulation tick.
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// Reconstructed state bytes, excluding the snapshot header.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Encode a complete snapshot, or a delta against an older baseline
    /// when it saves bytes. Only use a baseline the receiver already has.
    pub fn encode(&self, baseline: Option<&Self>) -> Vec<u8> {
        let delta = baseline
            .filter(|base| base.tick < self.tick)
            .and_then(|base| self.delta(base).ok());
        let mut out = Encoder::new(MAX_PAYLOAD_SIZE);
        let (kind, body) = match delta.as_deref() {
            Some(runs) => (DELTA, runs),
            None => (FULL, self.bytes.as_slice()),
        };
        // Construction limits the full state. The delta is strictly shorter.
        out.put_u8(kind).unwrap();
        out.put_u64(self.tick).unwrap();
        out.put_bytes(body).unwrap();
        out.finish()
    }

    fn delta(&self, base: &Self) -> Result<Vec<u8>, CodecError> {
        let mut runs = Encoder::new(self.bytes.len().saturating_sub(1));
        runs.put_u64(base.tick)?;
        runs.put_u16(base.bytes.len() as u16)?;
        runs.put_u16(self.bytes.len() as u16)?;
        let mut start = None;
        let mut end = 0;
        for (i, &value) in self.bytes.iter().enumerate() {
            if value == base.bytes.get(i).copied().unwrap_or(0) {
                continue;
            }
            // A new offset and length cost four bytes. Merge shorter gaps.
            if let Some(offset) = start
                && i - end > 4
            {
                runs.put_u16(offset as u16)?;
                runs.put_bytes(&self.bytes[offset..end])?;
                start = None;
            }
            start.get_or_insert(i);
            end = i + 1;
        }
        if let Some(offset) = start {
            runs.put_u16(offset as u16)?;
            runs.put_bytes(&self.bytes[offset..end])?;
        }
        Ok(runs.finish())
    }

    /// Decode a full snapshot or reconstruct a delta. A full snapshot ignores
    /// the baseline. For several retained baselines, use [`Self::decode_with`].
    pub fn decode(bytes: &[u8], baseline: Option<&Self>) -> Result<Self, SnapshotError> {
        Self::decode_with(bytes, |_| baseline)
    }

    /// Decode, looking up a baseline by tick only for delta packets.
    pub fn decode_with<'a>(
        bytes: &[u8],
        lookup: impl FnOnce(Tick) -> Option<&'a Self>,
    ) -> Result<Self, SnapshotError> {
        if bytes.len() > MAX_PAYLOAD_SIZE {
            return Err(CodecError::LimitExceeded.into());
        }
        let mut input = Decoder::new(bytes);
        let kind = input.get_u8()?;
        let tick = input.get_u64()?;
        let body = input.get_bytes(MAX_SNAPSHOT_SIZE)?;
        input.finish()?;
        match kind {
            FULL => return Self::new(tick, body),
            DELTA => {}
            _ => return Err(CodecError::Invalid("snapshot kind").into()),
        }
        let mut runs = Decoder::new(body);
        let base_tick = runs.get_u64()?;
        let base_len = usize::from(runs.get_u16()?);
        let target_len = usize::from(runs.get_u16()?);
        if base_len > MAX_SNAPSHOT_SIZE || target_len > MAX_SNAPSHOT_SIZE {
            return Err(CodecError::LimitExceeded.into());
        }
        if base_tick >= tick {
            return Err(CodecError::Invalid("snapshot tick order").into());
        }
        let base = lookup(base_tick)
            .filter(|base| base.tick == base_tick && base.bytes.len() == base_len)
            .ok_or(SnapshotError::BaselineRequired(base_tick))?;
        let mut result = base.bytes.clone();
        result.resize(target_len, 0);
        let mut previous_end = 0;
        while runs.remaining() > 0 {
            let offset = usize::from(runs.get_u16()?);
            let values = runs.get_bytes(MAX_SNAPSHOT_SIZE)?;
            let end = offset + values.len();
            if offset < previous_end || values.is_empty() || end > result.len() {
                return Err(CodecError::Invalid("snapshot change range").into());
            }
            result[offset..end].copy_from_slice(values);
            previous_end = end;
        }
        Ok(Self {
            tick,
            bytes: result,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_round_trip_rejects_bad_baselines_and_malformed_ranges() {
        let base = Snapshot::new(10, &[1; 80]).unwrap();
        let mut data = [1; 96];
        data[0] = 3;
        data[4] = 6;
        data[70] = 2;
        data[80..].fill(0);
        let target = Snapshot::new(12, &data).unwrap();
        let bytes = target.encode(Some(&base));
        assert!(bytes.len() < target.encode(None).len());
        assert_eq!(Snapshot::decode(&bytes, Some(&base)), Ok(target.clone()));
        let wrong_len = Snapshot::new(10, &[]).unwrap();
        for candidate in [None, Some(&target), Some(&wrong_len)] {
            assert_eq!(
                Snapshot::decode(&bytes, candidate),
                Err(SnapshotError::BaselineRequired(10))
            );
        }
        for end in 0..bytes.len() {
            assert!(Snapshot::decode(&bytes[..end], Some(&base)).is_err());
        }
        for (index, value) in [(21, 65535u16), (23, 92), (25, 0), (32, 4)] {
            let mut corrupt = bytes.clone();
            corrupt[index..index + 2].copy_from_slice(&value.to_le_bytes());
            assert!(Snapshot::decode(&corrupt, Some(&base)).is_err());
        }
        assert_eq!(base.bytes(), &[1; 80]);
    }

    #[test]
    fn full_fallback_size_limits_and_length_changes() {
        assert!(Snapshot::new(0, &[0; MAX_SNAPSHOT_SIZE + 1]).is_err());
        let full = Snapshot::new(1, &[0; MAX_SNAPSHOT_SIZE]).unwrap();
        assert_eq!(full.encode(None).len(), MAX_PAYLOAD_SIZE);
        let changed = Snapshot::new(2, &[9; MAX_SNAPSHOT_SIZE]).unwrap();
        assert_eq!(changed.encode(Some(&full)), changed.encode(None));
        assert_eq!(full.encode(Some(&changed)), full.encode(None));
        for length in [0, 1, 12, 19, 128, MAX_SNAPSHOT_SIZE] {
            let target = Snapshot::new(3, &vec![9; length]).unwrap();
            let packet = target.encode(Some(&changed));
            assert_eq!(
                Snapshot::decode_with(&packet, |tick| {
                    assert_eq!(tick, changed.tick());
                    Some(&changed)
                }),
                Ok(target)
            );
        }
    }
}
