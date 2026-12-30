# kestrel-nav

Headless Rust navigation with `glam`. The crate uses metres, seconds, and Y-up 3D coordinates. It has no renderer or ECS dependency.

## Grids and crowds

```rust
use kestrel_nav::{Agent, Cell, Crowd, FlowField, Grid, GridEdit, GridSearch, NavError, Vec2};

fn main() -> Result<(), NavError> {
    let mut grid = Grid::new(32, 16)?;
    grid.apply(&[
        GridEdit::Blocked(Cell::new(6, 4), true),
        GridEdit::Weight(Cell::new(6, 5), 8),
    ])?;
    let goal = Cell::new(31, 10);
    let mut search = GridSearch::new();
    let path = search.find_path(&grid, Cell::ZERO, goal)?;
    let waypoints = path.smoothed(&grid)?;
    assert_eq!(waypoints.last(), Some(&goal));

    let mut agents = [
        Agent::new(Vec2::new(0.5, 0.5), 0.2, 2.0),
        Agent::new(Vec2::new(0.5, 1.5), 0.2, 2.0),
    ];
    let mut crowd = Crowd::new();
    let mut field = FlowField::build(&grid, goal)?;
    grid.set_blocked(Cell::new(6, 4), false)?;
    field.refresh(&grid)?;
    crowd.step_flow(&grid, &field, &mut agents, 1.0 / 60.0)?;
    Ok(())
}
```

- `Cell` is `glam::UVec2`. Cells are one metre wide, with the origin at the top left and Y increasing downwards. Use `center` and `cell_at` for conversion. A dense grid supports up to 2^24 cells and 2^23 cells per axis.
- Use `Grid::find_path` for occasional queries or reuse one `GridSearch` per worker. Eight-way movement is the default. Use `set_movement(Movement::Four)` to restrict grid steps. Integer A* charges 1000 per axial step and 1414 per diagonal, multiplied by the destination weight (1 through 65535). Diagonals need both side cells open. Ties use remaining distance and then row-major order.
- `GridPath::cells` includes both endpoints. Optional smoothing tests continuous, any-angle visibility for a point agent, including on four-way grids. It conservatively bounds shortcut cost using the highest entered weight. Use the original cells for tile-by-tile movement.
- `FlowField::from_goals` runs reverse Dijkstra once and gives constant-time costs and directions to the cheapest goal. The field remains a snapshot. After edits, `refresh` rebuilds it only if stale and fails if a goal is blocked. Grid batches validate before applying. Use `is_current` on paths or fields before reuse, including across cloned maps.
- `Crowd::step` seeks each agent's own optional target. `step_on_grid` adds wall clipping, and `step_flow` follows a shared field. Grid movement checks a conservative swept box and accepts radii up to 0.5 m. An edit that traps an agent returns `AgentBlocked(index)` before moving anyone. Reposition that agent or reopen the cell.
- Steering uses spatial bins, a 0.35 s lookahead and symmetric separation. Keep slice order and tick size stable for replay. Dense bottlenecks can jam or overlap. This is local steering without hard agent-agent collision guarantees. Substeps limit travel to half the smallest radius. Calls requiring over 256 substeps return `InvalidTimeStep`.

## Polygon navigation

```rust
use kestrel_nav::{NavError, NavMesh, Vec3};

fn main() -> Result<(), NavError> {
    let vertices = [Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Z, Vec3::Z];
    let mesh = NavMesh::from_indexed(&vertices, &[[0, 1, 2], [0, 2, 3]])?;
    let route = mesh.find_path(Vec3::new(0.8, 0.0, 0.2), Vec3::new(0.2, 0.0, 0.8))?;
    assert_eq!(route.polygons, [0, 1]);
    assert_eq!(route.points.len(), 2);
    Ok(())
}
```

Supply planar polygons strictly convex in XZ, in either winding, with matching full edges in XYZ. Split T-junctions and weld shared vertices first. The caller is responsible for avoiding intersecting surfaces. Stacked floors are supported. The mesh represents centre paths, so bake any desired wall clearance into its boundary.

`sample` searches enabled faces for the nearest point in 3D using bounding-box rejection. `find_path` snaps endpoints within 1 mm. Use `find_path_with_snap` to change the tolerance. On open coplanar surfaces without links, the mesh checks the straight segment first. Otherwise Dijkstra uses face centres, portal midpoints and explicit link costs to choose a corridor. The XZ funnel then pulls the path taut and adds height changes at creases. Corridor selection is approximate and can miss the globally shortest 3D route.

`add_link` connects two different faces with a directed or bidirectional `OffMeshLink`. A nonnegative cost replaces the airborne distance. Use `NavPath::links` to identify each takeoff and landing index and implement the traversal in the game. Polygon and link IDs stay stable when using `set_polygon_enabled` or `set_link_enabled`. Requery when `NavPath::is_current` returns false.

## Verification

Run `cargo test -p kestrel-nav` and `cargo run -p kestrel-nav --release --example nav_bench`. The native benchmark reports weighted A* with smoothing, field rebuilds, 2,048 moving agents and polygon queries. Tests contain no timing thresholds.
