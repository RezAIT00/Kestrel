//! Headless workload timer. Scene loading, route generation, simulation setup
//! and stepping are deliberately measured separately.
use crate::{AnyResult, Session, data, print_value};
use kestrel_project::{Controls, HZ, MAX_REPLAY_TICKS, Replay, SAMPLES, Simulation};
use serde_json::{Value, json};
use std::{hint::black_box, time::Instant};

struct Options {
    runs: usize,
    replay: Option<Replay>,
    idle: Option<usize>,
}

pub fn command(scene: &str, args: &[&str]) -> AnyResult<()> {
    let mut runs = None;
    let mut replay = None;
    let mut idle = None;
    for flag in args.chunks(2) {
        match flag {
            ["--runs", n] if runs.is_none() => runs = Some(n.parse::<usize>()?),
            ["--idle", n] if idle.is_none() => idle = Some(n.parse::<usize>()?),
            ["--replay", file] if replay.is_none() && scene != "--all" => {
                let tape: Replay = serde_json::from_value(data(file)?)?;
                tape.validate()?;
                replay = Some(tape);
            }
            _ => {
                return Err(
                    "usage: kestrel bench SCENE|--all [--runs N] [--idle TICKS | --replay FILE]"
                        .into(),
                );
            }
        }
    }
    let runs = runs.unwrap_or(15);
    if !(1..=200).contains(&runs) || idle.is_some_and(|n| !(1..=36_000).contains(&n)) {
        return Err("expected 1..200 runs and 1..36000 idle ticks".into());
    }
    if idle.is_some() && replay.is_some() {
        return Err("choose --idle or --replay".into());
    }
    let options = Options { runs, replay, idle };
    let results = if scene == "--all" {
        SAMPLES
            .iter()
            .map(|(name, _)| sample(name, &options))
            .collect::<AnyResult<Vec<_>>>()?
    } else {
        vec![sample(scene, &options)?]
    };
    print_value(json!({
        "version":1,"hz":HZ,"runs":runs,"warmup_runs":1,
        "timing":"wall time per whole run, headless, no renderer or OS audio. Tick costs are run means.",
        "debug_assertions":cfg!(debug_assertions),"architecture":std::env::consts::ARCH,
        "os":std::env::consts::OS,"results":results
    }))
}

fn percentiles(mut ms: Vec<f64>) -> Value {
    ms.sort_unstable_by(f64::total_cmp);
    let p = |pct: usize| ms[(pct * ms.len()).div_ceil(100) - 1];
    json!({"min":ms[0],"p50":p(50),"p95":p(95),"max":ms[ms.len()-1]})
}

fn sample(name: &str, opt: &Options) -> AnyResult<Value> {
    let t = Instant::now();
    let project = Session::open(name, false)?.project;
    let load_ms = t.elapsed().as_secs_f64() * 1e3;
    let scene = project.scene();
    let sim = &project.simulation;
    let mut planning_ms = None;
    let mut inputs = Vec::new();
    let kind = if let Some(tape) = &opt.replay {
        inputs.extend(tape.inputs());
        "replay"
    } else if opt.idle.is_none()
        && sim.has_goal()
        && sim.player().is_some()
        && !sim.objective.survive
    {
        let mut pilot = project.instantiate()?;
        let plan = Instant::now();
        pilot.autoplay_with(MAX_REPLAY_TICKS, |input| inputs.push(input))?;
        planning_ms = Some(plan.elapsed().as_secs_f64() * 1e3);
        if !pilot.complete() {
            return Err(format!(
                "{name}: planner did not reach the objective. Use --idle or --replay"
            )
            .into());
        }
        "planner"
    } else {
        inputs.resize(opt.idle.unwrap_or(300), Controls::default());
        "idle"
    };
    if inputs.is_empty() {
        return Err("empty benchmark workload".into());
    }
    let mut build = Vec::with_capacity(opt.runs);
    let mut cold = Vec::with_capacity(opt.runs);
    let mut steps = Vec::with_capacity(opt.runs);
    let mut signature = None;
    for pass in 0..=opt.runs {
        let t = Instant::now();
        let unprepared = Simulation::new(black_box(scene))?;
        black_box(&unprepared);
        let prepare = t.elapsed().as_secs_f64() * 1e3;
        drop(unprepared);
        let t = Instant::now();
        let mut world = black_box(&project).instantiate()?;
        let setup = t.elapsed().as_secs_f64() * 1e3;
        let start = Instant::now();
        for &input in black_box(&inputs) {
            world.step(input)?;
        }
        black_box(&world);
        let run = start.elapsed().as_secs_f64() * 1e3;
        if let Some((id, err)) = world.faults().next() {
            return Err(format!("{name}: node {id}: {err}").into());
        }
        if let Some(tape) = &opt.replay {
            let failures = tape.expect.failures(&world);
            if !failures.is_empty() {
                return Err(failures.join(", ").into());
            }
        }
        let result = json!({"tick":world.tick,"complete":world.complete(),"failed":world.failed(),
            "score":world.score,"hits":world.hits,"collected":world.collected,
            "channels":world.channels().collect::<Vec<_>>(),"player":world.player().map(|p|p.center())});
        if pass == 0 {
            signature = Some(result);
        } else {
            if signature.as_ref() != Some(&result) {
                return Err(format!("{name}: outcome changed on run {pass}").into());
            }
            cold.push(prepare);
            build.push(setup);
            steps.push(run);
        }
    }
    let tick = steps
        .iter()
        .map(|v| 1000. * v / (inputs.len() as f64))
        .collect();
    Ok(
        json!({"name":scene.name(),"nodes":scene.len(),"workload":kind,"ticks":inputs.len(),"initial_load_ms":load_ms,
       "plan_and_drive_ms":planning_ms,"unprepared_setup_ms":percentiles(cold),"setup_ms":percentiles(build),"simulation_ms":percentiles(steps),
       "mean_tick_us":percentiles(tick),"outcome":signature}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_rank_reports_complete_batches() {
        let a = percentiles((1..=20).rev().map(f64::from).collect());
        assert_eq!(a["p50"], 10.0);
        assert_eq!(a["p95"], 19.0);
        assert_eq!(percentiles(vec![0.1])["p95"], 0.1);
    }
}
