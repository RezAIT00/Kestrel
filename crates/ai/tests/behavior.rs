use kestrel_ai::behavior::{Agent, BehaviorTree, Node, Phase, Status, Tick, TreeError};
use kestrel_ai::{Blackboard, Decision, Key, Trace};

#[derive(Debug, Copy, Clone, PartialEq)]
enum Act {
    Pass,
    Fail,
    Travel,
}

#[derive(Default)]
struct Actor {
    allowed: bool,
    calls: Vec<(Act, Phase)>,
    cancelled: Vec<Act>,
}

impl Agent<Act, bool> for Actor {
    fn test(&self, expected: &bool) -> bool {
        self.allowed == *expected
    }
    fn act(&mut self, action: &Act, phase: Phase) -> Status {
        self.calls.push((*action, phase));
        match (action, phase) {
            (Act::Fail, _) => Status::Failure,
            (Act::Travel, Phase::Start) => Status::Running,
            _ => Status::Success,
        }
    }
    fn cancel(&mut self, action: &Act) {
        self.cancelled.push(*action);
    }
}

fn routine() -> BehaviorTree<Act, bool> {
    use Node::*;
    BehaviorTree::new(Selector(vec![
        Sequence(vec![
            Condition(true),
            Action(Act::Pass),
            Action(Act::Travel),
        ]),
        Action(Act::Fail),
    ]))
    .unwrap()
}

#[test]
fn memory_selectors_resume_the_leaf_and_restart_on_completion() {
    let mut tree = routine();
    let mut actor = Actor {
        allowed: true,
        ..Default::default()
    };
    let mut log = Trace::new(64);
    let first = tree.tick(&mut actor, 1.0, 50, &mut log).unwrap();
    assert_eq!(
        first,
        Tick {
            status: Status::Running,
            steps: 7,
            budget_exhausted: false
        }
    );
    assert_eq!(tree.action(tree.active_node().unwrap()), Some(&Act::Travel));
    actor.allowed = false;
    assert_eq!(
        tree.tick(&mut actor, 0.25, 50, &mut log).unwrap().status,
        Status::Success
    );
    assert_eq!(tree.active_node(), None);
    assert_eq!(
        actor.calls,
        [
            (Act::Pass, Phase::Start),
            (Act::Travel, Phase::Start),
            (Act::Travel, Phase::Resume { dt: 0.25 })
        ]
    );
    assert_eq!(
        tree.tick(&mut actor, 1.0, 50, &mut log).unwrap().status,
        Status::Failure
    );
    assert_eq!(actor.calls.last(), Some(&(Act::Fail, Phase::Start)));
    assert!(actor.cancelled.is_empty());
}

#[test]
fn interrupt_cancels_once_and_fresh_cursors_are_independent() {
    let mut tree = routine();
    let mut a = Actor {
        allowed: true,
        ..Default::default()
    };
    let mut trace = Trace::new(2);
    assert!(!tree.interrupt(&mut a, &mut trace));
    tree.tick(&mut a, 0.0, 20, &mut trace).unwrap();
    let mut b = Actor::default();
    let mut other = tree.fresh();
    assert_eq!(other.active_node(), None);
    assert_eq!(
        other.tick(&mut b, 0.0, 20, &mut trace).unwrap().status,
        Status::Failure
    );
    assert!(tree.interrupt(&mut a, &mut trace));
    assert!(!tree.interrupt(&mut a, &mut trace));
    assert_eq!(a.cancelled, [Act::Travel]);
    assert!(matches!(
        trace.iter().last(),
        Some(Decision::Interrupted { node: 5 })
    ));
    a.allowed = false;
    assert_eq!(
        tree.tick(&mut a, 0.0, 20, &mut trace).unwrap().status,
        Status::Failure
    );
}

#[test]
fn interrupt_during_a_yield_does_not_cancel_unstarted_or_finished_work() {
    let mut tree = BehaviorTree::new(Node::Sequence(vec![Node::Action(Act::Pass)])).unwrap();
    let mut actor = Actor::default();
    let mut log = Trace::default();
    for budget in [1, 2] {
        assert!(
            tree.tick(&mut actor, 0.0, budget, &mut log)
                .unwrap()
                .budget_exhausted
        );
        assert!(tree.interrupt(&mut actor, &mut log));
    }
    assert!(actor.cancelled.is_empty());
    assert_eq!(actor.calls, [(Act::Pass, Phase::Start)]);
}

#[test]
fn one_step_slices_do_not_duplicate_leaf_side_effects() {
    use Node::*;
    let mut tree = BehaviorTree::new(Repeat {
        count: 3,
        child: Box::new(Sequence(vec![
            Invert(Box::new(Action(Act::Fail))),
            Selector(vec![Condition(true), Action(Act::Pass)]),
        ])),
    })
    .unwrap();
    let mut actor = Actor::default();
    let mut log = Trace::new(3);
    assert_eq!(
        tree.tick(&mut actor, 0.25, 0, &mut log).unwrap(),
        Tick {
            status: Status::Running,
            steps: 0,
            budget_exhausted: true
        }
    );
    assert_eq!(tree.active_node(), None);
    for _ in 0..100 {
        let report = tree.tick(&mut actor, 0.0, 1, &mut log).unwrap();
        assert_eq!(report.steps, 1);
        if !report.budget_exhausted {
            assert_eq!(report.status, Status::Success);
            assert_eq!(
                actor.calls,
                [(Act::Fail, Phase::Start), (Act::Pass, Phase::Start)].repeat(3)
            );
            assert_eq!(log.iter().len(), 3);
            assert!(log.dropped() > 0);
            assert_eq!(
                log.iter().next_back(),
                Some(&Decision::Node {
                    node: 0,
                    status: Status::Success
                })
            );
            log.clear();
            assert_eq!(log.iter().len(), 0);
            assert_eq!(log.dropped(), 0);
            return;
        }
    }
    panic!("execution starved");
}

#[test]
fn waiting_counts_only_resumes_and_invalid_time_preserves_state() {
    let mut tree =
        BehaviorTree::new(Node::Sequence(vec![Node::Wait(1.0), Node::Wait(0.5)])).unwrap();
    let mut actor = Actor::default();
    let mut log = Trace::default();
    assert_eq!(
        tree.tick(&mut actor, 5.0, 10, &mut log).unwrap().status,
        Status::Running
    );
    let active = tree.active_node();
    for dt in [f32::NAN, f32::INFINITY, -0.1] {
        assert_eq!(
            tree.tick(&mut actor, dt, 1, &mut log),
            Err(TreeError::InvalidDelta)
        );
        assert_eq!(active, tree.active_node());
        assert!(matches!(
            BehaviorTree::<Act, bool>::new(Node::Wait(dt)),
            Err(TreeError::InvalidWait { node: 0 })
        ));
    }
    tree.tick(&mut actor, 2.0, 0, &mut log).unwrap();
    assert_eq!(
        tree.tick(&mut actor, 0.5, 10, &mut log).unwrap().status,
        Status::Running
    );
    assert_eq!(active, tree.active_node());
    assert_eq!(
        tree.tick(&mut actor, 0.5, 10, &mut log).unwrap().status,
        Status::Running
    );
    assert_ne!(active, tree.active_node());
    assert_eq!(
        tree.tick(&mut actor, 0.5, 10, &mut log).unwrap().status,
        Status::Success
    );
    assert_eq!(log.iter().len(), 0);
    assert_eq!(log.dropped(), 0);
}

#[test]
fn empty_composites_and_failed_repeats_have_defined_results() {
    use Node::*;
    for (node, expected) in [
        (Sequence(vec![]), Status::Success),
        (Selector(vec![]), Status::Failure),
        (Wait(0.0), Status::Success),
        (
            Repeat {
                count: 0,
                child: Box::new(Action(Act::Fail)),
            },
            Status::Success,
        ),
        (
            Repeat {
                count: u32::MAX,
                child: Box::new(Action(Act::Fail)),
            },
            Status::Failure,
        ),
    ] {
        let mut tree = BehaviorTree::new(node).unwrap();
        let mut actor = Actor::default();
        assert_eq!(
            tree.tick(&mut actor, 1.0, 10, &mut Trace::default())
                .unwrap()
                .status,
            expected
        );
        assert!(actor.calls.len() <= 1);
    }
}

#[test]
fn deep_compilation_execution_and_drop_are_iterative() {
    let mut node = Node::Action(Act::Pass);
    for _ in 0..20_000 {
        node = Node::Invert(Box::new(node));
    }
    let mut tree = BehaviorTree::new(node).unwrap();
    let mut actor = Actor::default();
    assert_eq!(
        tree.tick(&mut actor, 0.0, 40_001, &mut Trace::default())
            .unwrap(),
        Tick {
            status: Status::Success,
            steps: 40_001,
            budget_exhausted: false
        }
    );
}

#[test]
fn board_rejects_conflicting_access_without_changing_or_removing_values() {
    const PATH: Key<Vec<u32>> = Key::new("route");
    const NAME: Key<String> = Key::new("route");
    let mut board = Blackboard::new();
    assert!(board.get(PATH).unwrap().is_none());
    assert_eq!(board.set(PATH, vec![1, 2]).unwrap(), None);
    board.get_mut(PATH).unwrap().unwrap().push(3);
    assert_eq!(
        board.set(NAME, "bad".to_owned()).unwrap_err().key,
        PATH.name()
    );
    assert!(board.get(NAME).is_err());
    assert!(board.get_mut(NAME).is_err());
    assert!(board.remove(NAME).is_err());
    assert_eq!(board.set(PATH, vec![4]).unwrap(), Some(vec![1, 2, 3]));
    assert_eq!(board.remove(PATH).unwrap(), Some(vec![4]));
    assert_eq!(board.remove(PATH).unwrap(), None);
    board.set(NAME, "ok".to_owned()).unwrap();
    board.clear();
    assert!(board.get(NAME).unwrap().is_none());
}
