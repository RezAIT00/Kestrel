//! A ranger spots a stranded hiker, approaches and lights a rescue beacon.
//! Run with `cargo run -p kestrel-ai --example npc`. No network or wall clock.

use glam::Vec3;
use kestrel_ai::{
    Blackboard, Key, Trace,
    behavior::{Agent, BehaviorTree, Node, Phase, Status},
    goap::{Action, Pattern, Search, SearchStatus},
    llm::{Adapter, Limits, Offer, Reading},
    perception::{Memory, Sense, Stimulus, Vision},
    utility::{Candidate, Curve, select},
};

const DESTINATION: Key<Vec3> = Key::new("last_known_position");

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Patrol,
    Rescue,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Walk,
    LightBeacon,
}

#[derive(Default)]
struct Ranger {
    board: Blackboard,
    position: Vec3,
    beacon_lit: bool,
}

impl Agent<Step, Key<Vec3>> for Ranger {
    fn test(&self, key: &Key<Vec3>) -> bool {
        self.board.get(*key).is_ok_and(|value| value.is_some())
    }

    fn act(&mut self, action: &Step, phase: Phase) -> Status {
        let Ok(Some(&goal)) = self.board.get(DESTINATION) else {
            return Status::Failure;
        };
        match action {
            Step::Walk => {
                if let Phase::Resume { dt } = phase {
                    self.position = self.position.move_towards(goal, 2.0 * dt);
                }
                if self.position.distance(goal) < 0.01 {
                    Status::Success
                } else {
                    Status::Running
                }
            }
            Step::LightBeacon if self.position.distance(goal) < 0.01 => {
                self.beacon_lit = true;
                Status::Success
            }
            Step::LightBeacon => Status::Failure,
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut trace = Trace::new(64);
    let mut ranger = Ranger::default();
    let mut memory = Memory::new(8);
    let vision = Vision::new(Vec3::NEG_Z, 12.0, std::f32::consts::FRAC_PI_2)?;
    let hiker = Vec3::new(0.0, 0.0, -3.0);
    if vision.sees(ranger.position, hiker, |_, _| true) {
        memory.observe(
            Stimulus {
                entity: 7,
                position: hiker,
                sense: Sense::Sight,
                strength: 1.0,
                lifetime: 10.0,
            },
            &mut trace,
        )?;
    }
    let contact = memory.strongest().ok_or("no contact to investigate")?;
    let entity = contact.last.entity;
    let confidence = contact.confidence();
    ranger.board.set(DESTINATION, contact.last.position)?;

    let options = [
        Candidate {
            weight: 0.3,
            terms: &[],
        },
        Candidate {
            weight: 1.0,
            terms: &[(confidence, Curve::SmoothStep)],
        },
    ];
    let local = select(&options, None, 0.0, &mut trace)?.ok_or("no eligible jobs")?;
    let fallback = [Job::Patrol, Job::Rescue][local.index];

    // A real transport would use request.json and route the reply asynchronously.
    // This simulated out-of-range choice is rejected, leaving local AI in control.
    let mut adapter = Adapter::new(Limits::default())?;
    let request = adapter.issue(
        0,
        &[("confidence", Reading::Number(confidence))],
        vec![
            Offer {
                name: "patrol",
                target: None,
                action: Job::Patrol,
            },
            Offer {
                name: "rescue",
                target: Some(entity),
                action: Job::Rescue,
            },
        ],
        &mut trace,
    )?;
    let job = adapter
        .resolve(
            1,
            request.id,
            b"[1,99]",
            |job| *job == Job::Patrol || memory.get(entity).is_some(),
            &mut trace,
        )
        .unwrap_or(fallback);
    println!("Selected {job:?}");
    if job == Job::Patrol {
        return Ok(());
    }

    const NEAR: u64 = 1;
    const LIT: u64 = 2;
    let domain = [
        Action {
            name: "walk",
            preconditions: Pattern::default(),
            effects: Pattern::new(NEAR, NEAR),
            cost: 2,
        },
        Action {
            name: "light",
            preconditions: Pattern::new(NEAR, NEAR),
            effects: Pattern::new(LIT, LIT),
            cost: 1,
        },
    ];
    let mut search = Search::new(0, Pattern::new(LIT, LIT), &domain, 8);
    while search.advance(2, &mut trace) == SearchStatus::Searching {}
    let plan = search.plan().ok_or("could not plan rescue")?;
    let steps = [Step::Walk, Step::LightBeacon];
    let mut nodes = vec![Node::Condition(DESTINATION)];
    nodes.extend(plan.actions.iter().map(|&i| Node::Action(steps[i])));
    let mut behavior = BehaviorTree::new(Node::Sequence(nodes))?;

    for _ in 0..40 {
        memory.advance(0.25, &mut trace)?;
        if memory.get(entity).is_none() {
            behavior.interrupt(&mut ranger, &mut trace);
            break;
        }
        let tick = behavior.tick(&mut ranger, 0.25, 4, &mut trace)?;
        if tick.status != Status::Running {
            break;
        }
    }
    for event in trace.iter() {
        println!("{event:?}");
    }
    assert!(ranger.beacon_lit);
    println!("Beacon lit at {} m", ranger.position);
    Ok(())
}
