# kestrel-ai

Headless NPC decisions with explicit simulation time. Uses workspace `glam` and
`serde_json`. No service, network client, OS timer, ECS or rendering dependency.

Run `cargo run -p kestrel-ai --example npc` to see a ranger spot a hiker, reject
an invalid model reply, choose a rescue locally, plan the steps and execute
them over multiple frames. The example prints the decision trace.

```rust
use kestrel_ai::{Blackboard, Key, Trace};
use kestrel_ai::behavior::{Agent, BehaviorTree, Node, Phase, Status};

const ALERT: Key<bool> = Key::new("alert");
struct Guard(Blackboard);
enum Task { Inspect }

impl Agent<Task, Key<bool>> for Guard {
    fn test(&self, key: &Key<bool>) -> bool {
        self.0.get(*key).ok().flatten() == Some(&true)
    }
    fn act(&mut self, action: &Task, phase: Phase) -> Status {
        match (action, phase) {
            (Task::Inspect, Phase::Start) => Status::Running,
            (Task::Inspect, Phase::Resume { .. }) => Status::Success,
        }
    }
}

let mut guard = Guard(Blackboard::new());
guard.0.set(ALERT, true)?;
let mut tree = BehaviorTree::new(Node::Sequence(vec![
    Node::Condition(ALERT), Node::Action(Task::Inspect),
]))?;
let mut trace = Trace::new(32);
let tick = tree.tick(&mut guard, 0.016, 8, &mut trace)?;
assert_eq!(tick.status, Status::Running);
assert_eq!(tree.tick(&mut guard, 0.016, 8, &mut trace)?.status, Status::Success);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Runtime rules

- **Behavior trees** compile once into flat immutable instructions. Use
  `fresh()` to share instructions with another agent. A node visit or a return
  to a parent costs one step. A budget yield retains all progress. A running
  leaf ends the tick. Supply elapsed seconds on its next poll. Actions and waits
  start at zero elapsed time. Budgeting cannot preempt a host callback.
  Memory selectors and sequences keep their branch. Call `interrupt` when
  priorities change or before dropping an agent that needs cancellation.
- **Blackboards** hold `Send + Sync + 'static` values under typed static names.
  Missing slots return `Ok(None)`. A conflicting type is an error until removal.
- **Utility** multiplies normalized response curves and a nonnegative weight.
  Zero vetoes a choice. Ties favor input order, with optional incumbent margin.
- **GOAP** uses 64 Boolean facts. `Pattern::new(mask, values)` tests or replaces
  only masked bits. `Search::advance` spends one step per frontier pop or action
  test. Nonnegative integer costs give a minimum-cost plan when found. Limit
  distinct states to bound memory. `StateLimit` means inconclusive. Replan
  after relevant world changes. Recheck preconditions before executing actions.
- **Perception** uses meters and a full 3D cone angle in radians. The host
  supplies occlusion. Hearing uses a radius. Memory retains the latest stimulus
  per entity with linear decay. Advance it in seconds. Strongest-contact queries
  and eviction scan the bounded set, preferring lower IDs on ties.
- **Inspection** uses `Trace::new(n)` for a rolling log or `Trace::default()` to
  disable recording. Read oldest first with `iter()`. Node IDs use breadth-first
  order starting at zero. Action and candidate IDs index their input lists.

## Optional external model boundary

`llm::Adapter<A>` issues JSON from explicit numeric, vector and Boolean readings
and a list of local actions. Keep one adapter per session. The host handles
transport, session routing, timeouts and any provider token or cost budgets.
No credentials belong in observations. Names must match
`[A-Za-z][A-Za-z0-9_]{0,31}`. Up to 64 readings and 1–32 choices are accepted.
Each choice is a unique name and optional target pair.

```json
{"id":1,"observations":{"visible":true},"choices":[["wait",null],["inspect",7]]}
```

The only reply format is `[request_id, zero_based_choice]`, for example `[1,1]`.
Pass the original local ID separately to `resolve`, and check current legality
in its callback. The adapter returns the original bound action. A matching
request is single-use even on malformed replies. Replays cannot consume a
different pending request. Use local AI on rejection or timeout.

Defaults allow one pending request, four successful issues per rolling 60
simulation ticks, a 30-tick expiry, 4096 request bytes and 128 reply bytes.
Supply monotonic ticks. Enforce the reply cap while receiving data as well.
Traces record IDs, byte counts, choices and rejection reasons without raw bodies.
