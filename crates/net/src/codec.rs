use std::fmt;

/// Errors from bounded little-endian codecs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    /// A length exceeds a configured or wire format limit.
    LimitExceeded,
    /// A declared field runs beyond the end of the input.
    Truncated,
    /// Bytes remain after the last expected field.
    TrailingBytes,
    /// An invalid field value or unsupported format.
    Invalid(&'static str),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LimitExceeded => f.write_str("codec size limit exceeded"),
            Self::Truncated => f.write_str("truncated input"),
            Self::TrailingBytes => f.write_str("unexpected trailing bytes"),
            Self::Invalid(why) => write!(f, "invalid data ({why})"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Writes little-endian fields to a bounded byte vector. Failed writes leave
/// all prior contents unchanged. The limit does not reserve memory up front.
#[derive(Debug)]
pub struct Encoder {
    buffer: Vec<u8>,
    limit: usize,
}

impl Encoder {
    /// Set the maximum number of encoded bytes, including length prefixes.
    pub fn new(limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            limit,
        }
    }

    /// Inspect bytes written so far.
    pub fn as_slice(&self) -> &[u8] {
        &self.buffer
    }

    /// Take ownership of the encoded bytes.
    pub fn finish(self) -> Vec<u8> {
        self.buffer
    }

    fn ensure(&self, count: usize) -> Result<(), CodecError> {
        if count > self.limit - self.buffer.len() {
            return Err(CodecError::LimitExceeded);
        }
        Ok(())
    }

    /// Append bytes verbatim, with no length prefix.
    pub fn put_raw(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.ensure(bytes.len())?;
        self.buffer.extend_from_slice(bytes);
        Ok(())
    }

    /// Write an unsigned byte.
    pub fn put_u8(&mut self, value: u8) -> Result<(), CodecError> {
        self.put_raw(&[value])
    }

    /// Write an unsigned 16-bit integer.
    pub fn put_u16(&mut self, value: u16) -> Result<(), CodecError> {
        self.put_raw(&value.to_le_bytes())
    }

    /// Write an unsigned 32-bit integer.
    pub fn put_u32(&mut self, value: u32) -> Result<(), CodecError> {
        self.put_raw(&value.to_le_bytes())
    }

    /// Write an unsigned 64-bit integer.
    pub fn put_u64(&mut self, value: u64) -> Result<(), CodecError> {
        self.put_raw(&value.to_le_bytes())
    }

    /// Write a signed 32-bit integer.
    pub fn put_i32(&mut self, value: i32) -> Result<(), CodecError> {
        self.put_raw(&value.to_le_bytes())
    }

    /// Write a finite single-precision number.
    pub fn put_f32(&mut self, value: f32) -> Result<(), CodecError> {
        if !value.is_finite() {
            return Err(CodecError::Invalid("non-finite float"));
        }
        self.put_u32(value.to_bits())
    }

    /// Write a u16 byte count followed by the bytes.
    pub fn put_bytes(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        let len = u16::try_from(bytes.len()).map_err(|_| CodecError::LimitExceeded)?;
        self.ensure(bytes.len() + 2)?;
        self.put_u16(len)?;
        self.put_raw(bytes)
    }

    /// Write UTF-8 with a u16 byte count.
    pub fn put_str(&mut self, value: &str) -> Result<(), CodecError> {
        self.put_bytes(value.as_bytes())
    }
}

/// Allocation-free little-endian reader over an input slice. Discard the
/// reader on the first error. [`Decoder::finish`] verifies exact consumption.
#[derive(Clone, Copy, Debug)]
pub struct Decoder<'a> {
    rest: &'a [u8],
}

impl<'a> Decoder<'a> {
    /// Borrow a complete encoded message.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    /// Count bytes still available.
    pub fn remaining(&self) -> usize {
        self.rest.len()
    }

    /// Reject any unread suffix.
    pub fn finish(self) -> Result<(), CodecError> {
        if !self.rest.is_empty() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(())
    }

    /// Borrow exactly `len` bytes.
    pub fn take(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
        let (field, rest) = self
            .rest
            .split_at_checked(len)
            .ok_or(CodecError::Truncated)?;
        self.rest = rest;
        Ok(field)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], CodecError> {
        let (field, rest) = self
            .rest
            .split_first_chunk::<N>()
            .ok_or(CodecError::Truncated)?;
        self.rest = rest;
        Ok(*field)
    }

    /// Read an unsigned byte.
    pub fn get_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.array::<1>()?[0])
    }

    /// Read an unsigned 16-bit integer.
    pub fn get_u16(&mut self) -> Result<u16, CodecError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    /// Read an unsigned 32-bit integer.
    pub fn get_u32(&mut self) -> Result<u32, CodecError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// Read an unsigned 64-bit integer.
    pub fn get_u64(&mut self) -> Result<u64, CodecError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// Read a signed 32-bit integer.
    pub fn get_i32(&mut self) -> Result<i32, CodecError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    /// Read a finite single-precision number.
    pub fn get_f32(&mut self) -> Result<f32, CodecError> {
        let value = f32::from_bits(self.get_u32()?);
        if !value.is_finite() {
            return Err(CodecError::Invalid("non-finite float"));
        }
        Ok(value)
    }

    /// Borrow a u16-prefixed field limited to `max_len` bytes.
    pub fn get_bytes(&mut self, max_len: usize) -> Result<&'a [u8], CodecError> {
        let len = usize::from(self.get_u16()?);
        if len > max_len {
            return Err(CodecError::LimitExceeded);
        }
        self.take(len)
    }

    /// Read a u16-prefixed UTF-8 string limited in bytes.
    pub fn get_str(&mut self, max_len: usize) -> Result<&'a str, CodecError> {
        std::str::from_utf8(self.get_bytes(max_len)?).map_err(|_| CodecError::Invalid("UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_and_bounds() {
        let mut out = Encoder::new(22);
        out.put_u16(0x0102).unwrap();
        out.put_u64(u64::MAX).unwrap();
        out.put_i32(-4).unwrap();
        out.put_f32(0.125).unwrap();
        assert_eq!(out.put_bytes(b"abc"), Err(CodecError::LimitExceeded));
        out.put_str("é").unwrap();
        assert_eq!(&out.as_slice()[..2], &[2, 1]);
        assert_eq!(out.put_u8(0), Err(CodecError::LimitExceeded));
        let mut reader = Decoder::new(out.as_slice());
        assert_eq!(reader.get_u16(), Ok(0x0102));
        assert_eq!(reader.get_u64(), Ok(u64::MAX));
        assert_eq!(reader.get_i32(), Ok(-4));
        assert_eq!(reader.get_f32(), Ok(0.125));
        assert_eq!(reader.finish(), Err(CodecError::TrailingBytes));
        assert_eq!(reader.get_str(2), Ok("é"));
        reader.finish().unwrap();
    }

    #[test]
    fn malformed_fields() {
        let mut out = Encoder::new(usize::MAX);
        assert!(out.put_f32(f32::NAN).is_err());
        assert!(out.put_bytes(&vec![0; 65536]).is_err());
        assert!(out.as_slice().is_empty());
        assert!(
            Decoder::new(&f32::INFINITY.to_le_bytes())
                .get_f32()
                .is_err()
        );
        assert!(Decoder::new(&[1, 0, 255]).get_str(1).is_err());
        assert_eq!(
            Decoder::new(&[2, 0, 1]).get_bytes(2),
            Err(CodecError::Truncated)
        );
        assert_eq!(
            Decoder::new(&[2, 0, 1]).get_bytes(1),
            Err(CodecError::LimitExceeded)
        );
        assert_eq!(
            Decoder::new(&[]).take(usize::MAX),
            Err(CodecError::Truncated)
        );
    }
}
