//! A deterministic workload with wall-clock reporting, never timing assertions.
//! Run natively with cargo run -p kestrel-nav --release --example nav_bench.

use std::{hint::black_box, time::Instant};

use kestrel_nav::{
    Agent, Cell, Crowd, FlowField, Grid, GridEdit, GridSearch, NavError, NavMesh, Vec3,
};

fn main() -> Result<(), NavError> {
    let mut grid = Grid::new(192, 128)?;
    let mut edits = Vec::new();
    for y in 0..128 {
        for x in 0..192 {
            let cell = Cell::new(x, y);
            if x > 65 && x % 16 == 0 && (y + x / 2) % 32 >= 6 {
                edits.push(GridEdit::Blocked(cell, true));
            } else if (3 * x + 5 * y) % 17 == 0 {
                edits.push(GridEdit::Weight(cell, 4));
            }
        }
    }
    grid.apply(&edits)?;
    let goal = Cell::new(191, 64);
    let mut search = GridSearch::new();
    let _ = search.find_path(&grid, Cell::ZERO, goal)?;
    let start = Instant::now();
    let mut expanded = 0;
    let mut cost = 0;
    for i in 0..200 {
        let route = search.find_path(&grid, Cell::new((i * 7) % 64, (i * 31) % 128), goal)?;
        expanded += route.visited;
        cost += route.cost;
        black_box(route.smoothed(&grid)?);
    }
    println!(
        "200 weighted A* queries with smoothing in {:?}, {expanded} expansions, total cost {cost}",
        start.elapsed()
    );

    let mut field = FlowField::build(&grid, goal)?;
    let start = Instant::now();
    for i in 0..20 {
        grid.set_blocked(Cell::new(120, 55), i % 2 == 0)?;
        black_box(field.refresh(&grid)?);
    }
    println!(
        "20 flow rebuilds on 192 x 128 cells in {:?}",
        start.elapsed()
    );

    let mut crowd = Crowd::new();
    let mut agents = (0..2048)
        .map(|i| {
            let p = grid.center(Cell::new(i % 64, 2 * (i / 64))).unwrap();
            Agent::new(p, 0.2, 2.)
        })
        .collect::<Vec<_>>();
    let start = Instant::now();
    for _ in 0..120 {
        crowd.step_flow(&grid, &field, &mut agents, 1. / 60.)?;
    }
    println!(
        "120 flow steps for 2048 agents in {:?}, first agent at {:?}",
        start.elapsed(),
        black_box(agents[0].position)
    );

    let faces = (0..1024)
        .map(|i| {
            let p = Vec3::new((i % 32) as f32, 0., (i / 32) as f32);
            vec![p, p + Vec3::X, p + Vec3::X + Vec3::Z, p + Vec3::Z]
        })
        .collect();
    let mesh = NavMesh::new(faces)?;
    let start = Instant::now();
    let mut count = 0;
    for i in 0..200 {
        let a = Vec3::new(0.5, 0., (i % 32) as f32 + 0.5);
        let b = Vec3::new(31.5, 0., ((i * 7) % 32) as f32 + 0.5);
        count += black_box(mesh.find_path(a, b)?).points.len();
    }
    println!(
        "200 mesh paths over 1024 faces in {:?}, {count} points",
        start.elapsed()
    );
    Ok(())
}
