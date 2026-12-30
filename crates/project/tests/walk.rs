use glam::{Vec2, Vec3, vec2};
use kestrel_project::{Controls, Project, Recorder, Replay};
use serde_json::{Value, json};

fn room(extra: Vec<Value>, settings: Value) -> Value {
    let mut scene = json!({"version":1,"name":"Walk lab","nodes":[
        {"id":1,"name":"Sky","components":{"world":{"gravity":22}}},
        {"id":2,"name":"Floor","translation":[0,-0.25,0],"scale":[18,0.5,18],"components":{"body":{"kind":"fixed"}}},
        {"id":3,"name":"Player","components":{"player":{"movement":"walk","jump_speed":8,"radius":0.32}}}
    ]});
    scene["nodes"].as_array_mut().unwrap().extend(extra);
    scene["nodes"][2]["components"]["player"]
        .as_object_mut()
        .unwrap()
        .extend(settings.as_object().unwrap().clone());
    scene
}
fn start(scene: Value) -> Project {
    Project::from_json(&scene.to_string()).unwrap()
}
#[test]
fn walk_jump_look_and_regression_checks_survive_roundtrip() {
    let mut game = start(room(vec![], json!({})));
    let mut record = Recorder::default();
    let sim = &mut game.simulation;
    assert!(sim.walk.unwrap().grounded);
    let mut apex = 0f32;
    for i in 0..90 {
        let input = Controls {
            axis: Vec2::X,
            look: if i < 10 { vec2(9., -2.) } else { Vec2::ZERO },
            jump: i < 20,
            ..Default::default()
        };
        record.record(input);
        sim.step(input).unwrap();
        apex = apex.max(sim.player().unwrap().center().y);
    }
    assert!(apex > 1.3 && apex < 1.5);
    assert!(sim.walk.unwrap().grounded && sim.player().unwrap().center().x > 5.4);
    assert!(sim.walk_camera().unwrap().forward.x > 0.93);
    let tape = record.finish(game.scene(), &game.simulation).unwrap();
    let mut tape: Replay = serde_json::from_str(&serde_json::to_string(&tape).unwrap()).unwrap();
    assert_eq!(tape.actions.len(), 3);
    assert_eq!(game.test(&tape).unwrap()["passed"], true);
    tape.actions[0].input.look.x = 0.;
    assert_eq!(game.test(&tape).unwrap()["passed"], false);
    tape.actions[0].input.look = Vec2::NAN;
    assert!(tape.validate().is_err());
    let before = game.simulation.tick;
    assert!(game.simulation.step(tape.actions[0].input).is_err());
    assert_eq!(before, game.simulation.tick);
}
#[test]
fn capsule_span_separates_overhead_pickups_triggers_and_hazards() {
    let mut sim=start(room(vec![
        json!({"id":5,"name":"Upper floor","translation":[0,3,0],"components":{
            "trigger":{"channel":1,"radius":0.22},"pickup":{"radius":0.22},"hazard":{"radius":0.3}}})
    ],json!({}))).simulation;
    sim.step(Controls::default()).unwrap();
    assert!(!sim.signal(1) && sim.collected == 0 && sim.hits == 0);
    for _ in 0..25 {
        sim.step(Controls {
            jump: true,
            ..Default::default()
        })
        .unwrap();
    }
    assert!(
        sim.signal(1) && sim.collected == 1 && sim.hits > 0,
        "{} {} {}",
        sim.signal(1),
        sim.collected,
        sim.hits
    );
}
#[test]
fn trailing_camera_retracts_before_nearby_geometry_and_ignores_sensors() {
    let mut sim=start(room(vec![
        json!({"id":5,"name":"Wall","translation":[0,1,2],"scale":[10,4,0.2],"components":{"body":{"kind":"fixed"}}}),
        json!({"id":6,"name":"Water","translation":[0,1,1],"scale":[10,4,0.2],"components":{"body":{"kind":"fixed","sensor":true}}})
    ],json!({"view_distance":4.}))).simulation;
    let view = sim.walk_camera().unwrap();
    assert!(view.eye.z > 1.7 && view.eye.z < 1.88 && !view.first_person);
    sim.step(Controls {
        look: vec2(180., 0.),
        ..Default::default()
    })
    .unwrap();
    assert!(sim.walk_camera().unwrap().eye.z < -3.95);
    for _ in 0..60 {
        sim.step(Controls {
            axis: Vec2::Y,
            ..Default::default()
        })
        .unwrap();
    }
    assert!((sim.player().unwrap().center().z - 1.58).abs() < 0.003);
}
#[test]
fn fall_respawns_at_spawn_and_counts_once_against_lives() {
    let mut data = room(vec![], json!({"respawn_y":-1.}));
    data["nodes"][1]["scale"] = json!([1, 0.5, 2]);
    data["nodes"][0]["components"]["objective"] =
        json!({"max_hits":1,"limit_ticks":1800,"survive":true});
    let mut sim = start(data).simulation;
    for _ in 0..80 {
        sim.step(Controls {
            axis: Vec2::X,
            ..Default::default()
        })
        .unwrap();
        if sim.hits > 0 {
            break;
        }
    }
    assert_eq!(sim.hits, 1);
    assert!(sim.failed());
    assert!(sim.player().unwrap().center().distance(Vec3::ZERO) < 0.01);
}
#[test]
fn bad_settings_and_initial_intersections_fail_at_load() {
    for p in [
        json!({"height":0.2}),
        json!({"view_fov":180}),
        json!({"max_slope":90}),
        json!({"eye_height":2}),
        json!({"respawn_y":0}),
    ] {
        assert!(Project::from_json(&room(vec![], p).to_string()).is_err());
    }
    let value = room(
        vec![
            json!({"id":5,"name":"Wall","translation":[0,1,0],"components":{"body":{"kind":"fixed"}}}),
        ],
        json!({}),
    );
    assert!(Project::from_json(&value.to_string()).is_err());
}

#[test]
fn automatic_route_rounds_a_real_wall_and_climbs_three_stairs() {
    let mut data = room(
        vec![
            json!({"id":4,"name":"Divider","translation":[0,1.2,0],"scale":[6,2.4,0.25],"components":{"body":{"kind":"fixed"}}}),
            json!({"id":5,"name":"Core","translation":[0,1.4,-5],"components":{"pickup":{"radius":0.36}}}),
        ],
        json!({"bounds":[-8,-8,8,8]}),
    );
    data["nodes"][2]["translation"] = json!([0, 0, 4]);
    for i in 0..3 {
        let h = 0.12 * (i + 1) as f32;
        data["nodes"].as_array_mut().unwrap().push(
            json!({"id":10+i,"name":"Riser","translation":[0,h,-3.-i as f32],
            "scale":[6,h*2.,1],"components":{"body":{"kind":"fixed"}}}),
        );
    }
    let mut game = start(data);
    let route = game.simulation.route().unwrap();
    assert!(route.iter().any(|p| p.x.abs() > 3.3), "{route:?}");
    let mut tape = Recorder::default();
    game.simulation
        .autoplay_with(600, |c| {
            tape.record(c);
        })
        .unwrap();
    assert!(game.simulation.complete());
    assert!(game.simulation.player().unwrap().center().y > 0.46);
    let replay = tape.finish(game.scene(), &game.simulation).unwrap();
    assert_eq!(game.test(&replay).unwrap()["passed"], true);
}
