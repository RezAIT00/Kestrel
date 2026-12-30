use std::time::Duration;

use kestrel_net::{
    Channel::{ReliableOrdered, Unreliable},
    Datagram, Frame, MAX_PAYLOAD_SIZE, Peer, ReceiveError, SendError, WINDOW_SIZE,
};

const NOW: Duration = Duration::ZERO;

fn packet(frame: Frame<'_>) -> Vec<u8> {
    Datagram { session: 1, frame }.encode().unwrap()
}

#[test]
fn selective_ack_retries_only_the_gap_and_recovers_a_lost_ack() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(1));
    for i in 0..WINDOW_SIZE {
        assert_eq!(a.send(ReliableOrdered, &[i as u8]), Ok(i as u32));
    }
    let first = a.poll_transmit(NOW).unwrap();
    while let Some(wire) = a.poll_transmit(NOW) {
        assert!(b.receive(&wire).unwrap().is_empty());
    }
    let selective = b.poll_transmit(NOW).unwrap();
    assert_eq!(
        Datagram::decode(&selective).unwrap().frame,
        Frame::Ack { next: 0, mask: !1 }
    );
    a.receive(&selective).unwrap();
    assert_eq!(a.pending_reliable(), 1);
    assert_eq!(a.send(ReliableOrdered, b"blocked"), Err(SendError::Full));
    assert!(a.poll_transmit(Duration::from_millis(99)).is_none());
    let retry_time = Duration::from_millis(100);
    let retry = a.poll_transmit(retry_time).unwrap();
    assert_eq!(retry, first);
    assert!(a.poll_transmit(retry_time).is_none());
    let messages = b.receive(&retry).unwrap();
    assert_eq!(messages.len(), WINDOW_SIZE);
    for (i, msg) in messages.iter().enumerate() {
        assert_eq!(msg.sequence, i as u32);
        assert_eq!(msg.payload, [i as u8]);
    }
    let lost = b.poll_transmit(retry_time).unwrap();
    let duplicate = a.poll_transmit(retry_time * 2).unwrap();
    assert!(b.receive(&duplicate).unwrap().is_empty());
    let repeated = b.poll_transmit(retry_time * 2).unwrap();
    assert_eq!(repeated, lost);
    a.receive(&repeated).unwrap();
    a.receive(&selective).unwrap(); // stale ACK
    assert_eq!(a.pending_reliable(), 0);
    assert_eq!(a.available(ReliableOrdered), WINDOW_SIZE);
    assert_eq!(a.stats().retransmissions, 2);
    assert_eq!(b.stats().discarded, 1);
    assert!(a.poll_transmit(Duration::MAX).is_none());
    assert!(b.poll_transmit(Duration::MAX).is_none());
}

#[test]
fn invalid_wrong_session_and_unsent_acks_cannot_advance_queues() {
    let mut peer = Peer::new(1);
    peer.send(ReliableOrdered, b"one").unwrap();
    peer.send(ReliableOrdered, b"two").unwrap();
    let before = peer.stats();
    assert!(matches!(
        peer.receive(b"bad"),
        Err(ReceiveError::Malformed(_))
    ));
    let wrong = Datagram {
        session: 2,
        frame: Frame::Ack { next: 2, mask: 0 },
    }
    .encode()
    .unwrap();
    assert_eq!(peer.receive(&wrong), Err(ReceiveError::WrongSession));
    assert_eq!(peer.stats(), before);
    for (next, mask) in [(0, 2), (2, 0), (900, 0)] {
        peer.receive(&packet(Frame::Ack { next, mask })).unwrap();
    }
    assert_eq!(peer.pending_reliable(), 2);
    let first = peer.poll_transmit(NOW).unwrap();
    assert_eq!(
        Datagram::decode(&first).unwrap().frame,
        Frame::Data {
            channel: ReliableOrdered,
            sequence: 0,
            payload: b"one"
        }
    );
    let too_far = packet(Frame::Data {
        channel: ReliableOrdered,
        sequence: WINDOW_SIZE as u32,
        payload: b"invalid",
    });
    assert!(peer.receive(&too_far).unwrap().is_empty());
    assert_eq!(peer.stats().discarded, 1);
}

#[test]
fn send_limits_and_transport_backpressure_preserve_payloads() {
    let mut peer = Peer::new(1);
    for channel in [Unreliable, ReliableOrdered] {
        assert_eq!(
            peer.send(channel, &[0; MAX_PAYLOAD_SIZE + 1]),
            Err(SendError::TooLarge)
        );
        for i in 0..WINDOW_SIZE {
            assert_eq!(peer.send(channel, &[]), Ok(i as u32));
        }
        assert_eq!(peer.send(channel, &[]), Err(SendError::Full));
    }
    let mut blocked = Vec::new();
    assert_eq!(
        peer.try_transmit(NOW, |bytes| {
            blocked = bytes.to_vec();
            Ok::<_, ()>(false)
        }),
        Ok(false)
    );
    assert_eq!(peer.try_transmit(NOW, |_| Err("offline")), Err("offline"));
    assert_eq!(peer.stats().sent, 0);
    assert_eq!(peer.poll_transmit(NOW), Some(blocked));
    let mut sent = 1;
    while peer.try_transmit(NOW, |_| Ok::<_, ()>(true)).unwrap() {
        sent += 1;
    }
    assert_eq!(sent, 2 * WINDOW_SIZE);
    assert_eq!(peer.available(Unreliable), WINDOW_SIZE);
    assert_eq!(peer.available(ReliableOrdered), 0);
    assert_eq!(peer.stats().retransmissions, 0);
}

#[test]
fn unreliable_delivers_late_packets_once_and_never_retries() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(1));
    let mut wire = Vec::new();
    for i in 0..=64 {
        a.send(Unreliable, &[i]).unwrap();
        wire.push(a.poll_transmit(NOW).unwrap());
    }
    for i in [64, 2, 1] {
        let delivered = b.receive(&wire[i]).unwrap();
        assert_eq!(delivered[0].payload, [i as u8]);
        assert!(b.receive(&wire[i]).unwrap().is_empty());
    }
    assert!(b.receive(&wire[0]).unwrap().is_empty());
    assert!(a.poll_transmit(Duration::MAX).is_none());
    assert!(b.poll_transmit(Duration::MAX).is_none());
}
