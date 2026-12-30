//! Real-time authoritative room. Transport endpoints are untrusted. A player
//! only controls their own seat and the host advances all game clocks.
use crate::{
    protocol::{self, Frame, Input},
    sim::{Arena, Drive},
};
use kestrel::sockets::{Error, Listener, Socket, State};
use std::{io, net::SocketAddr};

struct Session {
    socket: Socket,
    seat: Option<usize>,
    idle: u16,
    ack: u64,
    drive: Drive,
    rejected: bool,
}
pub struct Host {
    listener: Listener,
    sessions: Vec<Session>,
    pub arena: Arena,
    pub joins: u64,
    pub commands: u64,
    pub peak_players: u8,
}

impl Host {
    pub fn bind(addr: SocketAddr) -> io::Result<Self> {
        let listener = Listener::bind(addr, 8)?;
        Ok(Self {
            listener,
            sessions: Vec::with_capacity(8),
            arena: Arena::default(),
            joins: 0,
            commands: 0,
            peak_players: 0,
        })
    }
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
    pub fn humans(&self) -> u8 {
        self.sessions
            .iter()
            .filter_map(|s| s.seat)
            .fold(0, |mask, i| mask | (1 << i))
    }

    /// Poll, accept up to four new peers, consume bounded input, advance
    /// one tick, and broadcast every second tick. Never wait on the network.
    pub fn step(&mut self) -> io::Result<()> {
        for _ in 0..4 {
            let Some((socket, _)) = self.listener.try_accept()? else {
                break;
            };
            self.sessions.push(Session {
                socket,
                seat: None,
                idle: 0,
                ack: 0,
                drive: Drive::default(),
                rejected: false,
            });
        }
        let mut used = self.humans();
        self.sessions.retain_mut(|s| {
            s.idle = s.idle.saturating_add(1);
            if matches!(s.socket.state(), State::Failed | State::Closed) || s.idle > 300 {
                return false;
            }
            if s.rejected {
                return s.idle < 30;
            }
            s.drive.dash = false;
            while let Some(bytes) = s.socket.try_recv() {
                s.idle = 0;
                match Input::decode(&bytes) {
                    Ok(Input::Join) if s.seat.is_none() => {
                        let Some(i) = (0..2).find(|i| used & (1 << i) == 0) else {
                            s.rejected = true;
                            return protocol::full().is_ok_and(|b| s.socket.try_send(&b).is_ok());
                        };
                        s.seat = Some(i);
                        used |= 1 << i;
                        self.joins += 1;
                    }
                    Ok(Input::Move { serial, drive })
                        if s.seat.is_some() && s.ack.checked_add(1) == Some(serial) =>
                    {
                        s.drive.axis = drive.axis;
                        s.drive.dash |= drive.dash;
                        s.ack = serial;
                        self.commands += 1;
                    }
                    _ => return false,
                }
            }
            if s.idle > 15 {
                s.drive = Drive::default();
            }
            true
        });
        let connected = self.humans();
        self.peak_players = self.peak_players.max(connected.count_ones() as u8);
        let mut controls = [self.arena.bot(0), self.arena.bot(1)];
        for s in &self.sessions {
            if let Some(i) = s.seat {
                controls[i] = s.drive;
            }
        }
        // Freeze a vacant room at the opening face-off. A bot immediately
        // takes over for an individual who disconnects during a match.
        if connected == 0 {
            self.arena = Arena::default();
            return Ok(());
        }
        self.arena.step(controls);
        if self.arena.tick.is_multiple_of(2) {
            self.sessions.retain(|s| {
                let Some(seat) = s.seat else {
                    return true;
                };
                let frame = Frame {
                    seat,
                    connected,
                    ack: s.ack,
                    arena: self.arena,
                };
                let Ok(bytes) = frame.encode() else {
                    return false;
                };
                matches!(s.socket.try_send(&bytes), Ok(()) | Err(Error::Busy))
            });
        }
        Ok(())
    }
}
