use glam::Vec3;
use kestrel_ai::llm::{
    Adapter, AdapterError as Error, Limits, MAX_CHOICES, MAX_OBSERVATIONS, Offer, Reading,
};
use kestrel_ai::{Decision, Trace};
use serde_json::json;

#[derive(Debug, PartialEq, Eq)]
enum Local {
    Wait,
    Inspect {
        entity: u64,
        internal_path: Vec<i32>,
    },
}

fn choices() -> Vec<Offer<Local>> {
    vec![
        Offer {
            name: "wait",
            target: None,
            action: Local::Wait,
        },
        Offer {
            name: "inspect",
            target: Some(7),
            action: Local::Inspect {
                entity: 7,
                internal_path: vec![113, 214],
            },
        },
    ]
}

#[test]
fn exposes_only_a_projection_and_returns_the_prebound_local_value() {
    let mut adapter = Adapter::new(Limits::default()).unwrap();
    let mut log = Trace::new(5);
    let request = adapter
        .issue(
            0,
            &[
                ("seen", Reading::Flag(true)),
                ("target", Reading::Entity(7)),
                ("pos", Reading::Position(Vec3::NEG_Z)),
                ("hp", Reading::Number(0.5)),
                ("allies", Reading::Count(2)),
            ],
            choices(),
            &mut log,
        )
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&request.json).unwrap();
    assert_eq!(
        payload,
        json!({
            "id":1,"observations":{"seen":true,"target":7,"pos":[0.0,0.0,-1.0],"hp":0.5,"allies":2},
            "choices":[["wait",null],["inspect",7]]
        })
    );
    assert_eq!(
        adapter.resolve(
            1,
            request.id,
            b"[1,1]",
            |a| matches!(a, Local::Inspect { entity: 7, .. }),
            &mut log
        ),
        Ok(Local::Inspect {
            entity: 7,
            internal_path: vec![113, 214]
        })
    );
    assert_eq!(
        log.iter().next_back(),
        Some(&Decision::Accepted { id: 1, choice: 1 })
    );
    assert_eq!(
        adapter.resolve(1, request.id, b"[1,0]", |_| true, &mut log),
        Err(Error::UnknownRequest)
    );
}

#[test]
fn rejects_ambiguous_or_malformed_replies_before_consulting_the_world() {
    for (reply, expected) in [
        ("", Error::MalformedReply),
        ("[1]", Error::MalformedReply),
        ("[1,0,1]", Error::MalformedReply),
        ("[1,\"0\"]", Error::MalformedReply),
        ("[1,-1]", Error::MalformedReply),
        ("[1,1.0]", Error::MalformedReply),
        ("[1,0] [1,1]", Error::MalformedReply),
        ("{\"id\":1,\"choice\":0}", Error::MalformedReply),
        ("[1,18446744073709551616]", Error::MalformedReply),
        ("[1,18446744073709551615]", Error::InvalidChoice),
        ("[1,2]", Error::InvalidChoice),
        ("[99,0]", Error::MismatchedId),
    ] {
        let mut adapter = Adapter::new(Limits::default()).unwrap();
        let mut log = Trace::new(1);
        let req = adapter.issue(0, &[], choices(), &mut log).unwrap();
        assert_eq!(
            adapter.resolve(
                1,
                req.id,
                reply.as_bytes(),
                |_| panic!("unchecked action"),
                &mut log
            ),
            Err(expected),
            "{reply}"
        );
        assert_eq!(
            log.iter().next(),
            Some(&Decision::Rejected {
                id: Some(1),
                reason: expected
            })
        );
        assert_eq!(
            adapter.resolve(1, req.id, b"[1,0]", |_| true, &mut log),
            Err(Error::UnknownRequest)
        );
    }
}

#[test]
fn response_must_still_be_legal_and_cannot_be_retried() {
    let mut adapter = Adapter::new(Limits::default()).unwrap();
    let mut log = Trace::default();
    adapter.issue(0, &[], choices(), &mut log).unwrap();
    assert_eq!(
        adapter.resolve(1, 1, b"[1,1]", |_| false, &mut log),
        Err(Error::Disallowed)
    );
    assert_eq!(
        adapter.resolve(1, 1, b"[1,1]", |_| true, &mut log),
        Err(Error::UnknownRequest)
    );
}

#[test]
fn stale_delivery_does_not_cancel_new_pending_work_and_time_is_monotonic() {
    let mut adapter = Adapter::new(Limits {
        ttl_ticks: 3,
        ..Limits::default()
    })
    .unwrap();
    let mut log = Trace::new(8);
    adapter.issue(10, &[], choices(), &mut log).unwrap();
    assert_eq!(
        adapter.issue(12, &[], choices(), &mut log),
        Err(Error::Busy)
    );
    assert_eq!(
        adapter.issue(11, &[], choices(), &mut log),
        Err(Error::TimeReversed)
    );
    let req = adapter.issue(13, &[], choices(), &mut log).unwrap();
    assert_eq!(req.id, 2);
    assert!(log.iter().any(|d| *d
        == Decision::Rejected {
            id: Some(1),
            reason: Error::Expired
        }));
    assert_eq!(
        adapter.resolve(14, 1, b"[1,0]", |_| true, &mut log),
        Err(Error::UnknownRequest)
    );
    assert_eq!(
        adapter.resolve(13, 2, b"[2,0]", |_| true, &mut log),
        Err(Error::TimeReversed)
    );
    assert_eq!(
        adapter.resolve(15, 2, b"[2,0]", |_| true, &mut log),
        Ok(Local::Wait)
    );
    adapter.issue(15, &[], choices(), &mut log).unwrap();
    assert_eq!(
        adapter.resolve(18, 3, b"[3,0]", |_| true, &mut log),
        Err(Error::Expired)
    );
}

#[test]
fn rolling_quota_byte_limit_and_cancellation() {
    let limits = Limits {
        calls_per_window: 2,
        window_ticks: 10,
        reply_bytes: 5,
        ..Limits::default()
    };
    let mut adapter = Adapter::new(limits).unwrap();
    let mut log = Trace::default();
    adapter.issue(9, &[], choices(), &mut log).unwrap();
    assert_eq!(
        adapter.resolve(9, 1, b"[1, 0]", |_| true, &mut log),
        Err(Error::ReplyTooLarge)
    );
    adapter.issue(10, &[], choices(), &mut log).unwrap();
    assert!(!adapter.cancel(1, &mut log));
    assert!(adapter.cancel(2, &mut log));
    assert!(!adapter.cancel(2, &mut log));
    assert_eq!(
        adapter.issue(18, &[], choices(), &mut log),
        Err(Error::RateLimited)
    );
    assert_eq!(adapter.issue(19, &[], choices(), &mut log).unwrap().id, 3);
    assert_eq!(
        adapter.resolve(19, 3, b"[3,0]", |_| true, &mut log),
        Ok(Local::Wait)
    );
    assert_eq!(
        adapter.issue(19, &[], choices(), &mut log),
        Err(Error::RateLimited)
    );
    assert_eq!(adapter.issue(20, &[], choices(), &mut log).unwrap().id, 4);
}

#[test]
fn bad_observations_or_offers_consume_neither_ids_nor_quota() {
    let mut adapter = Adapter::new(Limits {
        calls_per_window: 1,
        ..Limits::default()
    })
    .unwrap();
    let mut log = Trace::default();
    for (observations, expected) in [
        (vec![("value", Reading::Number(f32::NAN))], Error::NonFinite),
        (
            vec![("pos", Reading::Position(Vec3::INFINITY))],
            Error::NonFinite,
        ),
        (vec![("bad input", Reading::Count(1))], Error::InvalidName),
        (vec![("", Reading::Count(1))], Error::InvalidName),
        (vec![("a", Reading::Count(1)); 2], Error::Duplicate),
        (
            vec![("a", Reading::Count(1)); MAX_OBSERVATIONS + 1],
            Error::InvalidCount,
        ),
    ] {
        assert_eq!(
            adapter.issue(0, &observations, choices(), &mut log),
            Err(expected)
        );
    }
    assert_eq!(
        adapter.issue(0, &[], vec![], &mut log),
        Err(Error::InvalidCount)
    );
    let many = (0..=MAX_CHOICES)
        .map(|_| Offer {
            name: "no",
            target: None,
            action: Local::Wait,
        })
        .collect();
    assert_eq!(
        adapter.issue(0, &[], many, &mut log),
        Err(Error::InvalidCount)
    );
    let mut offers = choices();
    offers[1].name = "; exec";
    assert_eq!(
        adapter.issue(0, &[], offers, &mut log),
        Err(Error::InvalidName)
    );
    let mut offers = choices();
    offers[1].name = "wait";
    offers[1].target = None;
    assert_eq!(
        adapter.issue(0, &[], offers, &mut log),
        Err(Error::Duplicate)
    );
    assert_eq!(adapter.issue(0, &[], choices(), &mut log).unwrap().id, 1);
}

#[test]
fn request_byte_budget_is_inclusive_and_configuration_is_checked() {
    assert!(matches!(
        Adapter::<()>::new(Limits {
            window_ticks: 0,
            ..Limits::default()
        }),
        Err(Error::InvalidLimits)
    ));
    let mut log = Trace::default();
    let req = Adapter::new(Limits::default())
        .unwrap()
        .issue(0, &[], choices(), &mut log)
        .unwrap();
    let mut adapter = Adapter::new(Limits {
        request_bytes: req.json.len(),
        ..Limits::default()
    })
    .unwrap();
    assert_eq!(
        adapter.issue(0, &[("hp", Reading::Number(0.5))], choices(), &mut log),
        Err(Error::RequestTooLarge)
    );
    assert_eq!(adapter.issue(0, &[], choices(), &mut log), Ok(req));
}
