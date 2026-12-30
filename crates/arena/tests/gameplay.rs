use kestrel::prelude::{Vec2, vec2};
use kestrel_arena::sim::*;

#[test]
fn goals_reset_both_players_and_finish_before_rematch() {
    let mut a = Arena {
        phase: Phase::Live,
        delay: 0,
        ..Default::default()
    };
    let blank = [Drive::default(); 2];
    for i in 1..=TARGET {
        a.disc = Motion {
            pos: vec2(HALF.x + DISC - 1., 0.),
            vel: Vec2::X * 500.,
        };
        a.step(blank);
        assert_eq!(a.phase, Phase::Goal);
        assert_eq!(a.score, [i, 0]);
        for _ in 0..GOAL {
            a.step(blank);
        }
        if i == TARGET {
            break;
        }
        assert_eq!(a.phase, Phase::Ready);
        assert_eq!(a.disc, Motion::default());
        for _ in 0..READY {
            a.step(blank);
        }
    }
    assert_eq!(a.winner(), Some(0));
    assert_eq!(a.phase, Phase::Finished);
    for _ in 0..FINISH {
        a.step(blank);
    }
    assert_eq!(a.score, [0; 2]);
    assert_eq!(a.phase, Phase::Ready);
    assert_eq!(a.round, 2);
}

#[test]
fn cpu_matches_consistently_exchange_shots_and_stay_within_bounds() {
    let mut a = Arena::default();
    let mut b = a;
    let mut touches = [0u32; 2];
    let mut goals = 0;
    for _ in 0..30000 {
        let moves = [a.bot(0), a.bot(1)];
        let old = a;
        a.step(moves);
        b.step([b.bot(0), b.bot(1)]);
        assert_eq!(a, b);
        assert!(a.disc.pos.abs().cmple(HALF + Vec2::splat(64.)).all());
        if a.phase == Phase::Goal && old.phase == Phase::Live {
            goals += 1;
        }
        for (i, p) in a.players.iter().enumerate() {
            assert!(
                p.motion
                    .pos
                    .abs()
                    .cmple(HALF - Vec2::splat(PAWN - 0.001))
                    .all()
            );
            if a.touches[i] > old.touches[i] {
                touches[i] += 1;
            }
        }
    }
    println!("bot rounds={} goals={goals} touches={touches:?}", a.round);
    assert!(a.round > 1 && goals > 3 && touches.iter().all(|&n| n >= 12));
}

#[test]
fn charge_and_collisions_are_bounded() {
    let mut a = Arena {
        phase: Phase::Live,
        delay: 0,
        ..Default::default()
    };
    let drive = Drive {
        axis: Vec2::X * 100.,
        dash: true,
    };
    a.step([drive, Drive::default()]);
    assert_eq!(a.players[0].cooldown, COOLDOWN);
    for _ in 0..8 {
        a.step([drive, Drive::default()]);
    }
    assert_eq!(a.players[0].cooldown, COOLDOWN - 8);
    for _ in 0..160 {
        a.step([drive, Drive::default()]);
    }
    assert!(a.players[0].motion.pos.x < HALF.x);
    assert!(a.touches[0] > 0 || a.score[0] > 0);
}
