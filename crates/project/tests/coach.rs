use kestrel_project::{Coach, Controller, Controls, Project, SAMPLES};
use serde_json::{Value, json};

fn sample(name: &str) -> Project {
    Project::from_json(SAMPLES.iter().find(|x| x.0 == name).unwrap().1).unwrap()
}

#[test]
fn shifted_demonstrations_use_distinct_validation_positions_and_leave_play_untouched() {
    let mut p = sample("starwake");
    p.simulation
        .step(Controls {
            axis: [0.5, 0.].into(),
            ..Default::default()
        })
        .unwrap();
    let before = p.observe();
    let scene = p.snapshot().unwrap();
    let result = p.invoke("coach", &json!({"ticks":900})).unwrap();
    let candidates = result["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0]["training"]["demonstrations"], 1);
    assert!(
        candidates[1]["training"]["demonstrations"]
            .as_u64()
            .unwrap()
            > 1
    );
    let mut selected = None;
    for model in candidates {
        let trials = model["trials"].as_array().unwrap();
        assert_eq!(trials.len(), 5);
        assert_eq!(trials[0]["offset"], json!([0.0, 0.0]));
        for row in &trials[1..] {
            assert!(
                !result["training_offsets"]
                    .as_array()
                    .unwrap()
                    .contains(&row["offset"])
            );
        }
        if model["name"] == result["selected"] {
            selected = Some(model);
        }
    }
    let winner = selected.unwrap();
    assert_eq!(winner["trials"][0]["passed"], true);
    assert!(winner["passed"].as_u64() >= candidates[0]["passed"].as_u64());
    println!(
        "Starwake original {:?}/5, multiple {:?}/5, selected {}",
        candidates[0]["passed"], candidates[1]["passed"], result["selected"]
    );
    assert_eq!(result["training"], winner["training"]);
    let loaded =
        Controller::load(serde_json::from_value(result["policy"].clone()).unwrap()).unwrap();
    assert!(loaded.evaluate(p.scene(), 900, false).unwrap()["passed"] == true);
    assert_eq!(p.observe(), before);
    assert_eq!(p.snapshot().unwrap(), scene);
    assert!(!p.scene().can_undo());
}

#[test]
fn invalid_offsets_are_reported_and_a_working_original_is_kept() {
    let p = Project::from_json(
        &json!({"version":1,"name":"Narrow","nodes":[
            {"id":1,"name":"Start","components":{"player":{"bounds":[-0.2,-5,0.2,5]}}},
            {"id":2,"name":"Goal","translation":[0,0,2],"components":{"pickup":{}}}
        ]})
        .to_string(),
    )
    .unwrap();
    let report = p.coach(Coach::default()).unwrap();
    assert_eq!(report["skipped"].as_array().unwrap().len(), 2);
    assert_eq!(report["selected"], "original");
    assert_eq!(report["candidates"][0]["valid"], 1);
    assert_eq!(report["passed"], true);
    assert_eq!(report["training_offsets"].as_array().unwrap().len(), 1);
}

#[test]
fn reject_bad_settings_and_unsolved_baselines() {
    let mut p = sample("beacon");
    for config in [
        json!({"radius":0}),
        json!({"ticks":3601}),
        json!({"axis":[0,0]}),
        json!({"depth":25}),
        json!({"ticks":1}),
        json!({"direction":[1,0]}),
    ] {
        assert!(p.invoke("coach", &config).is_err(), "{config}");
    }
    let mut sandbox = sample("yard");
    assert!(
        sandbox
            .invoke("coach", &Value::Object(Default::default()))
            .is_err()
    );
}
