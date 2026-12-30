use glam::Vec3;
use kestrel_ai::perception::{Memory, PerceptionError, Sense, Stimulus, Vision, audible};
use kestrel_ai::utility::{Candidate, Curve, UtilityError, Winner, select};
use kestrel_ai::{Decision, Trace};
use std::f32::consts::{FRAC_PI_2, TAU};

#[test]
fn sight_cone_range_and_occlusion_filter_in_order() {
    let vision = Vision::new(Vec3::NEG_Z * 2.0, 5.0, FRAC_PI_2).unwrap();
    let eye = Vec3::Y;
    for point in [Vec3::Z, Vec3::X * 2.0, Vec3::NEG_Z * 6.0, Vec3::NAN] {
        assert!(!vision.sees(eye, eye + point, |_, _| panic!("unnecessary raycast")));
    }
    assert!(vision.sees(eye, eye + 5.0 * Vec3::NEG_Z, |from, to| {
        assert_eq!(from, eye);
        assert_eq!(to, eye + 5.0 * Vec3::NEG_Z);
        true
    }));
    assert!(vision.sees(eye, eye + Vec3::new(1.0, 0.0, -1.0), |_, _| true));
    assert!(vision.sees(eye, eye, |_, _| true));
    assert!(!vision.sees(eye, eye + Vec3::NEG_Z, |_, _| false));
    assert!(
        Vision::new(Vec3::NEG_Z, 1.0, TAU)
            .unwrap()
            .sees(Vec3::ZERO, Vec3::Z, |_, _| true)
    );
    assert!(audible(Vec3::ZERO, Vec3::new(0.0, 3.0, 4.0), 5.0));
    assert!(!audible(Vec3::ZERO, Vec3::Z, -1.0));
    assert!(!audible(Vec3::ZERO, Vec3::NAN, 1.0));
}

#[test]
fn invalid_vision_and_extreme_finite_ranges() {
    for (direction, range, fov) in [
        (Vec3::ZERO, 1.0, 1.0),
        (Vec3::NAN, 1.0, TAU),
        (Vec3::Y, f32::INFINITY, 1.0),
        (Vec3::Z, -1.0, 1.0),
        (Vec3::Y, 1.0, f32::NAN),
        (Vec3::X, 0.0, 0.0),
        (Vec3::Z, 2.0, TAU + 0.5),
    ] {
        assert!(matches!(
            Vision::new(direction, range, fov),
            Err(PerceptionError::InvalidVision)
        ));
    }
    let extreme = Vec3::X * f32::MAX;
    let vision = Vision::new(extreme, f32::MAX, TAU).unwrap();
    assert!(vision.sees(Vec3::ZERO, extreme, |_, _| true));
    assert!(!vision.sees(-extreme, extreme, |_, _| true));
    assert!(!audible(-extreme, extreme, f32::MAX));
}

fn heard(entity: u64, strength: f32) -> Stimulus {
    Stimulus {
        entity,
        sense: Sense::Sound,
        position: Vec3::NEG_Z,
        strength,
        lifetime: 2.0,
    }
}

#[test]
fn memory_eviction_decay_refresh_and_expiry_are_deterministic() {
    let mut memory = Memory::new(2);
    let mut log = Trace::new(32);
    for id in [3, 2, 1] {
        assert!(memory.observe(heard(id, 1.0), &mut log).unwrap());
    }
    assert_eq!(
        memory.iter().map(|c| c.last.entity).collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(memory.strongest().unwrap().last.entity, 1);
    assert!(!memory.observe(heard(4, 0.5), &mut log).unwrap());
    memory.advance(1.0, &mut log).unwrap();
    assert_eq!(memory.get(1).unwrap().confidence(), 0.5);
    assert!(memory.observe(heard(4, 0.75), &mut log).unwrap());
    assert!(memory.get(2).is_none());
    assert_eq!(memory.strongest().unwrap().last.entity, 4);
    let seen = Stimulus {
        sense: Sense::Sight,
        position: Vec3::X,
        ..heard(4, 0.25)
    };
    memory.observe(seen, &mut log).unwrap();
    assert_eq!(memory.get(4).unwrap().age(), 0.0);
    assert_eq!(memory.get(4).unwrap().last, seen);
    memory.advance(1.0, &mut log).unwrap();
    assert!(memory.get(1).is_none());
    assert_eq!(memory.strongest().unwrap().confidence(), 0.125);
    memory.advance(1.0, &mut log).unwrap();
    assert!(memory.strongest().is_none());
    assert!(log.iter().any(|d| *d == Decision::Evicted { entity: 3 }));
    assert_eq!(
        log.iter().next_back(),
        Some(&Decision::Expired { entity: 4 })
    );
}

#[test]
fn invalid_memory_updates_are_atomic_and_zero_capacity_ignores_valid_stimuli() {
    let mut log = Trace::default();
    let s = heard(1, 1.0);
    assert!(!Memory::new(0).observe(s, &mut log).unwrap());
    let mut memory = Memory::new(1);
    memory.observe(s, &mut log).unwrap();
    for invalid in [
        heard(1, 0.0),
        heard(1, 1.01),
        heard(1, f32::NAN),
        Stimulus {
            position: Vec3::NAN,
            ..s
        },
        Stimulus {
            lifetime: -1.0,
            ..s
        },
        Stimulus {
            lifetime: f32::INFINITY,
            ..s
        },
    ] {
        assert_eq!(
            memory.observe(invalid, &mut log),
            Err(PerceptionError::InvalidStimulus)
        );
    }
    for bad_dt in [-1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            memory.advance(bad_dt, &mut log),
            Err(PerceptionError::InvalidDelta)
        );
    }
    assert_eq!(memory.get(1).unwrap().last, s);
    assert_eq!(memory.get(1).unwrap().age(), 0.0);
}

#[test]
fn utility_uses_products_vetoes_and_incumbent_hysteresis() {
    let options = [
        Candidate {
            weight: 2.0,
            terms: &[(0.5, Curve::Power(2.0)), (0.5, Curve::Inverse)],
        },
        Candidate {
            weight: 0.75,
            terms: &[(0.5, Curve::SmoothStep)],
        },
        Candidate {
            weight: 9.0,
            terms: &[(0.0, Curve::Threshold(0.1))],
        },
    ];
    let mut log = Trace::new(4);
    assert_eq!(
        select(&options, None, 0.0, &mut log),
        Ok(Some(Winner {
            index: 1,
            score: 0.375
        }))
    );
    assert_eq!(
        log.iter().next(),
        Some(&Decision::Score {
            candidate: 0,
            score: 0.25
        })
    );
    assert_eq!(
        log.iter().next_back(),
        Some(&Decision::Selected { candidate: Some(1) })
    );
    assert_eq!(
        select(&options, Some(0), 0.125, &mut log)
            .unwrap()
            .unwrap()
            .index,
        0
    );
    assert_eq!(
        select(&options, Some(0), 0.1, &mut log)
            .unwrap()
            .unwrap()
            .index,
        1
    );
    assert_eq!(
        select(&options, Some(2), 10.0, &mut log)
            .unwrap()
            .unwrap()
            .index,
        1
    );
    assert_eq!(select(&options[2..], None, 0.0, &mut log), Ok(None));
    assert_eq!(select(&[], None, 0.0, &mut log), Ok(None));
    let tied = [Candidate {
        weight: 1.0,
        terms: &[],
    }; 2];
    assert_eq!(
        select(&tied, None, 0.0, &mut log).unwrap().unwrap().index,
        0
    );
    assert_eq!(
        select(&tied, Some(1), 0.0, &mut log)
            .unwrap()
            .unwrap()
            .index,
        1
    );
}

#[test]
fn invalid_utility_inputs_never_produce_a_winner() {
    let mut trace = Trace::default();
    assert_eq!(
        select(&[], Some(0), 0.0, &mut trace),
        Err(UtilityError::Incumbent)
    );
    assert_eq!(
        select(&[], None, f32::NAN, &mut trace),
        Err(UtilityError::Margin)
    );
    let bad = Candidate {
        weight: f32::INFINITY,
        terms: &[],
    };
    assert_eq!(
        select(&[bad], None, 0.0, &mut trace),
        Err(UtilityError::Weight { candidate: 0 })
    );
    for term in [
        (1.5, Curve::Linear),
        (0.0, Curve::Power(0.0)),
        (f32::NAN, Curve::Inverse),
        (1.0, Curve::Threshold(-1.0)),
    ] {
        let c = Candidate {
            weight: 0.0,
            terms: &[term],
        };
        assert_eq!(
            select(&[c], None, 0.0, &mut trace),
            Err(UtilityError::Term {
                candidate: 0,
                term: 0
            })
        );
    }
}
