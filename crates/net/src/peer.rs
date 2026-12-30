use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    time::Duration,
};

use crate::{Channel, CodecError, Datagram, Frame, MAX_PAYLOAD_SIZE, WINDOW_SIZE};

/// A delivered application message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Delivery policy used by the sender.
    pub channel: Channel,
    /// Channel-local sequence number, wrapping at u32::MAX.
    pub sequence: u32,
    /// User bytes, excluding protocol headers.
    pub payload: Vec<u8>,
}

/// A failed enqueue never consumes a sequence number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError {
    /// The payload would exceed the datagram size limit.
    TooLarge,
    /// The selected channel is full. Wait for acknowledgements or drain sends.
    Full,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "payload exceeds {MAX_PAYLOAD_SIZE} bytes"),
            Self::Full => f.write_str("channel send window full"),
        }
    }
}

impl std::error::Error for SendError {}

/// A rejected datagram never mutates peer state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiveError {
    /// Packet failed wire validation.
    Malformed(CodecError),
    /// Packet belongs to another session.
    WrongSession,
}

impl fmt::Display for ReceiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(error) => write!(f, "malformed packet ({error})"),
            Self::WrongSession => f.write_str("mismatched network session"),
        }
    }
}

impl std::error::Error for ReceiveError {}

/// Lifetime counters, counting each packet including ACKs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// Datagrams handed off to the transport.
    pub sent: u64,
    /// Valid datagrams received for this session.
    pub received: u64,
    /// Reliable retransmissions included in `sent`.
    pub retransmissions: u64,
    /// Duplicate or out-of-window data frames discarded.
    pub discarded: u64,
}

#[derive(Debug)]
struct Pending {
    bytes: Vec<u8>,
    sent_at: Option<Duration>,
}

#[derive(Debug, Default)]
struct Recent {
    latest: Option<u32>,
    seen: u64,
}

impl Recent {
    fn accept(&mut self, sequence: u32) -> bool {
        if let Some(latest) = self.latest {
            let ahead = sequence.wrapping_sub(latest);
            if ahead == 0 || ahead >= 1 << 31 {
                let age = latest.wrapping_sub(sequence);
                if age >= u64::BITS || self.seen & (1 << age) != 0 {
                    return false;
                }
                self.seen |= 1 << age;
                return true;
            }
            self.seen = self.seen.checked_shl(ahead).unwrap_or(0);
        }
        self.latest = Some(sequence);
        self.seen |= 1;
        true
    }
}

#[derive(Debug, Clone, Copy)]
enum SendKind {
    Ack,
    Reliable(usize),
    Unreliable,
}

/// A bounded, bidirectional message stream for one remote endpoint.
///
/// Feed in complete datagrams via [`Peer::receive`]. Drain
/// [`Peer::poll_transmit`] every update, even when the application has no
/// messages to send. Use a monotonic elapsed time and keep it fixed for the
/// duration of a drain. Use [`Peer::try_transmit`] for fallible transports.
#[derive(Debug)]
pub struct Peer {
    session: u64,
    resend_interval: Duration,
    // Selectively acknowledged slots stay empty until the cumulative ACK
    // advances. This pins the sender to the receiver's reorder window.
    send_base: u32,
    reliable: VecDeque<Option<Pending>>,
    unreliable_next: u32,
    unreliable: VecDeque<Vec<u8>>,
    receive_next: u32,
    buffered: BTreeMap<u32, Vec<u8>>,
    recent: Recent,
    ack_pending: bool,
    next_lane: u8,
    stats: Stats,
}

impl Peer {
    /// Start both channels at sequence zero, with a 100 ms retry interval.
    /// Choose a fresh shared session ID on reconnect.
    pub fn new(session: u64) -> Self {
        Self {
            session,
            resend_interval: Duration::from_millis(100),
            send_base: 0,
            reliable: VecDeque::new(),
            unreliable_next: 0,
            unreliable: VecDeque::new(),
            receive_next: 0,
            buffered: BTreeMap::new(),
            recent: Recent::default(),
            ack_pending: false,
            next_lane: 0,
            stats: Stats::default(),
        }
    }

    /// Set the reliable retry delay. The minimum is 1 ms, so a drain at
    /// constant time always terminates.
    pub fn set_resend_interval(&mut self, interval: Duration) {
        self.resend_interval = interval.max(Duration::from_millis(1));
    }

    /// Return cumulative transport counters.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Count reliable messages still awaiting acknowledgement, including unsent ones.
    pub fn pending_reliable(&self) -> usize {
        self.reliable.iter().flatten().count()
    }

    /// Number of messages that can currently be enqueued on this channel.
    pub fn available(&self, channel: Channel) -> usize {
        WINDOW_SIZE
            - match channel {
                Channel::ReliableOrdered => self.reliable.len(),
                Channel::Unreliable => self.unreliable.len(),
            }
    }

    /// Queue one message and return its sequence number. Each channel holds
    /// up to [`WINDOW_SIZE`] messages. Apply backpressure on [`SendError::Full`].
    pub fn send(&mut self, channel: Channel, payload: &[u8]) -> Result<u32, SendError> {
        if payload.len() > MAX_PAYLOAD_SIZE {
            return Err(SendError::TooLarge);
        }
        if self.available(channel) == 0 {
            return Err(SendError::Full);
        }
        let sequence = match channel {
            Channel::ReliableOrdered => self.send_base.wrapping_add(self.reliable.len() as u32),
            Channel::Unreliable => self.unreliable_next,
        };
        let bytes = Datagram {
            session: self.session,
            frame: Frame::Data {
                channel,
                sequence,
                payload,
            },
        }
        .encode()
        .map_err(|_| SendError::TooLarge)?;
        match channel {
            Channel::ReliableOrdered => {
                self.reliable.push_back(Some(Pending {
                    bytes,
                    sent_at: None,
                }));
            }
            Channel::Unreliable => {
                self.unreliable.push_back(bytes);
                self.unreliable_next = sequence.wrapping_add(1);
            }
        }
        Ok(sequence)
    }

    /// Take the next due datagram. This immediately counts as a transmission.
    pub fn poll_transmit(&mut self, now: Duration) -> Option<Vec<u8>> {
        let kind = self.next_send(now)?;
        let packet = self.packet(kind).into_owned();
        self.commit(kind, now);
        Some(packet)
    }

    /// Offer one due datagram to a transport. Returns `Ok(false)` if idle
    /// or blocked. A callback returning `Ok(false)` or an error leaves queues,
    /// timers and counters unchanged.
    pub fn try_transmit<E>(
        &mut self,
        now: Duration,
        send: impl FnOnce(&[u8]) -> Result<bool, E>,
    ) -> Result<bool, E> {
        let Some(kind) = self.next_send(now) else {
            return Ok(false);
        };
        if !send(&self.packet(kind))? {
            return Ok(false);
        }
        self.commit(kind, now);
        Ok(true)
    }

    fn next_send(&self, now: Duration) -> Option<SendKind> {
        // Round-robin between ACKs, reliable retries/new sends and unreliable
        // data even if the host only allows one datagram per update.
        for offset in 0..3 {
            match (self.next_lane + offset) % 3 {
                0 if self.ack_pending => return Some(SendKind::Ack),
                1 => {
                    let due = self
                        .reliable
                        .iter()
                        .enumerate()
                        .filter_map(|(index, slot)| Some((index, slot.as_ref()?.sent_at)))
                        .filter(|(_, sent)| {
                            sent.is_none_or(|t| now.saturating_sub(t) >= self.resend_interval)
                        })
                        .min_by_key(|(_, sent)| *sent);
                    if let Some((index, _)) = due {
                        return Some(SendKind::Reliable(index));
                    }
                }
                2 if !self.unreliable.is_empty() => return Some(SendKind::Unreliable),
                _ => {}
            }
        }
        None
    }

    fn packet(&self, kind: SendKind) -> std::borrow::Cow<'_, [u8]> {
        use std::borrow::Cow;
        match kind {
            SendKind::Ack => {
                let mut mask = 0;
                for seq in self.buffered.keys() {
                    mask |= 1 << seq.wrapping_sub(self.receive_next);
                }
                let ack = Datagram {
                    session: self.session,
                    frame: Frame::Ack {
                        next: self.receive_next,
                        mask,
                    },
                };
                Cow::Owned(ack.encode().expect("buffered ACK fits one packet"))
            }
            SendKind::Reliable(index) => {
                Cow::Borrowed(&self.reliable[index].as_ref().unwrap().bytes)
            }
            SendKind::Unreliable => Cow::Borrowed(&self.unreliable[0]),
        }
    }

    fn commit(&mut self, kind: SendKind, now: Duration) {
        self.stats.sent += 1;
        self.next_lane = match kind {
            SendKind::Ack => {
                self.ack_pending = false;
                1
            }
            SendKind::Reliable(index) => {
                let pending = self.reliable[index].as_mut().unwrap();
                if pending.sent_at.replace(now).is_some() {
                    self.stats.retransmissions += 1;
                }
                2
            }
            SendKind::Unreliable => {
                self.unreliable.pop_front();
                0
            }
        };
    }

    /// Consume one packet, returning newly delivered messages. A gap closing
    /// on the reliable channel can release an entire window in one call.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ReceiveError> {
        let packet = Datagram::decode(bytes).map_err(ReceiveError::Malformed)?;
        if packet.session != self.session {
            return Err(ReceiveError::WrongSession);
        }
        self.stats.received += 1;
        let mut messages = Vec::new();
        match packet.frame {
            Frame::Ack { next, mask } => self.acknowledge(next, mask),
            Frame::Data {
                channel: channel @ Channel::Unreliable,
                sequence,
                payload,
            } => {
                if self.recent.accept(sequence) {
                    messages.push(Message {
                        channel,
                        sequence,
                        payload: payload.to_vec(),
                    });
                } else {
                    self.stats.discarded += 1;
                }
            }
            Frame::Data {
                channel: channel @ Channel::ReliableOrdered,
                sequence,
                payload,
            } => {
                // Repeat ACKs even for delivered duplicates: the first ACK
                // may have been lost.
                self.ack_pending = true;
                if sequence.wrapping_sub(self.receive_next) as usize >= WINDOW_SIZE
                    || self.buffered.contains_key(&sequence)
                {
                    self.stats.discarded += 1;
                } else {
                    self.buffered.insert(sequence, payload.to_vec());
                    while let Some(payload) = self.buffered.remove(&self.receive_next) {
                        messages.push(Message {
                            channel,
                            sequence: self.receive_next,
                            payload,
                        });
                        self.receive_next = self.receive_next.wrapping_add(1);
                    }
                }
            }
        }
        Ok(messages)
    }

    fn acknowledge(&mut self, next: u32, mask: u64) {
        let advance = next.wrapping_sub(self.send_base) as usize;
        if advance > self.reliable.len()
            || self
                .reliable
                .iter()
                .take(advance)
                .flatten()
                .any(|pending| pending.sent_at.is_none())
        {
            return; // stale, beyond our send window, or refers to unsent data
        }
        self.reliable.drain(..advance);
        self.send_base = next;
        for (index, slot) in self.reliable.iter_mut().enumerate() {
            if mask & (1 << index) != 0 && slot.as_ref().is_some_and(|p| p.sent_at.is_some()) {
                *slot = None;
            }
        }
        while self.reliable.front().is_some_and(Option::is_none) {
            self.reliable.pop_front();
            self.send_base = self.send_base.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sequence_spaces_handle_wraparound_and_reordering() {
        let mut tx = Peer::new(1);
        let mut rx = Peer::new(1);
        tx.send_base = u32::MAX;
        tx.unreliable_next = u32::MAX;
        rx.receive_next = u32::MAX;
        let time = Duration::ZERO;
        for channel in [Channel::ReliableOrdered, Channel::Unreliable] {
            assert_eq!(tx.send(channel, b"a"), Ok(u32::MAX));
            assert_eq!(tx.send(channel, b"b"), Ok(0));
            let first = tx.poll_transmit(time).unwrap();
            let second = tx.poll_transmit(time).unwrap();
            let early = rx.receive(&second).unwrap();
            if channel == Channel::ReliableOrdered {
                assert!(early.is_empty());
                tx.receive(&rx.poll_transmit(time).unwrap()).unwrap();
                assert_eq!(tx.pending_reliable(), 1);
                let ordered = rx.receive(&first).unwrap();
                assert_eq!(ordered[0].sequence, u32::MAX);
                assert_eq!(ordered[1].sequence, 0);
                tx.receive(&rx.poll_transmit(time).unwrap()).unwrap();
                assert_eq!(tx.pending_reliable(), 0);
                assert_eq!(tx.send_base, 1);
            } else {
                assert_eq!(early[0].sequence, 0);
                assert_eq!(rx.receive(&first).unwrap()[0].sequence, u32::MAX);
                assert_eq!(tx.unreliable_next, 1);
            }
            assert!(rx.receive(&first).unwrap().is_empty());
            assert!(rx.receive(&second).unwrap().is_empty());
        }
    }
}
