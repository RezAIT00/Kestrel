use kestrel_project::*;
use serde_json::{Value, json};

fn sample(name: &str) -> Project {
    Project::from_json(SAMPLES.iter().find(|(k, _)| *k == name).unwrap().1).unwrap()
}
fn fit(p: &mut Project) -> Value {
    let tape = p.invoke("autoplay", &json!({"record":true})).unwrap()["replay"].take();
    p.invoke("learn", &json!({"replay":tape})).unwrap()
}

#[test]
fn learns_and_runs_all_objective_scenes_without_advancing_live_time() {
    for name in [
        "beacon",
        "mosslight",
        "starwake",
        "ridgeline",
        "sunstep",
        "relay",
    ] {
        let mut p = sample(name);
        let trained = fit(&mut p);
        let policy = &trained["policy"];
        let decision = p.invoke("predict", &json!({"policy":policy})).unwrap();
        assert_eq!(decision["tick"], 0);
        assert!(decision["path"].is_array());
        let r = p
            .invoke(
                "evaluate",
                &json!({"policy":policy,"record":true,"ticks":1200}),
            )
            .unwrap();
        println!(
            "{name} {} => {} / {} at {} ticks, {} hits",
            trained["training"], r["collected"], r["total"], r["tick"], r["hits"]
        );
        assert!(r["passed"] == true, "{name}: {:?}", r["faults"]);
        assert!(p.invoke("test", &json!({"replay":r["replay"]})).unwrap()["passed"] == true);
        assert_eq!(p.simulation.tick, 0);
        assert!(!p.scene().can_undo());
    }
}

#[test]
fn observations_drive_actions_and_structure_is_checked() {
    let mut p = sample("beacon");
    let result = fit(&mut p);
    let mut model = result["policy"].clone();
    let first = p.invoke("predict", &json!({"policy":model})).unwrap();
    let input = first["input"].clone();
    let mut changed = false;
    for _ in 0..100 {
        let current = p.invoke("predict", &json!({"policy":model})).unwrap();
        if current["input"] != input {
            changed = true;
            break;
        }
        p.simulation
            .step(serde_json::from_value(current["input"].clone()).unwrap())
            .unwrap();
    }
    assert!(changed);
    let mut flat = sample("starwake");
    assert!(flat.invoke("predict", &json!({"policy":model})).is_err());
    model["rules"][0]["right"] = json!(0);
    assert!(p.invoke("predict", &json!({"policy":model})).is_err());
    assert!(p.invoke("learn", &json!({"replays":[]})).is_err());
}

#[test]
fn evaluates_fixed_start_offsets_in_independent_scenes() {
    let mut different_elapsed = 0;
    for name in [
        "beacon",
        "mosslight",
        "starwake",
        "ridgeline",
        "sunstep",
        "relay",
    ] {
        let mut p = sample(name);
        let original = p.snapshot().unwrap();
        let fit = fit(&mut p);
        let policy = &fit["policy"];
        let player = p.simulation.player().unwrap().id;
        let start = p.scene().node(player).unwrap().translation;
        let mut wins = 0;
        for offset in [-0.75, -0.25, 0.25, 0.75] {
            let mut pos = start;
            pos.x += offset;
            let patch = json!({"base_revision":p.scene().revision(),"ops":[{"op":"set_transform","id":player,"translation":pos}]});
            let report = p
                .invoke(
                    "evaluate",
                    &json!({"policy":policy,"patch":patch,"ticks":900}),
                )
                .unwrap();
            assert!(report["faults"].as_array().unwrap().is_empty());
            if report["complete"] == true {
                wins += 1;
                if report["tick"] != fit["training"]["observations"] {
                    different_elapsed += 1;
                }
            }
        }
        println!("shifted start {name}: {wins} / 4");
        assert_eq!(p.snapshot().unwrap(), original);
    }
    assert!(
        different_elapsed > 0,
        "closed-loop controls should adapt their timing"
    );
}
