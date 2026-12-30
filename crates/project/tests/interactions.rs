use glam::Vec2;
use kestrel_project::{Controls, Cue, Project, Simulation};
use serde_json::{Value, json};

fn project(nodes: Value) -> Project {
    let mut all = vec![
        json!({"id":1,"name":"Room","components":{"world":{"mode":"2d"}}}),
        json!({"id":2,"name":"Runner","components":{"player":{"radius":0.2,"speed":60,"bounds":[-5,-1,5,1]}}}),
    ];
    all.extend(nodes.as_array().unwrap().iter().cloned());
    Project::from_json(&json!({"version":1,"name":"Switches","nodes":all}).to_string()).unwrap()
}
fn advance(sim: &mut Simulation, x: f32, action: bool) {
    sim.step(Controls {
        target: Some(Vec2::new(x, 0.)),
        action,
        ..Default::default()
    })
    .unwrap();
}

#[test]
fn simultaneous_zones_and_receivers_use_a_tick_snapshot() {
    for reverse in [false, true] {
        let mut input = json!([
            {"id":3,"name":"Plate","components":{"trigger":{"channel":32}}},
            {"id":4,"name":"Exit","components":{"trigger":{"channel":2,"requires":32}}},
            {"id":5,"name":"Door","translation":[2,0,0],"components":{"receiver":{"channel":32,"show_when_on":false}}},
            {"id":6,"parent":5,"name":"Lock","components":{"blocker":{"radius":0.75}}},
            {"id":7,"name":"Lamp","components":{"receiver":{"channel":32}}}
        ]);
        if reverse {
            input.as_array_mut().unwrap().reverse();
        }
        let mut s = project(input).simulation;
        assert_eq!(s.blockers().len(), 1);
        assert!(!s.object(7).unwrap().visible);
        advance(&mut s, 0., false);
        assert!(s.signal(32) && !s.signal(2));
        assert!(s.blockers().is_empty());
        assert!(!s.object(6).unwrap().visible && s.object(7).unwrap().visible);
        assert!(
            s.events()
                .any(|(id, cue)| id == Some(3) && matches!(cue, Cue::Activate(_)))
        );
        advance(&mut s, 0., false);
        assert!(s.signal(2));
        assert!(!s.object(3).unwrap().entered());
        assert!(!s.signal(0) && !s.signal(33));
    }
}

#[test]
fn shared_pressure_plates_and_action_edges() {
    let mut s = project(json!([
        {"id":3,"name":"A","components":{"trigger":{"channel":1,"mode":"hold"}}},
        {"id":4,"name":"B","translation":[1,0,0],"components":{"trigger":{"channel":1,"mode":"hold"}}},
        {"id":5,"name":"Lever","components":{"trigger":{"channel":2,"mode":"toggle","action":true}}}
    ])).simulation;
    advance(&mut s, 0., false);
    assert!(s.signal(1) && !s.signal(2));
    advance(&mut s, 0., true);
    assert!(s.signal(2));
    advance(&mut s, 0., true);
    assert!(s.signal(2));
    advance(&mut s, 0., false);
    advance(&mut s, 0., true);
    assert!(!s.signal(2));
    advance(&mut s, 1., false);
    assert!(s.signal(1));
    assert!(s.object(3).unwrap().exited());
    assert!(
        s.events()
            .any(|(id, cue)| id == Some(3) && matches!(cue, Cue::Leave(_)))
    );
    advance(&mut s, 2., false);
    assert!(!s.signal(1));
}

#[test]
fn objective_priority_and_stable_end_tick() {
    let mut s=project(json!([
        {"id":3,"name":"Exit","components":{"trigger":{"channel":1},"hazard":{},"objective":{"max_hits":1,"limit_ticks":1,"channel":1}}}
    ])).simulation;
    advance(&mut s, 0., false);
    assert!(s.failed() && !s.complete() && s.cues.contains(&Cue::Failed));
    for _ in 0..120 {
        advance(&mut s, 0., false);
    }
    assert_eq!((s.end_tick(), s.hits), (Some(1), 1));
    assert!(s.cues.is_empty());

    let mut s=project(json!([
        {"id":3,"name":"Exit","components":{"trigger":{"channel":1},"objective":{"limit_ticks":1,"channel":1}}}
    ])).simulation;
    advance(&mut s, 0., false);
    assert!(s.complete() && s.cues.contains(&Cue::Complete));

    let mut s = project(json!([
        {"id":3,"name":"Survive","components":{"objective":{"limit_ticks":2,"survive":true}}}
    ]))
    .simulation;
    advance(&mut s, 0., false);
    assert!(!s.ended());
    advance(&mut s, 0., false);
    assert!(s.complete());

    let mut s = project(json!([
        {"id":3,"name":"Run","components":{"objective":{"limit_ticks":1,"channel":1}}}
    ]))
    .simulation;
    advance(&mut s, 0., false);
    assert!(s.failed());
}

#[test]
fn script_signals_have_snapshot_reads_and_rollback() {
    let mut s=project(json!([
        {"id":3,"name":"Plate","components":{"trigger":{},"script":kestrel_project::Script::preset("plate").unwrap()}},
        {"id":4,"name":"Echo","components":{"script":kestrel_project::Script::from_module(include_bytes!("../../script/tests/fixtures/bridge.wasm")).unwrap()}},
        {"id":5,"name":"Fault","components":{"script":kestrel_project::Script::from_module(include_bytes!("../../script/tests/fixtures/fault.wasm")).unwrap()}}
    ])).simulation;
    advance(&mut s, 0., false);
    assert!(s.signal(1) && !s.signal(2));
    advance(&mut s, 0., true);
    assert!(s.signal(2) && !s.signal(3) && !s.signal(4));
    assert_eq!(s.object(5).unwrap().center(), glam::Vec3::ZERO);
    assert_eq!(s.faults().next().unwrap().0, 5);
    advance(&mut s, 1., false);
    assert!(s.signal(3));
    advance(&mut s, 2., false);
    assert!(!s.signal(2));
}

#[test]
fn delayed_pickup_and_labels_follow_signals() {
    let mut s=project(json!([
        {"id":3,"name":"Switch","components":{"trigger":{},"objective":{"limit_ticks":120,"max_hits":4}}},
        {"id":4,"name":"Prize","components":{"pickup":{"value":7},"receiver":{}}},
        {"id":5,"name":"Message","components":{"label":{"text":"{collected}/{total} {score} {remaining} {lives} {signal:1} {active} {custom}"}}}
    ])).simulation;
    let label = &s.labels[0].1;
    assert_eq!(label.render(&s), "0/1 0 2 4 OFF 0 {custom}");
    advance(&mut s, 0., false);
    assert_eq!(s.collected, 0);
    advance(&mut s, 0., false);
    assert_eq!(s.labels[0].1.render(&s), "1/1 7 2 4 ON 1 {custom}");
    assert!(s.complete());
}

#[test]
fn autoplay_opens_the_door_and_replay_asserts_channel_state() {
    let mut p = project(json!([
        {"id":3,"name":"Lever","translation":[-2,0,0],"components":{"trigger":{"channel":2,"action":true}}},
        {"id":4,"name":"Gate","translation":[2,0,0],"components":{"receiver":{"channel":2,"show_when_on":false},"blocker":{"radius":1.1}}},
        {"id":5,"name":"Exit","translation":[4,0,0],"components":{"trigger":{"channel":6,"requires":2},"objective":{"channel":6}}}
    ]));
    let report = p.invoke("autoplay", &json!({"record":true})).unwrap();
    assert_eq!(report["channels"], json!([2, 6]));
    assert_eq!(report["complete"], true);
    assert_eq!(p.simulation.tick, 0);
    let mut replay = report["replay"].clone();
    assert_eq!(
        p.invoke("test", &json!({"replay":replay})).unwrap()["passed"],
        true
    );
    replay["expect"]["channels"] = json!([2]);
    assert_eq!(
        p.invoke("test", &json!({"replay":replay})).unwrap()["passed"],
        false
    );
    replay["expect"]["channels"] = json!([6, 6]);
    assert!(p.invoke("test", &json!({"replay":replay})).is_err());
}

#[test]
fn invalid_gameplay_components_fail_as_a_single_draft() {
    let mut p = project(json!([{"id":3,"name":"Tool"}]));
    for (key, value) in [
        ("trigger", json!({"channel":0})),
        ("trigger", json!({"requires":33})),
        ("trigger", json!({"mode":"pulse"})),
        ("receiver", json!({"channel":40})),
        ("objective", json!({"survive":true})),
        ("label", json!({"text":"x".repeat(257)})),
        ("label", json!({"size":-1})),
    ] {
        let result=p.invoke("apply",&json!({"patch":{"base_revision":0,"ops":[
            {"op":"rename","id":3,"name":"Changed"},{"op":"set_component","id":3,"key":key,"value":value}]}}));
        assert!(result.is_err());
        assert_eq!(p.scene().node(3).unwrap().name, "Tool");
        assert_eq!(p.scene().revision(), 0);
    }
}

#[test]
fn high_speed_controller_sweeps_thin_barriers_and_slides_tangentially() {
    let mut s=project(json!([
        {"id":3,"name":"Shutter","translation":[0.5,0,0],"components":{"blocker":{"half_extents":[0.025,1]}}}
    ])).simulation;
    s.step(Controls {
        axis: Vec2::new(1., 1.),
        action: true,
        ..Default::default()
    })
    .unwrap();
    let position = s.player().unwrap().center();
    assert!(
        (position.x - 0.275).abs() < 1e-4 && position.y > 0.98,
        "{position}"
    );
    assert!(s.blockers()[0].is_box());
    let mut s = project(json!([
        {"id":3,"name":"Post","translation":[0.5,0,0],"components":{"blocker":{"radius":0.02}}}
    ]))
    .simulation;
    advance(&mut s, 2., true);
    assert!((s.player().unwrap().center().x - 0.28).abs() < 1e-4);
}
