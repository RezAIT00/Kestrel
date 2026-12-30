use glam::vec2;
use kestrel_project::{Controls, Project, Replay, Simulation};
use serde_json::json;

fn level(rows: &[&str], x: f32, y: f32, speed: f32) -> Simulation {
    let scene = json!({"version":1,"name":"Jump lab","nodes":[
        {"id":1,"name":"World","components":{"world":{"mode":"2d","gravity":30}}},
        {"id":2,"name":"Map","components":{"tiles":{"rows":rows}}},
        {"id":3,"name":"Kite","translation":[x,y,0],"components":{"player":{
            "movement":"platform","speed":speed,"radius":0.3,"jump_speed":11,
            "acceleration":5000.,"bounds":[0,-20,50,20]}}}
    ]});
    Project::from_json(&scene.to_string()).unwrap().simulation
}
fn input(x: f32, jump: bool) -> Controls {
    Controls {
        axis: vec2(x, 0.),
        action: jump,
        ..Default::default()
    }
}

#[test]
fn sweep_does_not_tunnel_through_tiles_even_at_extreme_speed() {
    let mut sim = level(&["...s..", "...s..", "...s..", "ssssss"], 0.5, 2.61, 1000.);
    for _ in 0..20 {
        sim.step(input(1., false)).unwrap();
    }
    let p = sim.player().unwrap().center();
    assert!(p.truncate().abs_diff_eq(vec2(2.7, 2.61), 0.001), "{p:?}");
    let state = sim.platform.unwrap();
    assert!(state.grounded);
    assert_eq!(state.velocity, glam::Vec2::ZERO);
}

#[test]
fn short_hop_coyote_jump_and_buffered_landing() {
    let apex = |hold: u64| {
        let mut sim = level(&["....", "....", "....", "ssss"], 1., 2.61, 6.);
        let mut min_y = f32::MAX;
        for _ in 0..80 {
            sim.step(input(0., sim.tick < hold)).unwrap();
            min_y = min_y.min(sim.player().unwrap().center().y);
        }
        assert!(sim.platform.unwrap().grounded);
        min_y
    };
    assert!(apex(80) + 1. < apex(2));
    let mut sim = level(&["....", "....", "....", "ss.."], 2.27, 2.61, 6.);
    for _ in 0..3 {
        sim.step(input(1., false)).unwrap();
    }
    assert!(!sim.platform.unwrap().grounded);
    sim.step(input(1., true)).unwrap();
    assert!(sim.platform.unwrap().velocity.y < -10.);
    for _ in 0..10 {
        sim.step(input(0., false)).unwrap();
    }
    let vy = sim.platform.unwrap().velocity.y;
    sim.step(input(0., true)).unwrap();
    assert!(
        sim.platform.unwrap().velocity.y > vy,
        "a second jump midair must not reset velocity"
    );

    let mut sim = level(&["....", "....", "....", "ssss"], 1., 2.43, 6.);
    for _ in 0..3 {
        sim.step(input(0., false)).unwrap();
    }
    assert!(!sim.platform.unwrap().grounded);
    for _ in 0..5 {
        sim.step(input(0., true)).unwrap();
    }
    assert!(sim.platform.unwrap().velocity.y < -9.);
}

#[test]
fn platform_plan_hits_every_target_in_the_real_simulation() {
    let mut p = Project::from_json(include_str!("../../../samples/sunstep.kestrel.json")).unwrap();
    let result = p.invoke("autoplay", &json!({"record":true})).unwrap();
    assert_eq!(result["score"], 100);
    let tape: Replay = serde_json::from_value(result["replay"].clone()).unwrap();
    assert_eq!(p.test(&tape).unwrap()["passed"], true);
    assert!(tape.inputs().any(|c| c.action));
    assert!(p.simulation.route().is_err());
    assert_eq!(p.simulation.tick, 0);
}
