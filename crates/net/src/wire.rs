use crate::{CodecError, Decoder, Encoder};

/// Datagram byte limit, including the protocol header.
pub const MAX_DATAGRAM_SIZE: usize = 1200;
/// User bytes per message, after the fixed header.
pub const MAX_PAYLOAD_SIZE: usize = MAX_DATAGRAM_SIZE - 18;
/// Reliable window and unreliable queue length in messages.
pub const WINDOW_SIZE: usize = u64::BITS as usize;

const MAGIC: &[u8] = b"KN";
const VERSION: u8 = 1;
const RELIABLE: u8 = 0;
const UNRELIABLE: u8 = 1;
const ACK: u8 = 2;

/// Independent sequence spaces. Loss on one channel never blocks the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Retry until acknowledged and deliver once in send order.
    ReliableOrdered,
    /// Send once. Receivers deliver in arrival order and discard duplicates
    /// and packets older than the most recent 64 sequence numbers.
    Unreliable,
}

/// A single borrowed message or a selective acknowledgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame<'a> {
    /// A message occupying one datagram.
    Data {
        /// Delivery policy.
        channel: Channel,
        /// Wrapping sequence number within this channel.
        sequence: u32,
        /// Application-defined bytes.
        payload: &'a [u8],
    },
    /// Reliable data before `next` is cumulatively acknowledged.
    Ack {
        /// First missing sequence number.
        next: u32,
        /// Bit i acknowledges `next + i` in the reorder buffer. Bit 0 must be clear.
        mask: u64,
    },
}

/// A versioned, length-delimited packet. Session IDs separate connections
/// sharing a transport. They provide no authentication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Datagram<'a> {
    /// Agreed by both peers for the lifetime of this session.
    pub session: u64,
    /// Packet body.
    pub frame: Frame<'a>,
}

impl<'a> Datagram<'a> {
    /// Encode one complete packet, checking payload and ACK limits.
    pub fn encode(&self) -> Result<Vec<u8>, CodecError> {
        let mut writer = Encoder::new(MAX_DATAGRAM_SIZE);
        writer.put_raw(MAGIC)?;
        writer.put_u8(VERSION)?;
        let ack_bytes;
        let (kind, sequence, body) = match self.frame {
            Frame::Data {
                channel,
                sequence,
                payload,
            } => {
                let kind = match channel {
                    Channel::ReliableOrdered => RELIABLE,
                    Channel::Unreliable => UNRELIABLE,
                };
                (kind, sequence, payload)
            }
            Frame::Ack { next, mask } => {
                check_mask(mask)?;
                ack_bytes = mask.to_le_bytes();
                (ACK, next, ack_bytes.as_slice())
            }
        };
        writer.put_u8(kind)?;
        writer.put_u64(self.session)?;
        writer.put_u32(sequence)?;
        writer.put_bytes(body)?;
        Ok(writer.finish())
    }

    /// Validate an entire packet before returning any borrowed fields.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, CodecError> {
        if bytes.len() > MAX_DATAGRAM_SIZE {
            return Err(CodecError::LimitExceeded);
        }
        let mut reader = Decoder::new(bytes);
        if reader.take(2)? != MAGIC || reader.get_u8()? != VERSION {
            return Err(CodecError::Invalid("protocol or version"));
        }
        let kind = reader.get_u8()?;
        let session = reader.get_u64()?;
        let sequence = reader.get_u32()?;
        let body = reader.get_bytes(MAX_PAYLOAD_SIZE)?;
        reader.finish()?;
        let frame = match kind {
            RELIABLE | UNRELIABLE => Frame::Data {
                channel: if kind == RELIABLE {
                    Channel::ReliableOrdered
                } else {
                    Channel::Unreliable
                },
                sequence,
                payload: body,
            },
            ACK => {
                let mut ack = Decoder::new(body);
                let mask = ack.get_u64()?;
                ack.finish()?;
                check_mask(mask)?;
                Frame::Ack {
                    next: sequence,
                    mask,
                }
            }
            _ => return Err(CodecError::Invalid("frame kind")),
        };
        Ok(Self { session, frame })
    }
}

fn check_mask(mask: u64) -> Result<(), CodecError> {
    if mask & 1 != 0 {
        return Err(CodecError::Invalid("ACK marks first missing sequence"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_format_and_truncation() {
        let data = Datagram {
            session: 3,
            frame: Frame::Data {
                channel: Channel::ReliableOrdered,
                sequence: 9,
                payload: b"ok",
            },
        };
        let mut wire = data.encode().unwrap();
        assert_eq!(wire, b"KN\x01\0\x03\0\0\0\0\0\0\0\t\0\0\0\x02\0ok");
        assert_eq!(Datagram::decode(&wire), Ok(data));
        for end in 0..wire.len() {
            assert!(Datagram::decode(&wire[..end]).is_err());
        }
        wire.push(1);
        assert_eq!(Datagram::decode(&wire), Err(CodecError::TrailingBytes));
        wire.pop();
        for index in [0, 2, 3] {
            let mut corrupt = wire.clone();
            corrupt[index] = 255;
            assert!(Datagram::decode(&corrupt).is_err());
        }
    }

    #[test]
    fn ack_and_payload_limits() {
        let mut ack = Datagram {
            session: 1,
            frame: Frame::Ack {
                next: u32::MAX,
                mask: 1 << 63,
            },
        };
        let mut bytes = ack.encode().unwrap();
        assert_eq!(Datagram::decode(&bytes), Ok(ack));
        bytes[18] = 1;
        assert!(Datagram::decode(&bytes).is_err());
        ack.frame = Frame::Ack { next: 0, mask: 1 };
        assert!(ack.encode().is_err());
        let mut data = Datagram {
            session: 0,
            frame: Frame::Data {
                channel: Channel::Unreliable,
                sequence: 0,
                payload: &[0; MAX_PAYLOAD_SIZE],
            },
        };
        let mut bytes = data.encode().unwrap();
        assert_eq!(bytes.len(), MAX_DATAGRAM_SIZE);
        assert_eq!(Datagram::decode(&bytes), Ok(data));
        bytes.push(0);
        assert_eq!(Datagram::decode(&bytes), Err(CodecError::LimitExceeded));
        data.frame = Frame::Data {
            channel: Channel::Unreliable,
            sequence: 0,
            payload: &[0; MAX_PAYLOAD_SIZE + 1],
        };
        assert_eq!(data.encode(), Err(CodecError::LimitExceeded));
    }
}
