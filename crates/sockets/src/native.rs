//! I/O is isolated on a worker with bounded queues. Neither the game tick
//! nor the listener waits for a client to finish the HTTP upgrade.
#![forbid(unsafe_code)]
use super::{Error, MAX_MESSAGE, QUEUE_CAPACITY, State};
use std::{
    io::{self, ErrorKind},
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread::{self, Thread},
    time::Duration,
};
use tungstenite::{
    Error as WsError, Message, WebSocket,
    client::{IntoClientRequest, client_with_config},
    handshake::server::{ErrorResponse, Request, Response},
    protocol::WebSocketConfig,
};

const TIMEOUT: Duration = Duration::from_secs(4);
type Stream = WebSocket<TcpStream>;
fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(4096)
        .write_buffer_size(0)
        .max_write_buffer_size(MAX_MESSAGE * 3)
        .max_frame_size(Some(MAX_MESSAGE))
        .max_message_size(Some(MAX_MESSAGE))
}
fn setup(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))
}

/// Nonblocking TCP listener. The default upgrade policy accepts native
/// clients without an Origin header and standalone HTML files (Origin null).
/// Bind to loopback for local play. This transport does not authenticate users.
#[derive(Debug)]
pub struct Listener {
    tcp: TcpListener,
    limit: usize,
    leases: Arc<()>,
    web_origin: Option<String>,
}
impl Listener {
    /// Listen for at most `limit` simultaneous connections, pending upgrades
    /// included. A port of zero asks the OS to choose an available port.
    pub fn bind(address: SocketAddr, limit: usize) -> io::Result<Self> {
        if !(1..=256).contains(&limit) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "connection limit must be 1..256",
            ));
        }
        let tcp = TcpListener::bind(address)?;
        tcp.set_nonblocking(true)?;
        Ok(Self {
            tcp,
            limit,
            leases: Arc::new(()),
            web_origin: None,
        })
    }
    /// Allow one additional exact browser origin, e.g. `http://localhost:8080`.
    pub fn set_web_origin(&mut self, origin: Option<String>) {
        self.web_origin = origin;
    }
    /// Actual address including an OS-assigned port.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.tcp.local_addr()
    }
    /// Poll one pending connection. The socket starts in [State::Connecting].
    /// Connections over the limit are immediately dropped.
    pub fn try_accept(&self) -> io::Result<Option<(Socket, SocketAddr)>> {
        let (stream, addr) = match self.tcp.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        };
        if Arc::strong_count(&self.leases) > self.limit {
            return Ok(None);
        }
        let origin = self.web_origin.clone();
        let lease = self.leases.clone();
        let socket = Socket::spawn(
            move || {
                stream.set_nonblocking(false).ok()?;
                setup(&stream).ok()?;
                #[allow(clippy::result_large_err)]
                let check = |request: &Request,
                             response: Response|
                 -> Result<Response, ErrorResponse> {
                    let mut headers = request.headers().get_all("origin").iter();
                    let allowed = match headers.next() {
                        None => true,
                        Some(value) => value
                            .to_str()
                            .is_ok_and(|key| key == "null" || origin.as_deref() == Some(key)),
                    };
                    if !allowed || headers.next().is_some() {
                        let mut reply = ErrorResponse::new(Some("Origin not allowed".to_owned()));
                        *reply.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                        return Err(reply);
                    }
                    Ok(response)
                };
                tungstenite::accept_hdr_with_config(stream, check, Some(config())).ok()
            },
            Some(lease),
        )?;
        Ok(Some((socket, addr)))
    }
}

/// A bounded binary connection. Dropping a socket shuts down its worker.
#[derive(Debug)]
pub struct Socket {
    state: Arc<AtomicU8>,
    incoming: Receiver<Vec<u8>>,
    outgoing: SyncSender<Vec<u8>>,
    worker: Thread,
}
impl Socket {
    /// Connect to a `ws://` URL on a worker. Poll [Socket::state] for completion.
    pub fn connect(endpoint: &str) -> Result<Self, Error> {
        super::validate(endpoint)?;
        let request = endpoint
            .into_client_request()
            .map_err(|_| Error::InvalidEndpoint)?;
        let host = request
            .uri()
            .host()
            .ok_or(Error::InvalidEndpoint)?
            .trim_matches(['[', ']'])
            .to_owned();
        let port = request.uri().port_u16().unwrap_or(80);
        Self::spawn(
            move || {
                let addrs = (host.as_str(), port).to_socket_addrs().ok()?;
                for addr in addrs.take(4) {
                    if let Ok(stream) = TcpStream::connect_timeout(&addr, TIMEOUT) {
                        setup(&stream).ok()?;
                        return client_with_config(request, stream, Some(config()))
                            .ok()
                            .map(|(s, _)| s);
                    }
                }
                None
            },
            None,
        )
        .map_err(|_| Error::Unavailable)
    }
    fn spawn(
        open: impl FnOnce() -> Option<Stream> + Send + 'static,
        lease: Option<Arc<()>>,
    ) -> io::Result<Self> {
        let state = Arc::new(AtomicU8::new(State::Connecting as u8));
        let (tx, incoming) = mpsc::sync_channel(QUEUE_CAPACITY);
        let (outgoing, rx) = mpsc::sync_channel(QUEUE_CAPACITY);
        let status = state.clone();
        let worker = thread::Builder::new()
            .name("kestrel-ws".into())
            .spawn(move || {
                let _lease = lease;
                let Some(mut stream) = open() else {
                    let _ = status.compare_exchange(
                        State::Connecting as u8,
                        State::Failed as u8,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    );
                    return;
                };
                if stream.get_mut().set_nonblocking(true).is_err() {
                    status.store(State::Failed as u8, Ordering::Release);
                    return;
                }
                if status
                    .compare_exchange(
                        State::Connecting as u8,
                        State::Open as u8,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_err()
                {
                    return;
                }
                let result = pump(&mut stream, &status, tx, rx);
                let _ = stream.close(None);
                let _ = stream.flush();
                status.store(result as u8, Ordering::Release);
            })?
            .thread()
            .clone();
        Ok(Self {
            state,
            incoming,
            outgoing,
            worker,
        })
    }
    /// Read the current lifecycle state without blocking.
    pub fn state(&self) -> State {
        match self.state.load(Ordering::Acquire) {
            0 => State::Connecting,
            1 => State::Open,
            2 => State::Closed,
            _ => State::Failed,
        }
    }
    /// Enqueue a binary frame. Does not wait for the peer.
    pub fn try_send(&self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > MAX_MESSAGE {
            return Err(Error::TooLarge);
        }
        if self.state() != State::Open {
            return Err(Error::NotOpen);
        }
        self.outgoing
            .try_send(bytes.to_vec())
            .map_err(|e| match e {
                mpsc::TrySendError::Full(_) => Error::Busy,
                mpsc::TrySendError::Disconnected(_) => Error::NotOpen,
            })?;
        self.worker.unpark();
        Ok(())
    }
    /// Take one complete inbound frame, if available.
    pub fn try_recv(&mut self) -> Option<Vec<u8>> {
        self.incoming.try_recv().ok()
    }
    /// Signal an orderly close and stop accepting outbound messages.
    pub fn close(&mut self) {
        self.state.store(State::Closed as u8, Ordering::Release);
        self.worker.unpark();
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        self.close();
    }
}

fn pending(error: &WsError) -> bool {
    matches!(error,WsError::Io(e) if e.kind()==ErrorKind::WouldBlock)
}

fn pump(
    stream: &mut Stream,
    status: &AtomicU8,
    tx: SyncSender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
) -> State {
    while status.load(Ordering::Acquire) == State::Open as u8 {
        let mut active = false;
        for _ in 0..8 {
            match stream.read() {
                Ok(Message::Binary(bytes)) => {
                    if tx.try_send(bytes.to_vec()).is_err() {
                        return State::Failed;
                    }
                    active = true;
                }
                Ok(Message::Ping(_) | Message::Pong(_)) => active = true,
                Ok(Message::Close(_)) | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                    return State::Closed;
                }
                Err(e) if pending(&e) => break,
                _ => return State::Failed,
            }
        }
        match stream.flush() {
            Ok(()) => {
                for _ in 0..8 {
                    let bytes = match rx.try_recv() {
                        Ok(bytes) => bytes,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return State::Closed,
                    };
                    match stream.write(Message::Binary(bytes.into())) {
                        Ok(()) => active = true,
                        // Tungstenite retains queued frames on WouldBlock.
                        Err(e) if pending(&e) => break,
                        Err(_) => return State::Failed,
                    }
                }
            }
            Err(e) if pending(&e) => {}
            Err(_) => return State::Failed,
        }
        if !active {
            thread::park_timeout(Duration::from_millis(2));
        }
    }
    State::Closed
}
