#![cfg(not(target_arch = "wasm32"))]
use kestrel::prelude::Vec2;
use kestrel_arena::{client::Client, host::Host, sim::Drive};
use std::{
    thread,
    time::{Duration, Instant},
};

fn spin(mut work: impl FnMut() -> bool) {
    let start = Instant::now();
    loop {
        if work() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "timed out");
        thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn two_authoritative_clients_acknowledge_move_and_hand_off_a_seat() {
    let mut host = Host::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let url = format!("ws://{}/play", host.local_addr().unwrap());
    let mut left = Client::connect(&url).unwrap();
    spin(|| {
        host.step().unwrap();
        left.step(Drive::default()).unwrap();
        left.seat() == Some(0)
    });
    let mut right = Client::connect(&url).unwrap();
    let movement = Drive {
        axis: Vec2::Y,
        dash: false,
    };
    spin(|| {
        host.step().unwrap();
        left.step(movement).unwrap();
        right
            .step(Drive {
                axis: -Vec2::Y,
                dash: false,
            })
            .unwrap();
        left.ack() > 110 && right.ack() > 100
    });
    assert_eq!(host.humans(), 3);
    assert_eq!(left.humans(), 3);
    assert_eq!(right.humans(), 3);
    assert_eq!(right.seat(), Some(1));
    for state in [
        host.arena,
        left.authority().unwrap(),
        right.authority().unwrap(),
        left.view(0.5).unwrap(),
        right.view(0.5).unwrap(),
    ] {
        assert!(state.players[0].motion.pos.y > 85.);
        assert!(state.players[1].motion.pos.y < -85.);
    }
    let mut third = Client::connect(&url).unwrap();
    spin(|| {
        host.step().unwrap();
        left.step(movement).unwrap();
        right.step(movement).unwrap();
        match third.step(movement) {
            Ok(()) => false,
            Err(e) => {
                assert_eq!(e, "Room full");
                true
            }
        }
    });
    drop(left);
    spin(|| {
        host.step().unwrap();
        right.step(Drive::default()).unwrap();
        right.humans() == 2
    });
    assert_eq!(host.humans(), 2);
    let tick = host.arena.tick;
    let mut replacement = Client::connect(&url).unwrap();
    spin(|| {
        host.step().unwrap();
        right.step(Drive::default()).unwrap();
        replacement.step(Drive::default()).unwrap();
        replacement.humans() == 3 && right.humans() == 3
    });
    assert_eq!(replacement.seat(), Some(0));
    assert!(replacement.authority().unwrap().tick > tick);
    assert_eq!(host.joins, 3);
    drop(host);
    spin(|| right.step(Drive::default()).is_err());
}
