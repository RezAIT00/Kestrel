use std::{
    io::{self, ErrorKind},
    net::{SocketAddr, ToSocketAddrs, UdpSocket},
};

use crate::MAX_DATAGRAM_SIZE;

/// Native nonblocking UDP transport. One socket can serve multiple peers.
/// Route incoming datagrams by source address before calling [`crate::Peer::receive`].
#[derive(Debug)]
pub struct UdpTransport {
    socket: UdpSocket,
    buffer: Box<[u8]>,
}

impl UdpTransport {
    /// Bind a local address, e.g. `"127.0.0.1:0"` for an ephemeral IPv4 port.
    pub fn bind(address: impl ToSocketAddrs) -> io::Result<Self> {
        Self::from_socket(UdpSocket::bind(address)?)
    }

    /// Enable nonblocking I/O on an existing socket.
    pub fn from_socket(socket: UdpSocket) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            // Read a full UDP datagram even on platforms that would otherwise
            // silently truncate an oversized packet into a valid prefix.
            buffer: vec![0; u16::MAX as usize].into_boxed_slice(),
        })
    }

    /// Local bound address, including the assigned port.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Hand off one datagram. Returns false on WouldBlock.
    pub fn try_send_to(&self, bytes: &[u8], destination: SocketAddr) -> io::Result<bool> {
        if bytes.len() > MAX_DATAGRAM_SIZE {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "oversized datagram",
            ));
        }
        match self.socket.send_to(bytes, destination) {
            Ok(count) if count == bytes.len() => Ok(true),
            Ok(_) => Err(io::Error::new(ErrorKind::WriteZero, "partial UDP send")),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Borrow the next datagram until the next read. Returns None on
    /// WouldBlock. An oversized datagram is consumed and yields InvalidData.
    pub fn try_recv_from(&mut self) -> io::Result<Option<(SocketAddr, &[u8])>> {
        match self.socket.recv_from(&mut self.buffer) {
            Ok((count, source)) if count <= MAX_DATAGRAM_SIZE => {
                Ok(Some((source, &self.buffer[..count])))
            }
            Ok(_) => Err(io::Error::new(ErrorKind::InvalidData, "oversized datagram")),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }
}
