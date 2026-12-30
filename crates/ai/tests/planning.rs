use kestrel_ai::goap::{Action, Pattern, Search, SearchStatus, Stats};
use kestrel_ai::{Decision, Trace};

const ANY: Pattern = Pattern::new(0, 0);

fn action(preconditions: Pattern, effects: Pattern, cost: u32) -> Action {
    Action {
        name: "step",
        preconditions,
        effects,
        cost,
    }
}

#[test]
fn improves_a_discovered_path_and_resumes_within_an_expansion() {
    let goal = Pattern::new(3, 2);
    let actions = [
        action(ANY, goal, 8),
        action(ANY, Pattern::new(1, 1), 1),
        action(Pattern::new(1, 1), goal, 2),
        action(ANY, ANY, 0),
    ];
    let mut search = Search::new(0, goal, &actions, 3);
    let mut trace = Trace::new(64);
    assert_eq!(search.advance(0, &mut trace), SearchStatus::Searching);
    assert_eq!(
        search.stats(),
        Stats {
            discovered: 1,
            expanded: 0,
            tested: 0
        }
    );
    assert_eq!(search.advance(2, &mut trace), SearchStatus::Searching);
    assert_eq!(
        search.stats(),
        Stats {
            discovered: 2,
            expanded: 1,
            tested: 1
        }
    );
    assert!(search.plan().is_none());
    for _ in 0..12 {
        if search.advance(1, &mut trace) == SearchStatus::Found {
            break;
        }
    }
    let plan = search.plan().unwrap();
    assert_eq!(plan.cost, 3);
    assert_eq!(plan.actions, [1, 2]);
    assert_eq!(plan.final_state, 2);
    let finished = search.stats();
    assert_eq!(
        finished,
        Stats {
            discovered: 3,
            expanded: 3,
            tested: 8
        }
    );
    assert_eq!(search.advance(100, &mut trace), SearchStatus::Found);
    assert_eq!(search.stats(), finished);
    assert!(trace.iter().any(|d| matches!(
        d,
        Decision::Relaxed {
            action: 2,
            state: 2,
            cost: 3
        }
    )));
}

#[test]
fn distinguishes_inconclusive_unreachable_and_already_satisfied() {
    let bit = Pattern::new(1, 1);
    let actions = [action(ANY, bit, 0), action(ANY, Pattern::new(1, 0), 0)];
    let mut trace = Trace::default();
    let mut limited = Search::new(0, bit, &actions, 1);
    assert_eq!(limited.advance(10, &mut trace), SearchStatus::StateLimit);
    assert_eq!(limited.stats().discovered, 1);
    assert!(limited.plan().is_none());
    assert_eq!(
        Search::new(0, ANY, &[], 0).status(),
        SearchStatus::StateLimit
    );
    let mut impossible = Search::new(0, Pattern::new(2, 2), &actions, 2);
    assert_eq!(
        impossible.advance(10, &mut trace),
        SearchStatus::Unreachable
    );
    assert_eq!(impossible.stats().expanded, 2);
    assert_eq!(
        Search::new(0, bit, &[], 1).advance(1, &mut trace),
        SearchStatus::Unreachable
    );
    let mut done = Search::new(1, bit, &[], 1);
    assert_eq!(done.advance(1, &mut trace), SearchStatus::Found);
    assert!(done.plan().unwrap().actions.is_empty());
    assert_eq!(done.plan().unwrap().cost, 0);
}

#[test]
fn negative_preconditions_preserve_unmasked_bits_and_large_costs() {
    let high = 1 << 63;
    let goal = Pattern::new(high | 1, high);
    let actions = [
        action(Pattern::new(1, 0), Pattern::new(1, u64::MAX), u32::MAX),
        action(Pattern::new(1, 1), goal, u32::MAX),
    ];
    assert_eq!(actions[0].transition(1), None);
    assert_eq!(actions[0].transition(8), Some(9));
    let mut search = Search::new(8, goal, &actions, 4);
    assert_eq!(
        search.advance(100, &mut Trace::default()),
        SearchStatus::Found
    );
    let plan = search.plan().unwrap();
    assert_eq!(plan.cost, 2 * u64::from(u32::MAX));
    assert_eq!(plan.final_state, high | 8);
}

#[test]
fn equal_cost_ties_follow_discovery_order_not_bit_pattern() {
    let goal = Pattern::new(4, 4);
    let actions = [action(ANY, Pattern::new(7, 7), 1), action(ANY, goal, 1)];
    for _ in 0..8 {
        let mut search = Search::new(0, goal, &actions, 3);
        assert_eq!(
            search.advance(4, &mut Trace::default()),
            SearchStatus::Found
        );
        assert_eq!(search.plan().unwrap().actions, [0]);
    }
}

// Compare with exhaustive relaxation over all eight states, independently of
// search ordering. Includes self-loops, zero costs, and partial goals.
#[test]
fn sliced_search_matches_exhaustive_small_domains() {
    let mut seed = 41_u64;
    let mut draw = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed >> 61
    };
    for _ in 0..256 {
        let start = draw();
        let goal = Pattern::new(draw(), draw());
        let actions: Vec<_> = (0..7)
            .map(|_| {
                action(
                    Pattern::new(draw(), draw()),
                    Pattern::new(draw(), draw()),
                    draw() as u32,
                )
            })
            .collect();
        let mut dist = [u64::MAX; 8];
        dist[start as usize] = 0;
        for _ in 0..7 {
            for s in 0..8 {
                for act in &actions {
                    if let Some(to) = act.transition(s as u64) {
                        let alt = dist[s].saturating_add(u64::from(act.cost));
                        dist[to as usize] = dist[to as usize].min(alt);
                    }
                }
            }
        }
        let expected = dist
            .iter()
            .enumerate()
            .filter(|(state, _)| goal.matches(*state as u64))
            .map(|(_, cost)| *cost)
            .min()
            .unwrap();
        let mut search = Search::new(start, goal, &actions, 8);
        for _ in 0..64 {
            if search.advance(1, &mut Trace::default()) != SearchStatus::Searching {
                break;
            }
        }
        if expected == u64::MAX {
            assert_eq!(search.status(), SearchStatus::Unreachable);
        } else {
            let plan = search.plan().unwrap();
            assert_eq!(plan.cost, expected);
            let mut state = start;
            let mut cost = 0;
            for index in plan.actions {
                state = actions[index].transition(state).unwrap();
                cost += u64::from(actions[index].cost);
            }
            assert!(goal.matches(state));
            assert_eq!(plan.final_state, state);
            assert_eq!(cost, expected);
        }
    }
}
