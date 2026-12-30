use glam::{Vec2, Vec3};
use kestrel_project::*;
use serde_json::json;

const BAY: &str = include_str!("../../../samples/beacon.kestrel.json");
const SPACE: &str = include_str!("../../../samples/starwake.kestrel.json");
const YARD: &str = include_str!("../../../samples/yard.kestrel.json");
const PIN: &str = include_str!("../../../samples/pinfall.kestrel.json");

#[test]
fn navigation_completes_both_collection_games() {
    for source in [BAY, SPACE] {
        let mut p = Project::from_json(source).unwrap();
        let result = p.invoke("autoplay", &json!({})).unwrap();
        assert_eq!(result["complete"], true, "{result}");
        assert_eq!(p.simulation.tick, 0);
    }
}

#[test]
fn samples_are_executable_and_reproducible() {
    for source in [BAY, SPACE, YARD, PIN] {
        let project = Project::from_json(source).unwrap();
        let actions = [
            Action {
                ticks: 100,
                input: Controls {
                    axis: Vec2::X,
                    ..Default::default()
                },
            },
            Action {
                ticks: 140,
                input: Controls::default(),
            },
        ];
        let a = project.simulate(&actions).unwrap();
        assert_eq!(a, project.simulate(&actions).unwrap());
        assert_eq!(a["tick"], 240);
        assert_eq!(a["faults"], json!([]));
        assert_eq!(project.simulation.tick, 0);
        let reopened = Project::from_json(&project.scene().to_snapshot_json().unwrap()).unwrap();
        assert_eq!(reopened.inspect(), project.inspect());
    }
}

#[test]
fn scene_tools_preview_commit_and_conflict_are_atomic() {
    let mut p = Project::from_json(BAY).unwrap();
    let original = p.snapshot().unwrap();
    let transaction = json!({"patch":{"base_revision":0,"ops":[
        {"op":"rename","id":3,"name":"Lantern tower"},
        {"op":"set_transform","id":3,"translation":[1.5,0.1,0.3]}
    ]}});
    let preview = p.invoke("preview", &transaction).unwrap();
    assert_eq!(preview["revision"], 1);
    assert_eq!(p.snapshot().unwrap(), original);
    let saved = p.invoke("apply", &transaction).unwrap();
    assert_eq!(saved["revision"], 1);
    assert!(p.invoke("apply", &transaction).is_err());
    assert_eq!(p.scene().node(3).unwrap().name, "Lantern tower");
    assert!(
        p.simulation
            .object(4)
            .unwrap()
            .center()
            .abs_diff_eq(Vec3::new(1.5, 5.16, 0.3), 1e-4)
    );
    assert!(p.invoke("undo", &json!({"base_revision":0})).is_err());
    assert_eq!(p.undo().unwrap(), 2);
    assert_eq!(p.scene().node(3).unwrap().name, "North Light");
    assert_eq!(p.redo().unwrap(), 3);
    assert_eq!(p.scene().node(3).unwrap().name, "Lantern tower");
}

#[test]
fn rejected_component_never_leaves_partial_changes() {
    let mut p = Project::from_json(YARD).unwrap();
    for (key, value) in [
        ("mesh", json!({"shape":"sorry"})),
        ("mesh", json!({"glow":-1})),
        ("body", json!({"mass":-1.0})),
        ("script", json!({"source":"pub fn update() {}"})),
        ("player", json!({"bounds":[5,0,3,4]})),
    ] {
        let initial = p.snapshot().unwrap();
        let commands = json!({"patch":{"base_revision":0,"ops":[{"op":"remove","id":100},
            {"op":"set_component","id":2,"key":key,"value":value}]}});
        assert!(p.invoke("apply", &commands).is_err());
        assert_eq!(initial, p.snapshot().unwrap());
    }
}

#[test]
fn scripts_reload_without_resetting_gameplay() {
    let mut p = Project::from_json(BAY).unwrap();
    for _ in 0..60 {
        p.simulation.step(Controls::default()).unwrap();
    }
    let patch = |revision, bytes: &[u8]| {
        let module = kestrel_project::Script::from_module(bytes).unwrap();
        json!({"patch":{"base_revision":revision,"ops":[
            {"op":"set_component","id":8,"key":"script","value":module}
        ]}})
    };
    p.invoke(
        "apply",
        &patch(
            0,
            include_bytes!("../../script/tests/fixtures/replace.wasm"),
        ),
    )
    .unwrap();
    assert_eq!(p.simulation.tick, 60);
    p.simulation.step(Controls::default()).unwrap();
    let wave = p.simulation.script_state(8, 0).unwrap();
    assert!((wave - 1. - 2. * DT).abs() < 0.0001);
    for invalid in [
        &include_bytes!("../../script/tests/fixtures/fuel.wasm")[..],
        &include_bytes!("../../script/tests/fixtures/invalid.wasm")[..],
    ] {
        assert!(p.invoke("apply", &patch(1, invalid)).is_err());
        assert_eq!(p.scene().revision(), 1);
        assert_eq!(p.simulation.tick, 61);
    }
    let mut stale = patch(
        1,
        include_bytes!("../../script/tests/fixtures/replace.wasm"),
    );
    stale["patch"]["ops"][0]["value"]["source"] = json!("pub fn update() {}");
    assert!(p.invoke("apply", &stale).is_err());
    assert_eq!(p.simulation.script_state(8, 0), Some(wave));
}

#[test]
fn bodies_move_in_both_dimensions() {
    for (data, id) in [(YARD, 100), (PIN, 33)] {
        let mut p = Project::from_json(data).unwrap();
        let position = p.simulation.object(id).unwrap().center();
        p.simulation.impulse(id, Vec3::X).unwrap();
        for _ in 0..40 {
            p.simulation.step(Controls::default()).unwrap();
        }
        let delta = p.simulation.object(id).unwrap().center() - position;
        assert!(delta.length() > 0.5);
        assert!(p.simulation.impulse(1, Vec3::X).is_err());
        p.reset().unwrap();
        assert_eq!(p.simulation.object(id).unwrap().center(), position);
    }
}

#[test]
fn pickup_reward_and_agent_decisions_are_observable() {
    let p = Project::from_json(BAY).unwrap();
    let input = Controls {
        target: Some(Vec2::new(-2.37, 2.79)),
        ..Default::default()
    };
    let trace = p.simulate(&[Action { ticks: 60, input }]).unwrap();
    assert_eq!(trace["collected"], 1);
    assert_eq!(trace["score"], 1);
    assert_eq!(trace["agents"][0]["id"], 11);
    assert!(!trace["nearest_pickup"].is_null());
    assert!(
        p.simulate(&[Action {
            ticks: u32::MAX,
            input
        }])
        .is_err()
    );
}

#[test]
fn independent_instances_start_with_fresh_rust_state_and_shared_blobs() {
    use std::sync::Arc;
    let mut script = kestrel_project::Script::from_module(include_bytes!(
        "../../script/tests/fixtures/count.wasm"
    ))
    .unwrap();
    script.params[1] = 1.;
    let data = json!({"version":1,"name":"Cache test","nodes":[
        {"id":1,"name":"Flag","components":{
            "asset":{"format":"obj","data":"diAwIDAgMAp2IDEgMCAwCnYgMCAxIDAKZiAxIDIgMwo="},
            "script":script
        }}
    ]});
    let mut p = Project::from_json(&data.to_string()).unwrap();
    let original = p.simulation.object(1).unwrap().asset.clone().unwrap();
    p.simulation.step(Controls::default()).unwrap();
    let sim = p.instantiate().unwrap();
    assert_eq!(p.simulation.script_state(1, 0), Some(1.));
    assert_eq!(sim.script_state(1, 0), Some(0.));
    assert!(Arc::ptr_eq(
        &original,
        sim.object(1).unwrap().asset.as_ref().unwrap()
    ));
    script.params[0] = 10.;
    script.params[1] = 2.;
    p.invoke("apply",&json!({"patch":{"base_revision":0,"ops":[{"op":"set_component","id":1,"key":"script","value":script}]}})).unwrap();
    assert_eq!(p.simulation.script_state(1, 0), Some(1.));
    let mut fresh = p.instantiate().unwrap();
    fresh.step(Controls::default()).unwrap();
    assert_eq!(fresh.script_state(1, 0), Some(12.));
    assert!(Arc::ptr_eq(
        &original,
        fresh.object(1).unwrap().asset.as_ref().unwrap()
    ));
}
