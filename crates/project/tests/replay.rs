use kestrel_project::{Controls, MAX_REPLAY_TICKS, Project, Recorder, Replay, SAMPLES};
use serde_json::json;

#[test]
fn interactive_play_requires_current_state_and_preflights_ids() {
    let mut p = Project::from_json(SAMPLES[0].1).unwrap();
    let initial = p.observe();
    let id = initial["player"]["id"].clone();
    let input = json!({"base_revision":0,"tick":0,"ticks":5,"input":{"axis":[1,0]},"nodes":[id]});
    let result = p.invoke("step", &input).unwrap();
    assert_eq!(result["tick"], 5);
    assert_eq!(result["nodes"][0]["position"], result["player"]["position"]);
    assert_ne!(result["player"], initial["player"]);
    assert!(p.invoke("step", &input).is_err());
    for (key, bad) in [
        ("ticks", json!(601)),
        ("nodes", json!([4294967295u32])),
        ("input", json!({"action":"yes"})),
        ("base_revision", json!(3)),
    ] {
        let mut args = input.clone();
        args["tick"] = 5.into();
        args[key] = bad;
        assert!(p.invoke("step", &args).is_err());
        assert_eq!(p.observe()["tick"], 5);
    }
    let reset = p
        .invoke("reset", &json!({"base_revision":0,"tick":5}))
        .unwrap();
    assert_eq!(reset, initial);
}

#[test]
fn planner_tapes_round_trip_in_isolation_and_catch_regressions() {
    for (_, src) in SAMPLES.into_iter().take(3) {
        let mut p = Project::from_json(src).unwrap();
        let report = p.invoke("autoplay", &json!({"record":true})).unwrap();
        let replay: Replay = serde_json::from_value(report["replay"].clone()).unwrap();
        assert!(replay.actions.len() < replay.inputs().count());
        assert_eq!(report["tick"], replay.validate().unwrap());
        let trial = p.test(&replay).unwrap();
        assert_eq!(trial["passed"], true, "{trial}");
        assert_eq!(trial["player"], report["player"]);
        assert_eq!(trial["complete"], true);
        assert_eq!(
            trial["events"].as_array().unwrap().last().unwrap()["cue"],
            "complete"
        );
        let mut bad = report["replay"].clone();
        bad["expect"]["min_score"] = 1000.into();
        bad["expect"]["positions"][0]["position"] = json!([1000., 0., 0.]);
        let negative = p.invoke("test", &json!({"replay":bad})).unwrap();
        assert_eq!(negative["passed"], false);
        assert_eq!(negative["failures"].as_array().unwrap().len(), 2);
        assert_eq!(p.simulation.tick, 0);
        assert_eq!(p.scene().revision(), 0);
    }
}

#[test]
fn tapes_are_bounded_and_strictly_typed() {
    let mut p = Project::from_json(SAMPLES[0].1).unwrap();
    for doc in [
        json!({"actions":[]}),
        json!({"version":2,"actions":[{"ticks":1}]}),
        json!({"actions":[{"ticks":0}]}),
        json!({"actions":[{"ticks":1},{"ticks":4294967295u32}]}),
        json!({"actions":[{"ticks":1}],"expect":{"min_socre":10}}),
        json!({"actions":[{"ticks":1}],"expect":{"positions":[{"id":2,"position":[0,0,0],"tolerance":-1}]}}),
    ] {
        assert!(p.invoke("test", &json!({"replay":doc})).is_err());
    }
    let mut rec = Recorder::default();
    for _ in 0..MAX_REPLAY_TICKS {
        assert!(rec.record(Controls::default()));
    }
    assert!(rec.full());
    assert!(!rec.record(Controls::default()));
    assert!(rec.finish(p.scene(), &p.simulation).is_err());
}
