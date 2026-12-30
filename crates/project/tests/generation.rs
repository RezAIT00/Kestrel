use kestrel_project::{LevelSize, Pace, Project, Recipe, SAMPLES, Theme};
use serde_json::json;

#[test]
fn recognizes_generation_constraints_and_rejects_contradictions() {
    let arg = json!({"prompt":"A small, winding 3D castle with seven gems, two guards and 45 seconds","seed":99,"pickups":6});
    assert_eq!(
        Recipe::from_args(&arg).unwrap(),
        Recipe {
            theme: Theme::Ruins,
            size: LevelSize::Small,
            pace: Pace::Long,
            pickups: 6,
            enemies: 2,
            seconds: 45,
            seed: 99
        }
    );
    for invalid in [
        json!({"enemies":6}),
        json!({"pickups":0}),
        json!({"prompt":"2d oasis"}),
        json!({"prompt":"2d and 3d"}),
        json!({"prompt":"forge and garden"}),
        json!({"prompt":"garden -3 enemies"}),
        json!({"prompt":"garden −3 enemies"}),
        json!({"prompt":"ruins 2.5 gems"}),
        json!({"prompt":"ruins 1,000 patrols"}),
        json!({"prompt":"unknown naming"}),
        json!({"size":"giant"}),
        json!({"seconds":1}),
        json!({"seed":-1}),
        json!({"count":33}),
        json!({"prompt":"a garden with 32 crystals"}),
    ] {
        assert!(Recipe::from_args(&invalid).is_err(), "{invalid}");
    }
}
#[test]
fn independent_generated_games_solve_after_json_roundtrip() {
    for (i, theme) in ["garden", "forge", "ruins", "oasis"].iter().enumerate() {
        let recipe = Recipe::from_args(
            &json!({"theme":theme,"size":"small","pickups":4,"enemies":1,"seed":34+i}),
        )
        .unwrap();
        let result = recipe.generate().unwrap();
        let mut world = Project::from_json(&result["scene"].to_string()).unwrap();
        assert_eq!(result["evaluation"]["trials"].as_array().unwrap().len(), 4);
        assert_eq!(world.simulation.total, 4);
        let run = world
            .invoke("test", &json!({"replay":result["replay"]}))
            .unwrap();
        assert_eq!(run["passed"], true, "{theme}");
        assert_eq!(run["complete"], true);
        assert_eq!(run["tick"], result["evaluation"]["ticks"]);
        assert_eq!(world.simulation.tick, 0);
    }
}
#[test]
fn generation_is_repeatable_and_does_not_touch_the_session() {
    let mut p = Project::from_json(SAMPLES[0].1).unwrap();
    let original = p.snapshot().unwrap();
    let a = json!({"prompt":"small garden, three stars, no enemies","seed":105});
    let first = p.invoke("generate", &a).unwrap();
    assert_eq!(first, p.invoke("generate", &a).unwrap());
    assert_ne!(
        first["preview"]["layout"],
        p.invoke(
            "generate",
            &json!({"seed":106,"size":"small","pickups":3,"enemies":0})
        )
        .unwrap()["preview"]["layout"]
    );
    assert_eq!(original, p.snapshot().unwrap());
    assert_eq!(p.simulation.tick, 0);
}
#[test]
fn search_refuses_an_unwinnable_budget_instead_of_returning_an_unchecked_level() {
    let recipe = Recipe::from_args(
        &json!({"theme":"forge","size":"large","pickups":12,"enemies":5,"seconds":10}),
    )
    .unwrap();
    assert!(
        recipe
            .generate()
            .unwrap_err()
            .to_string()
            .contains("no candidate")
    );
}
