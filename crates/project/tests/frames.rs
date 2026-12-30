use kestrel_project::{Controls, Project, Replay, SAMPLES};
use serde_json::json;

fn sample(key: &str) -> Project {
    Project::from_json(SAMPLES.iter().find(|(s, _)| *s == key).unwrap().1).unwrap()
}

#[test]
fn rust_diagnostics_are_read_only_and_follow_the_requested_tick() {
    let mut game = sample("beacon");
    let before = game.invoke("observe", &json!({"nodes":[8,3]})).unwrap();
    let info = &before["nodes"][0]["script"];
    assert_eq!(info["state"].as_array().unwrap().len(), 32);
    assert!(info["last_tick"].is_null() && info["fuel_used"].is_null());
    assert!(before["nodes"][1].get("script").is_none());
    let replay = json!({"actions":[{"ticks":6}]});
    let frame = game
        .invoke("replay_at", &json!({"tick":4,"replay":replay}))
        .unwrap();
    let snapshot = &frame["scripts"][0];
    assert_eq!(snapshot["id"], 8);
    assert_eq!(snapshot["last_tick"], 4);
    assert!(snapshot["state"][0].as_f64().unwrap() > 0.);
    let cost = snapshot["fuel_used"].as_u64().unwrap();
    assert!(cost > 0 && cost <= snapshot["fuel_budget"].as_u64().unwrap());
    assert!(snapshot.get("wasm").is_none() && snapshot.get("source").is_none());
    assert!(snapshot["fault"].is_null());
    assert_eq!(
        game.invoke("observe", &json!({"nodes":[8,3]})).unwrap(),
        before
    );
    let step = game
        .invoke(
            "step",
            &json!({"tick":0,"base_revision":before["revision"],"ticks":4,"nodes":[8]}),
        )
        .unwrap();
    assert_eq!(&step["nodes"][0]["script"], snapshot);
}

#[test]
fn frame_boundaries_and_bad_inputs_leave_the_live_world_intact() {
    let mut p = sample("starwake");
    p.simulation.step(Controls::default()).unwrap();
    let live = p.observe();
    let tape = json!({"actions":[{"ticks":2,"input":{"axis":[1,0]}},{"ticks":3,"input":{"axis":[0,1],"action":true}}],"expect":{"complete":true}});
    let frame = |p: &mut Project, tick| p.invoke("replay_at", &json!({"tick":tick,"replay":tape}));
    let start = frame(&mut p, 0).unwrap();
    assert!(start["input"].is_null());
    assert_eq!(start["next_input"]["axis"], json!([1.0, 0.0]));
    assert_eq!(start["duration"], 5);
    let switch = frame(&mut p, 2).unwrap();
    assert_eq!(switch["input"]["axis"], json!([1.0, 0.0]));
    assert_eq!(switch["next_input"]["axis"], json!([0.0, 1.0]));
    assert_eq!(switch["next_input"]["action"], true);
    assert!(switch.get("passed").is_none());
    let end = frame(&mut p, 5).unwrap();
    assert!(end["next_input"].is_null());
    assert_eq!(end["passed"], false);
    assert!(!end["failures"].as_array().unwrap().is_empty());
    assert!(frame(&mut p, 6).is_err());
    // The entire recording is checked, even when only frame zero is requested.
    let invalid = json!({"tick":0,"replay":{"actions":[{"ticks":2},{"ticks":0}]}});
    assert!(p.invoke("replay_at", &invalid).is_err());
    assert_eq!(p.observe(), live);
}

#[test]
fn inspector_reports_the_same_events_as_the_solver_and_simulation() {
    let mut p = sample("beacon");
    let (report, tape) = p.playtest().unwrap();
    assert_eq!(report["passed"], true);
    let test = p.test(&tape).unwrap();
    let first = &test["events"][0];
    let frame = p
        .invoke(
            "replay_at",
            &json!({"tick":first["tick"],"replay":tape,"sense":{"rays":2}}),
        )
        .unwrap();
    assert_eq!(&frame["events"][0], first);
    assert_eq!(frame["sense"]["rays"].as_array().unwrap().len(), 2);
    let end = p
        .inspect_frame(&tape, tape.validate().unwrap(), None)
        .unwrap();
    for key in [
        "score", "tick", "complete", "hits", "player", "passed", "failures",
    ] {
        assert_eq!(end[key], test[key]);
    }
    assert_eq!(p.simulation.tick, 0);
}

#[test]
fn hypothetical_frame_edits_do_not_land_in_the_project() {
    let mut p = sample("starwake");
    let before = p.snapshot().unwrap();
    let player = p.observe()["player"]["id"].clone();
    let replay: Replay = serde_json::from_value(json!({"actions":[{"ticks":1}]})).unwrap();
    let patch = json!({"base_revision":p.scene().revision(),"ops":[{"op":"set_transform","id":player,"translation":[3.25,1.75,0.0]}]});
    let frame = p
        .invoke(
            "replay_at",
            &json!({"tick":0,"replay":replay,"patch":patch}),
        )
        .unwrap();
    assert_eq!(frame["player"]["position"], json!([3.25, 1.75, 0.0]));
    assert_eq!(p.snapshot().unwrap(), before);
}
