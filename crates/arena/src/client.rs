//! Continuously reconcile the local skater against the server's last input
//! acknowledgement. The remote skater and puck use a short interpolation delay.
use crate::{
    protocol::{Frame, Input},
    sim::{Arena, Drive, Motion, Phase},
};
use kestrel::{
    net::InterpolationBuffer,
    sockets::{Error, Socket, State},
};
use std::collections::VecDeque;

pub struct Client {
    socket: Socket,
    joined: bool,
    last: Option<Frame>,
    buffer: InterpolationBuffer<Arena>,
    pending: VecDeque<(u64, Drive)>,
    serial: u64,
    age: u16,
    dash: bool,
    snapshots: u64,
}

impl Client {
    pub fn connect(endpoint: &str) -> Result<Self, Error> {
        Ok(Self {
            socket: Socket::connect(endpoint)?,
            joined: false,
            last: None,
            buffer: InterpolationBuffer::new(16),
            pending: VecDeque::with_capacity(32),
            serial: 0,
            age: 0,
            dash: false,
            snapshots: 0,
        })
    }
    pub fn seat(&self) -> Option<usize> {
        self.last.map(|f| f.seat)
    }
    pub fn humans(&self) -> u8 {
        self.last.map_or(0, |f| f.connected)
    }
    pub fn snapshots(&self) -> u64 {
        self.snapshots
    }
    pub fn ack(&self) -> u64 {
        self.last.map_or(0, |f| f.ack)
    }
    pub fn authority(&self) -> Option<Arena> {
        self.last.map(|f| f.arena)
    }
    /// One local 60 Hz tick. The controller never sends pose, score or time.
    pub fn step(&mut self, drive: Drive) -> Result<(), &'static str> {
        self.age = self.age.saturating_add(1);
        if self.age > 360 {
            return Err("Host timed out");
        }
        if !self.joined && self.socket.state() == State::Open {
            let hello = Input::Join.encode().map_err(|_| "Bad protocol")?;
            self.socket.try_send(&hello).map_err(|_| "Join failed")?;
            self.joined = true;
        }
        while let Some(bytes) = self.socket.try_recv() {
            let next = Frame::decode(&bytes)
                .map_err(|_| "Incompatible host")?
                .ok_or("Room full")?;
            if next.ack > self.serial
                || self.last.is_some_and(|old| {
                    next.seat != old.seat || next.ack < old.ack || next.arena.tick <= old.arena.tick
                })
            {
                return Err("Invalid host update");
            }
            if self.last.is_some_and(|old| {
                old.arena.phase != next.arena.phase || old.arena.round != next.arena.round
            }) {
                self.buffer.clear();
            }
            self.buffer.insert(next.arena.tick, next.arena);
            self.last = Some(next);
            self.snapshots += 1;
            self.age = 0;
            while self.pending.front().is_some_and(|&(n, _)| n <= next.ack) {
                self.pending.pop_front();
            }
        }
        if matches!(self.socket.state(), State::Failed | State::Closed) {
            return Err("Host disconnected");
        }
        if self.last.is_some() {
            self.dash |= drive.dash;
            let drive = Drive {
                dash: self.dash,
                ..drive
            };
            let next = self.serial + 1;
            let msg = Input::Move {
                serial: next,
                drive,
            }
            .encode()
            .map_err(|_| "Invalid control")?;
            match self.socket.try_send(&msg) {
                Ok(()) => {
                    self.serial = next;
                    self.dash = false;
                    if self.pending.len() >= 32 {
                        self.pending.pop_front();
                    }
                    self.pending.push_back((next, drive));
                }
                Err(Error::Busy) => {}
                Err(_) => return Err("Host disconnected"),
            }
        }
        Ok(())
    }
    pub fn view(&self, alpha: f32) -> Option<Arena> {
        let last = self.last?;
        let cursor = last
            .arena
            .tick
            .saturating_sub(3)
            .saturating_add(self.age.min(3) as u64);
        let mut view = self
            .buffer
            .sample(cursor, alpha.clamp(0., 1.), interpolate)
            .unwrap_or(last.arena);
        if last.arena.phase == Phase::Live {
            let mut local = last.arena.players[last.seat];
            for (_, drive) in self.pending.iter().take(6) {
                local.predict(*drive);
            }
            view.players[last.seat] = local;
        }
        Some(view)
    }
}

fn interpolate(a: &Arena, b: &Arena, t: f32) -> Arena {
    let lerp = |a: Motion, b: Motion| Motion {
        pos: a.pos.lerp(b.pos, t),
        vel: a.vel.lerp(b.vel, t),
    };
    let mut frame = *b;
    frame.disc = lerp(a.disc, b.disc);
    for i in 0..2 {
        frame.players[i].motion = lerp(a.players[i].motion, b.players[i].motion);
    }
    frame
}
