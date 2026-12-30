use kestrel_project::*;
use serde_json::json;

fn fixture(revision: u64, script: Script) -> Project {
    let data = json!({"name":"Hot load","revision":revision,"version":1,"nodes":[
        {"id":7,"components":{"script":script}},
        {"id":9,"translation":[1,0,0],"components":{"player":{}}}
    ]});
    Project::from_json(&data.to_string()).unwrap()
}
fn counter(add: f32) -> Script {
    let mut script =
        Script::from_module(include_bytes!("../../script/tests/fixtures/count.wasm")).unwrap();
    script.params[1] = add;
    script
}
fn count(p: &Project) -> f32 {
    p.simulation.script_state(7, 0).unwrap()
}

#[test]
fn compact_rust_edits_reuse_modules_and_commit_the_previewed_code() {
    let mut project = fixture(3, counter(1.));
    project.simulation.step(Controls::default()).unwrap();
    let tuned: Patch = serde_json::from_value(json!({"base_revision":3,"ops":[
        {"op":"set_component","id":7,"key":"script","value":{"params":[0,5,0,0,0,0,0,0]}}
    ]}))
    .unwrap();
    let bytes = project.scene().node(7).unwrap().components["script"]["wasm"].clone();
    project.apply(&tuned).unwrap();
    assert_eq!(
        project.scene().node(7).unwrap().components["script"]["wasm"],
        bytes
    );
    assert_eq!(count(&project), 1.);
    project.simulation.step(Controls::default()).unwrap();
    assert_eq!(count(&project), 6.);
    let patch: Patch = serde_json::from_value(json!({"base_revision":4,"ops":[
        {"op":"set_component","id":7,"key":"script","value":{"preset":"pulse"}},
        {"op":"set_component","id":7,"key":"script","value":{"params":[2,4,0,0,0,0,0,0]}},
        {"op":"add","node":{"id":10,"components":{"script":{"preset":"switch"}}}}
    ]}))
    .unwrap();
    let preview = project.preview(&patch).unwrap();
    assert_eq!(project.scene().revision(), 4);
    project.apply(&patch).unwrap();
    assert_eq!(project.snapshot().unwrap(), preview.snapshot().unwrap());
    let script = &project.scene().node(7).unwrap().components["script"];
    assert_eq!(script["source"], Script::preset("pulse").unwrap().source);
    assert_eq!(script["params"][0], 2.);
    let key = &project.scene().node(10).unwrap().components["script"];
    assert_eq!(key["source"], Script::preset("switch").unwrap().source);
    assert_eq!(key["params"][1], 2.);
    assert!(key.get("preset").is_none());
    assert!(project.apply(&patch).is_err());
    let restored = Project::from_json(&project.snapshot().unwrap().to_string()).unwrap();
    assert_eq!(restored.snapshot().unwrap(), project.snapshot().unwrap());
    project.undo().unwrap();
    assert_eq!(
        project.scene().node(7).unwrap().components["script"]["wasm"],
        bytes
    );
    assert!(project.scene().node(10).is_none());
}

#[test]
fn malformed_rust_shortcuts_cannot_reuse_removed_or_unknown_scripts() {
    let mut p = fixture(0, counter(1.));
    let unchanged = p.snapshot().unwrap();
    let set = |id, value| json!({"op":"set_component","id":id,"key":"script","value":value});
    let params = json!({"params":[1,2,0,0,0,0,0,0]});
    for ops in [
        vec![set(7, json!({"preset":"unknown"}))],
        vec![set(7, json!({"preset":"spin","source":"arbitrary"}))],
        vec![set(7, json!({"preset":"spin","wasm":""}))],
        vec![set(7, json!({"params":[1]}))],
        vec![set(9, params.clone())],
        vec![
            json!({"op":"remove_component","id":7,"key":"script"}),
            set(7, params),
        ],
    ] {
        let patch: Patch = serde_json::from_value(json!({"base_revision":0,"ops":ops})).unwrap();
        assert!(p.preview(&patch).is_err());
        assert!(p.apply(&patch).is_err());
        assert_eq!(p.snapshot().unwrap(), unchanged);
    }
}

#[test]
fn compatible_scripts_reload_without_restarting_a_move() {
    let mut p = fixture(3, counter(1.));
    let input = Controls {
        axis: glam::Vec2::X,
        ..Default::default()
    };
    for _ in 0..7 {
        p.simulation.step(input).unwrap();
    }
    let pos = p.simulation.player().unwrap().center();
    assert_eq!(
        p.reload(fixture(4, counter(1.))).unwrap(),
        Reload::Unchanged
    );
    assert_eq!(p.scene().revision(), 4);
    assert_eq!(p.simulation.tick, 7);
    assert_eq!(count(&p), 7.);
    let edited = counter(2.);
    assert_eq!(p.reload(fixture(5, edited)).unwrap(), Reload::Scripts);
    assert_eq!(p.simulation.player().unwrap().center(), pos);
    assert_eq!(count(&p), 7.);
    p.simulation.step(input).unwrap();
    assert_eq!(p.simulation.tick, 8);
    assert_eq!(count(&p), 9.);
    assert_eq!(p.simulation.object(7).unwrap().center().y, 9.);
}

#[test]
fn broken_replacement_is_atomic_and_a_structural_change_restarts() {
    let mut p = fixture(0, counter(1.));
    p.simulation.step(Controls::default()).unwrap();
    for bytes in [
        &include_bytes!("../../script/tests/fixtures/fuel.wasm")[..],
        &include_bytes!("../../script/tests/fixtures/invalid.wasm")[..],
    ] {
        let script = Script::from_module(bytes).unwrap();
        assert!(p.reload(fixture(1, script)).is_err());
        assert_eq!(p.scene().revision(), 0);
        assert_eq!(p.simulation.tick, 1);
        assert_eq!(count(&p), 1.);
    }
    let mut changed = p.snapshot().unwrap();
    changed["nodes"][1]["translation"] = json!([7, 0, 0]);
    assert_eq!(
        p.reload(Project::from_json(&changed.to_string()).unwrap())
            .unwrap(),
        Reload::Restart
    );
    assert_eq!(p.simulation.tick, 0);
    assert_eq!(p.simulation.player().unwrap().center().x, 7.);
    assert_eq!(count(&p), 0.);
}

#[test]
fn studio_and_automation_share_json_id_and_revision_limits() {
    assert!(Project::from_json(r#"{"version":1,"name":"zero","nodes":[{"id":0}]}"#).is_err());
    assert!(
        Project::from_json(
            r#"{"version":1,"name":"large","revision":9007199254740992,"nodes":[]}"#
        )
        .is_err()
    );
    let mut s = Scene::new("Bounded");
    s.set_history_limit(0);
    let mut p = Project::new(s).unwrap();
    p.apply(&Patch {
        base_revision: 0,
        ops: vec![Edit::Add {
            node: Node::new(3, "one"),
        }],
    })
    .unwrap();
    assert!(!p.scene().can_undo());
    let mut p = fixture(0, counter(1.));
    p.apply(&Patch {
        base_revision: 0,
        ops: vec![Edit::SetComponent {
            id: 7,
            key: "payload".into(),
            value: json!("x".repeat(1_048_576)),
        }],
    })
    .unwrap();
    assert!(p.scene().history_limit() < 48);
    assert!(p.scene().can_undo());
}
