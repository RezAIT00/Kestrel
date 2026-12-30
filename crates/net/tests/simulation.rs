//! Exercise the public API with a synthetic clock and two lossy directions.
use std::{collections::BTreeMap, time::Duration};

use kestrel_net::{
    Channel::{ReliableOrdered, Unreliable},
    Decoder, Encoder, InterpolationBuffer, Peer, Rollback, Snapshot, Tick, WINDOW_SIZE,
};

/// A deterministic one-way link. Vary delays, lose one packet in five and
/// occasionally inject a second copy. The reverse link also drops ACKs.
#[derive(Default)]
struct Link {
    scheduled: BTreeMap<u32, Vec<Vec<u8>>>,
    sent: u32,
    lost: u32,
}

impl Link {
    fn transmit(&mut self, frame: u32, peer: &mut Peer) {
        let now = Duration::from_millis(10 * u64::from(frame));
        while let Some(bytes) = peer.poll_transmit(now) {
            let index = self.sent;
            self.sent += 1;
            if index.is_multiple_of(5) {
                self.lost += 1;
                continue;
            }
            let due = frame + 1 + (index * 7) % 11;
            if index.is_multiple_of(7) {
                self.scheduled
                    .entry(due + 3)
                    .or_default()
                    .push(bytes.clone());
            }
            self.scheduled.entry(due).or_default().push(bytes);
        }
    }

    fn receive(&mut self, frame: u32) -> Vec<Vec<u8>> {
        self.scheduled.remove(&frame).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct State {
    position: i32,
    velocity: i32,
}

fn simulate(state: &mut State, _: Tick, local: &i32, remote: &i32) {
    state.velocity += local - remote;
    state.position += state.velocity;
}

fn remote_input(tick: Tick) -> i32 {
    (tick % 9) as i32 - 4
}

#[test]
fn lossy_delayed_inputs_converge_to_same_state_as_authority_at_every_tick() {
    const TICKS: usize = WINDOW_SIZE * 4;
    let mut authority = Peer::new(77);
    let mut client = Peer::new(77);
    let mut forward = Link::default();
    let mut reverse = Link::default();
    let mut predicted = Rollback::new(0, State::default(), 0, TICKS);
    let mut actual = State::default();
    let mut truth = vec![actual];
    let baseline = Snapshot::new(0, &[0; 64]).unwrap();
    let mut positions = InterpolationBuffer::new(16);
    let mut queued = 0;
    let mut delivered = 0;
    let mut replayed = 0;
    let mut snapshots = 0;
    for frame in 1..=4096 {
        let tick = Tick::from(frame);
        if tick <= TICKS as Tick {
            let local = (tick % 3) as i32 - 1;
            simulate(&mut actual, tick, &local, &remote_input(tick));
            truth.push(actual);
            predicted.advance(local, None, simulate).unwrap();

            // An independently decodable position update travels on the
            // unreliable channel, alongside the complete reliable input log.
            let mut bytes = [0; 64];
            bytes[..4].copy_from_slice(&actual.position.to_le_bytes());
            let snapshot = Snapshot::new(tick, &bytes).unwrap();
            authority
                .send(Unreliable, &snapshot.encode(Some(&baseline)))
                .unwrap();
        }
        while queued < predicted.tick() && authority.available(ReliableOrdered) > 0 {
            queued += 1;
            let mut input = Encoder::new(12);
            input.put_u64(queued).unwrap();
            input.put_i32(remote_input(queued)).unwrap();
            authority.send(ReliableOrdered, input.as_slice()).unwrap();
        }

        for bytes in forward.receive(frame) {
            for message in client.receive(&bytes).unwrap() {
                match message.channel {
                    ReliableOrdered => {
                        let mut input = Decoder::new(&message.payload);
                        let step = input.get_u64().unwrap();
                        let remote = input.get_i32().unwrap();
                        input.finish().unwrap();
                        delivered += 1;
                        assert_eq!(step, delivered);
                        replayed += predicted.confirm_remote(step, remote, simulate).unwrap();
                    }
                    Unreliable => {
                        let snapshot = Snapshot::decode(&message.payload, Some(&baseline)).unwrap();
                        let position = Decoder::new(snapshot.bytes()).get_i32().unwrap();
                        assert_eq!(position, truth[snapshot.tick() as usize].position);
                        positions.insert(snapshot.tick(), position);
                        snapshots += 1;
                    }
                }
            }
        }
        for bytes in reverse.receive(frame) {
            assert!(authority.receive(&bytes).unwrap().is_empty());
        }
        forward.transmit(frame, &mut authority);
        reverse.transmit(frame, &mut client);
        if delivered == TICKS as Tick
            && authority.pending_reliable() == 0
            && forward.scheduled.is_empty()
            && reverse.scheduled.is_empty()
        {
            break;
        }
    }
    assert_eq!(delivered, TICKS as Tick);
    assert_eq!(authority.available(ReliableOrdered), WINDOW_SIZE);
    assert!(forward.lost > 0 && reverse.lost > 0);
    assert!(authority.stats().retransmissions > 0);
    assert!(client.stats().discarded > 0);
    assert!(replayed > TICKS);
    assert!((16..TICKS).contains(&snapshots));
    assert_eq!(positions.len(), 16);
    for (tick, expected) in truth.iter().enumerate() {
        assert_eq!(predicted.state_at(tick as Tick), Some(expected));
    }
}
