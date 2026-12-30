//! Strict little-endian messages. Only the host can provide world state.
//! No user-provided strings or unbounded lengths travel on this protocol.
use crate::sim::*;
use kestrel::{
    net::{CodecError, Decoder, Encoder},
    prelude::{Vec2, vec2},
};

type Result<T> = std::result::Result<T, CodecError>;
const MAGIC: &[u8] = b"ARC\x01";
const HELLO: u8 = 1;
const MOVE: u8 = 2;
const STATE: u8 = 3;
const BUSY: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Join,
    Move { serial: u64, drive: Drive },
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub seat: usize,
    pub connected: u8,
    pub ack: u64,
    pub arena: Arena,
}
fn check(value: bool, why: &'static str) -> Result<()> {
    if value {
        Ok(())
    } else {
        Err(CodecError::Invalid(why))
    }
}
fn header(kind: u8) -> Result<Encoder> {
    let mut e = Encoder::new(256);
    e.put_raw(MAGIC)?;
    e.put_u8(kind)?;
    Ok(e)
}
fn open(bytes: &[u8]) -> Result<(u8, Decoder<'_>)> {
    let mut d = Decoder::new(bytes);
    check(d.take(MAGIC.len())? == MAGIC, "protocol mismatch")?;
    Ok((d.get_u8()?, d))
}
fn vector(e: &mut Encoder, v: Vec2) -> Result<()> {
    e.put_f32(v.x)?;
    e.put_f32(v.y)
}
fn read_vec(d: &mut Decoder<'_>, limit: f32) -> Result<Vec2> {
    let v = vec2(d.get_f32()?, d.get_f32()?);
    check(v.abs().max_element() <= limit, "vector out of bounds")?;
    Ok(v)
}
#[cfg(any(test, not(target_arch = "wasm32")))]
fn motion(e: &mut Encoder, m: Motion) -> Result<()> {
    vector(e, m.pos)?;
    vector(e, m.vel)
}
fn read_motion(d: &mut Decoder<'_>) -> Result<Motion> {
    Ok(Motion {
        pos: read_vec(d, 1024.)?,
        vel: read_vec(d, 2400.)?,
    })
}
impl Input {
    pub fn encode(self) -> Result<Vec<u8>> {
        let Self::Move { serial, drive } = self else {
            return Ok(header(HELLO)?.finish());
        };
        let mut e = header(MOVE)?;
        e.put_u64(serial)?;
        vector(&mut e, drive.axis.clamp_length_max(1.))?;
        e.put_u8(u8::from(drive.dash))?;
        Ok(e.finish())
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (kind, mut d) = open(bytes)?;
        let input = match kind {
            HELLO => Self::Join,
            MOVE => {
                let serial = d.get_u64()?;
                let axis = read_vec(&mut d, 1.)?;
                let dash = d.get_u8()?;
                check(dash <= 1 && axis.length_squared() <= 1.001, "invalid drive")?;
                Self::Move {
                    serial,
                    drive: Drive {
                        axis: axis.clamp_length_max(1.),
                        dash: dash == 1,
                    },
                }
            }
            _ => return Err(CodecError::Invalid("expected join or input")),
        };
        d.finish()?;
        Ok(input)
    }
}
#[cfg(any(test, not(target_arch = "wasm32")))]
pub fn full() -> Result<Vec<u8>> {
    Ok(header(BUSY)?.finish())
}
impl Frame {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn encode(self) -> Result<Vec<u8>> {
        let mut e = header(STATE)?;
        e.put_u8(self.seat as u8)?;
        e.put_u8(self.connected)?;
        e.put_u64(self.ack)?;
        let a = self.arena;
        e.put_u64(a.tick)?;
        e.put_u32(a.round)?;
        e.put_u8(a.phase as u8)?;
        e.put_u16(a.delay)?;
        e.put_u16(a.remaining)?;
        e.put_raw(&a.score)?;
        e.put_u8(a.last)?;
        e.put_u8(a.impact)?;
        for (p, touches) in a.players.into_iter().zip(a.touches) {
            motion(&mut e, p.motion)?;
            vector(&mut e, p.aim)?;
            e.put_u8(p.cooldown)?;
            e.put_u8(p.thrust)?;
            e.put_u16(touches)?;
        }
        motion(&mut e, a.disc)?;
        Ok(e.finish())
    }
    pub fn decode(bytes: &[u8]) -> Result<Option<Self>> {
        let (kind, mut d) = open(bytes)?;
        if kind == BUSY {
            d.finish()?;
            return Ok(None);
        }
        check(kind == STATE, "expected a state snapshot")?;
        let seat = usize::from(d.get_u8()?);
        let connected = d.get_u8()?;
        check(
            seat < 2 && connected <= 3 && connected & (1 << seat) != 0,
            "invalid seat",
        )?;
        let ack = d.get_u64()?;
        let tick = d.get_u64()?;
        let round = d.get_u32()?;
        let phase = match d.get_u8()? {
            0 => Phase::Ready,
            1 => Phase::Live,
            2 => Phase::Goal,
            3 => Phase::Finished,
            _ => return Err(CodecError::Invalid("invalid phase")),
        };
        let delay = d.get_u16()?;
        let remaining = d.get_u16()?;
        let score = [d.get_u8()?, d.get_u8()?];
        let last = d.get_u8()?;
        let impact = d.get_u8()?;
        let max_delay = match phase {
            Phase::Ready => READY,
            Phase::Live => 0,
            Phase::Goal => GOAL,
            Phase::Finished => FINISH,
        };
        check(
            delay <= max_delay
                && remaining <= ROUND
                && score.iter().all(|&s| s <= TARGET)
                && last < 2
                && impact <= 12,
            "invalid match state",
        )?;
        let mut players = [Pawn::default(); 2];
        let mut touches = [0; 2];
        for (p, t) in players.iter_mut().zip(&mut touches) {
            let motion = read_motion(&mut d)?;
            let aim = read_vec(&mut d, 1.001)?;
            let cooldown = d.get_u8()?;
            let thrust = d.get_u8()?;
            check(
                (aim.length_squared() - 1.).abs() <= 0.002 && cooldown <= COOLDOWN && thrust <= 9,
                "invalid pawn",
            )?;
            *p = Pawn {
                motion,
                aim,
                cooldown,
                thrust,
            };
            *t = d.get_u16()?;
        }
        let disc = read_motion(&mut d)?;
        d.finish()?;
        let arena = Arena {
            tick,
            round,
            phase,
            delay,
            remaining,
            score,
            last,
            impact,
            players,
            touches,
            disc,
        };
        Ok(Some(Self {
            seat,
            connected,
            ack,
            arena,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_are_small_strict_and_roundtrip_at_all_match_phases() {
        let mut a = Arena::default();
        for i in 0..7000 {
            let f = Frame {
                arena: a,
                ack: i,
                connected: 3,
                seat: (i % 2) as usize,
            };
            let mut bytes = f.encode().unwrap();
            assert!(bytes.len() <= 128);
            assert_eq!(Frame::decode(&bytes).unwrap(), Some(f));
            if i == 0 {
                for j in 0..bytes.len() {
                    assert!(Frame::decode(&bytes[..j]).is_err());
                }
                bytes.push(0);
                assert!(Frame::decode(&bytes).is_err());
                bytes.pop();
                bytes[6] = 0;
                assert!(Frame::decode(&bytes).is_err());
            }
            a.step([a.bot(0), a.bot(1)]);
        }
        assert_eq!(Frame::decode(&full().unwrap()).unwrap(), None);
    }
    #[test]
    fn clients_cannot_inject_state_or_invalid_controls() {
        let drive = Drive {
            axis: Vec2::X,
            dash: true,
        };
        let m = Input::Move { drive, serial: 7 };
        let mut bytes = m.encode().unwrap();
        assert_eq!(Input::decode(&bytes).unwrap(), m);
        bytes[13..17].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Input::decode(&bytes).is_err());
        bytes[13..17].copy_from_slice(&2f32.to_le_bytes());
        assert!(Input::decode(&bytes).is_err());
        assert!(Input::decode(&full().unwrap()).is_err());
        assert!(Frame::decode(&Input::Join.encode().unwrap()).is_err());
    }
}
