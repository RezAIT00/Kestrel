use kestrel_nav::{Cell, FlowField, Grid, GridEdit, GridSearch, Movement, NavError, Vec2};

fn c(x: u32, y: u32) -> Cell {
    Cell::new(x, y)
}

#[test]
fn elevation_detours_are_shared_by_routes_smoothing_and_flow() {
    let mut g = Grid::new(5, 3).unwrap();
    let (a, b) = (c(0, 0), c(4, 0));
    let mut flow = FlowField::build(&g, b).unwrap();
    let h = [0., 0., 3., 3., 3., 0., 0., 3., 3., 3., 0., 1., 2., 3., 3.];
    g.set_heights(&h, 1.).unwrap();
    assert!(!flow.is_current(&g));
    assert!(!g.line_of_sight(a, b) && !g.line_of_sight(b, a));
    let path = g.find_path(a, b).unwrap();
    flow.refresh(&g).unwrap();
    assert_eq!(flow.cost(a), Some(path.cost));
    assert!(path.cells().contains(&c(2, 2)));
    assert!(path.smoothed(&g).unwrap().len() >= 3);
    let rev = g.revision();
    g.set_heights(&h, 1.).unwrap();
    assert!(g.set_heights(&[0.], 0.).is_err());
    assert!(g.set_heights(&[f32::NAN; 15], 0.).is_err());
    assert_eq!(g.revision(), rev);
    g.set_heights(&h, 0.9).unwrap();
    assert!(matches!(g.find_path(a, b), Err(NavError::Unreachable)));
    g.clear_heights();
    assert!(g.line_of_sight(a, b));
}

#[test]
fn corners_cannot_skip_a_height_change_or_cut_a_ledge() {
    let mut g = Grid::new(2, 2).unwrap();
    for heights in [[0., 1., 1., 2.], [0., -1., 0., 1.], [1., 0., -1., 0.]] {
        g.set_heights(&heights, 1.).unwrap();
        let (a, b) = (c(0, 0), c(1, 1));
        for (a, b) in [(a, b), (b, a)] {
            let path = g.find_path(a, b).unwrap();
            assert_eq!(path.cells().len(), 3);
            assert!(!g.line_of_sight(a, b));
            assert_eq!(path.smoothed(&g).unwrap().len(), 3);
        }
    }
}

#[test]
fn bounds_coordinates_and_trivial_routes() {
    for (x, y) in [(0, 2), (2, 0), (u32::MAX, 2), (1, u32::MAX)] {
        assert_eq!(Grid::new(x, y).unwrap_err(), NavError::InvalidSize);
    }
    let mut g = Grid::new(2, 3).unwrap();
    assert_eq!(g.cell_at(Vec2::new(1.999, 2.999)), Some(c(1, 2)));
    assert_eq!(g.center(c(1, 2)), Some(Vec2::new(1.5, 2.5)));
    for p in [
        Vec2::NAN,
        Vec2::INFINITY,
        Vec2::new(-0.1, 1.),
        Vec2::new(2., 0.),
    ] {
        assert_eq!(g.cell_at(p), None);
    }
    let a = c(1, 1);
    let p = g.find_path(a, a).unwrap();
    assert_eq!(p.cells(), &[a]);
    assert_eq!(p.smoothed(&g).unwrap(), [a]);
    assert_eq!((p.cost, p.visited), (0, 1));
    assert_eq!(
        g.find_path(a, c(2, 2)).unwrap_err(),
        NavError::OutOfBounds(c(2, 2))
    );
    g.set_blocked(a, true).unwrap();
    assert_eq!(g.find_path(a, a).unwrap_err(), NavError::Blocked(a));
    assert!(!g.line_of_sight(a, a));
    assert!(!g.line_of_sight(c(0, 0), Cell::MAX));
}

#[test]
fn corner_grazing_is_never_a_shortcut() {
    let mut g = Grid::new(5, 5).unwrap();
    let start = c(0, 0);
    g.set_blocked(c(1, 0), true).unwrap();
    let p = g.find_path(start, c(1, 1)).unwrap();
    assert_eq!(p.cost, 2000);
    assert_eq!(p.smoothed(&g).unwrap(), [start, c(0, 1), c(1, 1)]);
    assert!(!g.line_of_sight(start, c(4, 4)));
    assert!(!g.line_of_sight(c(4, 4), start));
    g.set_blocked(c(0, 1), true).unwrap();
    assert_eq!(
        g.find_path(start, c(1, 1)).unwrap_err(),
        NavError::Unreachable
    );
    let field = FlowField::build(&g, c(1, 1)).unwrap();
    assert_eq!(field.cost(start), None);
    assert_eq!(field.direction(start), None);
    assert_eq!(field.next_cell(c(1, 0)), None);
}

#[test]
fn supercover_tests_both_cells_at_a_shallow_exact_corner() {
    let mut g = Grid::new(10, 5).unwrap();
    let (a, b) = (c(0, 0), c(9, 3));
    for cell in [c(1, 1), c(2, 0), c(5, 1), c(4, 2)] {
        g.set_blocked(cell, true).unwrap();
        assert!(!g.line_of_sight(a, b));
        assert!(!g.line_of_sight(b, a));
        g.set_blocked(cell, false).unwrap();
    }
    g.set_blocked(c(2, 2), true).unwrap();
    assert!(g.line_of_sight(a, b));
    assert!(g.line_of_sight(b, a));
}

#[test]
fn weights_are_directional_and_smoothing_respects_detours() {
    let mut g = Grid::new(5, 3).unwrap();
    g.set_weight(c(2, 1), 100).unwrap();
    let (a, b) = (c(0, 1), c(4, 1));
    let p = g.find_path(a, b).unwrap();
    assert_eq!(p.cost, 4828);
    assert!(!p.cells().contains(&c(2, 1)));
    assert!(g.line_of_sight(a, b));
    assert!(p.smoothed(&g).unwrap().len() >= 3);
    g.set_weight(b, 5).unwrap();
    assert_eq!(g.find_path(b, a).unwrap().cost, 4828);
    assert_eq!(FlowField::build(&g, b).unwrap().cost(c(3, 1)), Some(5000));
    g.set_blocked(c(2, 1), true).unwrap();
    g.set_blocked(c(2, 1), false).unwrap();
    assert_eq!(g.weight(c(2, 1)), Some(100));
}

#[test]
fn long_routes_use_wide_costs_and_reuse_scratch_across_sizes() {
    let mut search = GridSearch::new();
    let mut g = Grid::new(100, 1).unwrap();
    for x in 1..100 {
        g.set_weight(c(x, 0), u16::MAX).unwrap();
    }
    let p = search.find_path(&g, c(0, 0), c(99, 0)).unwrap();
    assert_eq!(p.cost, 99 * 1000 * u64::from(u16::MAX));
    assert_eq!(p.smoothed(&g).unwrap(), [c(0, 0), c(99, 0)]);
    let mut g = Grid::new(8, 5).unwrap();
    for mode in [Movement::Eight, Movement::Four, Movement::Eight] {
        g.set_movement(mode);
        let p = search.find_path(&g, c(7, 4), c(0, 0)).unwrap();
        let expected = if mode == Movement::Four { 11000 } else { 8656 };
        assert_eq!(p.cost, expected);
        assert_eq!(p.smoothed(&g).unwrap(), [c(7, 4), c(0, 0)]);
        assert_eq!(p.cells(), g.find_path(c(7, 4), c(0, 0)).unwrap().cells());
    }
}

#[test]
fn edits_are_atomic_and_versioned_across_divergent_clones() {
    let mut g = Grid::new(4, 3).unwrap();
    let start = c(0, 0);
    let goal = c(3, 0);
    let mut field = FlowField::build(&g, goal).unwrap();
    let p = g.find_path(start, goal).unwrap();
    assert!(!field.refresh(&g).unwrap());
    assert!(!g.set_weight(start, 1).unwrap());
    assert_eq!(
        g.apply(&[GridEdit::Blocked(start, true), GridEdit::Weight(goal, 0)]),
        Err(NavError::InvalidWeight)
    );
    assert_eq!(
        g.apply(&[GridEdit::Weight(start, 8), GridEdit::Blocked(c(4, 1), true)]),
        Err(NavError::OutOfBounds(c(4, 1)))
    );
    assert_eq!(g.weight(start), Some(1));
    assert!(g.is_open(start));
    assert_eq!(g.revision(), 0);
    let mut other = g.clone();
    assert!(field.is_current(&other));
    other.set_movement(Movement::Four);
    assert!(!field.is_current(&other));
    g.apply(&[
        GridEdit::Blocked(c(1, 0), true),
        GridEdit::Weight(c(2, 0), 8),
    ])
    .unwrap();
    assert_eq!(g.revision(), 1);
    assert_eq!(g.revision(), other.revision());
    assert_eq!(p.smoothed(&g), Err(NavError::StaleGrid));
    assert!(field.refresh(&g).unwrap());
    assert!(!field.is_current(&other));
    assert_eq!(
        field.cost(start),
        Some(g.find_path(start, goal).unwrap().cost)
    );
    g.set_blocked(goal, true).unwrap();
    assert_eq!(field.refresh(&g), Err(NavError::Blocked(goal)));
    assert!(!field.is_current(&g));
    assert_eq!(field.cost(goal), Some(0));
}

#[test]
fn multi_goal_ties_are_stable_and_follow_the_cheapest_goal() {
    let mut g = Grid::new(7, 1).unwrap();
    let (left, right, middle) = (c(0, 0), c(6, 0), c(3, 0));
    assert_eq!(
        FlowField::from_goals(&g, &[]).unwrap_err(),
        NavError::NoGoals
    );
    let mut field = FlowField::from_goals(&g, &[right, left, right]).unwrap();
    assert_eq!(field.next_cell(middle), Some(c(2, 0)));
    assert_eq!(field.direction(middle), Some(-Vec2::X));
    assert_eq!(field.direction(right), Some(Vec2::ZERO));
    assert_eq!(field.cost(Cell::MAX), None);
    g.set_weight(left, 10).unwrap();
    field.refresh(&g).unwrap();
    assert_eq!(field.next_cell(c(1, 0)), Some(c(2, 0)));
    assert_eq!(field.cost(c(1, 0)), Some(5000));
}

// Independent Bellman-Ford oracle. Do not use the implementation's
// neighbour iterator, distance metric, or queue.
fn reference(g: &Grid, goal: Cell) -> Vec<u64> {
    let w = g.size().x;
    let n = w * g.size().y;
    let mut cost = vec![u64::MAX; n as usize];
    cost[(goal.x + goal.y * w) as usize] = 0;
    for _ in 0..n {
        let mut changed = false;
        for i in 0..n {
            let a = c(i % w, i / w);
            if !g.is_open(a) {
                continue;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let b = c(a.x.wrapping_add_signed(dx), a.y.wrapping_add_signed(dy));
                    if !g.is_open(b) || b == a {
                        continue;
                    }
                    let diag = dx != 0 && dy != 0;
                    if diag
                        && (g.movement() == Movement::Four
                            || !g.is_open(c(a.x, b.y))
                            || !g.is_open(c(b.x, a.y)))
                    {
                        continue;
                    }
                    let step = if diag { 1414 } else { 1000 };
                    let d = cost[(b.x + b.y * w) as usize]
                        .saturating_add(step * u64::from(g.weight(b).unwrap()));
                    if d < cost[i as usize] {
                        changed = true;
                        cost[i as usize] = d;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    cost
}

#[test]
fn astar_and_flow_match_reference_across_weighted_maps() {
    let mut rng = 912_743u32;
    let mut search = GridSearch::new();
    for _ in 0..24 {
        let mut g = Grid::new(6, 5).unwrap();
        let goal = c(5, 4);
        for i in 0..30 {
            let p = c(i % 6, i / 6);
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            g.set_blocked(p, p != goal && rng % 11 < 3).unwrap();
            g.set_weight(p, ((rng >> 8) % 5 + 1) as u16).unwrap();
        }
        for mode in [Movement::Four, Movement::Eight] {
            g.set_movement(mode);
            let field = FlowField::build(&g, goal).unwrap();
            for (i, expected) in reference(&g, goal).into_iter().enumerate() {
                let start = c(i as u32 % 6, i as u32 / 6);
                let path = search.find_path(&g, start, goal);
                if expected == u64::MAX {
                    assert!(path.is_err());
                    assert_eq!(field.cost(start), None);
                    continue;
                }
                let path = path.unwrap();
                assert_eq!(path.cost, expected);
                assert_eq!(field.cost(start), Some(expected));
                if let Some(next) = field.next_cell(start) {
                    assert!(g.line_of_sight(start, next));
                    assert!(field.cost(next).unwrap() < expected);
                } else {
                    assert_eq!(start, goal);
                }
                assert!(
                    path.smoothed(&g)
                        .unwrap()
                        .windows(2)
                        .all(|pair| g.line_of_sight(pair[0], pair[1]))
                );
            }
        }
    }
}
