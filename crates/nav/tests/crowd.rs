use kestrel_nav::{Agent, Cell, Crowd, FlowField, Grid, NavError, Vec2};

fn moving(x: f32, y: f32, tx: f32, ty: f32) -> Agent {
    let mut a = Agent::new(Vec2::new(x, y), 0.25, 2.);
    a.target = Some(Vec2::new(tx, ty));
    a
}

#[test]
fn seek_respects_speed_and_stops_at_target() {
    let mut agents = [moving(0., 0., 1., 0.)];
    let mut crowd = Crowd::new();
    crowd.step(&mut agents, 0.125).unwrap();
    assert_eq!(agents[0].position, Vec2::X * 0.25);
    assert_eq!(agents[0].velocity, Vec2::X * 2.);
    crowd.step(&mut agents, 1.).unwrap();
    assert_eq!(agents[0].position, Vec2::X);
    assert_eq!(agents[0].velocity, Vec2::ZERO);
    crowd.step(&mut [], 1.).unwrap();
}

#[test]
fn coincident_agents_separate_and_stationary_agents_stay_put() {
    let mut agents = [Agent::new(Vec2::ZERO, 0.3, 1.); 2];
    let mut crowd = Crowd::new();
    for _ in 0..30 {
        crowd.step(&mut agents, 1. / 60.).unwrap();
    }
    assert!(agents[0].position.distance(agents[1].position) >= 0.599);
    assert_eq!(agents[0].position, -agents[1].position);
    agents[0].max_speed = 0.;
    agents[0].position = agents[1].position;
    let anchor = agents[0].position;
    for _ in 0..60 {
        crowd.step(&mut agents, 1. / 60.).unwrap();
    }
    assert_eq!(agents[0].position, anchor);
    assert!(agents[1].position.distance(anchor) >= 0.599);
}

#[test]
fn head_on_approach_passes_with_lateral_steering() {
    let mut agents = [moving(-2., 0., 2., 0.), moving(2., 0., -2., 0.)];
    let mut crowd = Crowd::new();
    let mut min_distance = f32::INFINITY;
    for _ in 0..240 {
        crowd.step(&mut agents, 1. / 60.).unwrap();
        min_distance = min_distance.min(agents[0].position.distance(agents[1].position));
    }
    assert!(min_distance >= 0.48, "closest approach {min_distance}");
    for a in agents {
        assert_eq!(a.position, a.target.unwrap());
    }
}

#[test]
fn batch_replay_is_exact_and_handles_sparse_negative_bins() {
    let mut agents = (0..144)
        .map(|i| {
            let x = (i % 12) as f32 - 6.;
            let y = (i / 12) as f32 - 6.;
            moving(x, y, -x, -y)
        })
        .collect::<Vec<_>>();
    let mut again = agents.clone();
    let (mut one, mut two) = (Crowd::new(), Crowd::new());
    for _ in 0..30 {
        one.step(&mut agents, 1. / 30.).unwrap();
        two.step(&mut again, 1. / 30.).unwrap();
        assert_eq!(agents, again);
        assert!(
            agents
                .iter()
                .all(|a| a.position.is_finite() && a.velocity.length() <= a.max_speed + 1e-5)
        );
    }
}

#[test]
fn long_steps_cannot_tunnel_through_walls_or_corners() {
    let mut g = Grid::new(6, 4).unwrap();
    for y in 0..4 {
        g.set_blocked(Cell::new(2, y), true).unwrap();
    }
    let mut agents = [moving(0.5, 0.5, 5.5, 0.5)];
    let mut crowd = Crowd::new();
    crowd.step_on_grid(&g, &mut agents, 3.).unwrap();
    assert!((1.5..=1.75).contains(&agents[0].position.x));
    agents[0].target = Some(Vec2::new(3.5, 3.5));
    crowd.step_on_grid(&g, &mut agents, 1.).unwrap();
    assert!(agents[0].position.x <= 1.75);
    assert!(agents[0].position.y > 0.5);
    g.set_blocked(Cell::new(1, 1), true).unwrap();
    g.set_blocked(Cell::new(0, 2), true).unwrap();
    agents[0] = moving(0.5, 1.5, 1.5, 2.5);
    crowd.step_on_grid(&g, &mut agents, 2.).unwrap();
    assert!(agents[0].position.x <= 0.75 && agents[0].position.y <= 1.75);
}

#[test]
fn follows_a_field_around_a_turn_and_replans_after_an_edit() {
    let mut g = Grid::new(6, 5).unwrap();
    for y in 0..4 {
        g.set_blocked(Cell::new(2, y), true).unwrap();
    }
    let goal = Cell::new(5, 0);
    let mut field = FlowField::build(&g, goal).unwrap();
    let mut agents = [moving(0.5, 0.5, 1., 1.)];
    let mut crowd = Crowd::new();
    for _ in 0..300 {
        crowd.step_flow(&g, &field, &mut agents, 1. / 30.).unwrap();
    }
    assert_eq!(agents[0].position, g.center(goal).unwrap());
    assert_eq!(agents[0].target, Some(Vec2::ONE));
    g.set_blocked(Cell::new(2, 4), true).unwrap();
    let snapshot = agents;
    assert_eq!(
        crowd.step_flow(&g, &field, &mut agents, 0.1),
        Err(NavError::StaleGrid)
    );
    assert_eq!(snapshot, agents);
    field.refresh(&g).unwrap();
    agents[0].position = Vec2::splat(0.5);
    crowd.step_flow(&g, &field, &mut agents, 1.).unwrap();
    assert_eq!(agents[0].position, Vec2::splat(0.5));
    g.set_blocked(Cell::new(2, 0), false).unwrap();
    field.refresh(&g).unwrap();
    crowd.step_flow(&g, &field, &mut agents, 3.).unwrap();
    assert_eq!(agents[0].position, g.center(goal).unwrap());
}

#[test]
fn full_width_agent_turns_in_a_single_cell_passage() {
    let mut g = Grid::new(3, 3).unwrap();
    for y in 1..3 {
        for x in 0..2 {
            g.set_blocked(Cell::new(x, y), true).unwrap();
        }
    }
    let mut agents = [Agent::new(Vec2::splat(0.5), 0.5, 1.)];
    let mut crowd = Crowd::new();
    let field = FlowField::build(&g, Cell::new(2, 2)).unwrap();
    for _ in 0..200 {
        crowd.step_flow(&g, &field, &mut agents, 1. / 30.).unwrap();
    }
    assert_eq!(agents[0].position, Vec2::splat(2.5));
}

#[test]
fn errors_leave_the_entire_batch_untouched() {
    let mut agents = [moving(0.5, 0.5, 3., 0.), moving(1.5, 0.5, 2., 2.)];
    let mut crowd = Crowd::new();
    let snapshot = agents;
    for dt in [-1., f32::NAN, f32::INFINITY, 1e9] {
        assert_eq!(crowd.step(&mut agents, dt), Err(NavError::InvalidTimeStep));
        assert_eq!(agents, snapshot);
    }
    let mut g = Grid::new(2, 1).unwrap();
    g.set_blocked(Cell::new(1, 0), true).unwrap();
    assert_eq!(
        crowd.step_on_grid(&g, &mut agents, 0.1),
        Err(NavError::AgentBlocked(1))
    );
    assert_eq!(agents, snapshot);
    agents[1].radius = 0.;
    assert_eq!(crowd.step(&mut agents, 0.1), Err(NavError::InvalidAgent(1)));
    assert_eq!(agents[0], snapshot[0]);
    agents[1].radius = 0.25;
    agents[1].target = Some(Vec2::NAN);
    assert_eq!(crowd.step(&mut agents, 0.1), Err(NavError::InvalidAgent(1)));
    assert_eq!(agents[0], snapshot[0]);
}
