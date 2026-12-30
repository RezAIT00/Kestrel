use kestrel_nav::{NavError, NavMesh, OffMeshLink, Vec3};

fn p(x: f32, z: f32) -> Vec3 {
    Vec3::new(x, 0., z)
}

fn tile(x: f32, z: f32) -> Vec<Vec3> {
    vec![p(x, z), p(x + 1., z), p(x + 1., z + 1.), p(x, z + 1.)]
}

fn floor(x: f32, z: f32, y: f32) -> Vec<Vec3> {
    tile(x, z).into_iter().map(|v| v + Vec3::Y * y).collect()
}

#[test]
fn indexed_faces_match_opposite_windings_and_signed_zero() {
    let vertices = [p(0., 0.), p(1., 0.), p(1., 1.), p(0., 1.), p(-0., 0.)];
    let g = NavMesh::from_indexed(&vertices, &[[0, 1, 2], [4, 3, 2]]).unwrap();
    assert_eq!(g.polygon_count(), 2);
    assert_eq!(g.portals(0).unwrap()[0].to, 1);
    assert_eq!(
        g.portals(0).unwrap()[0].left,
        g.portals(1).unwrap()[0].right
    );
    let a = p(0.8, 0.1);
    let b = p(0.1, 0.9);
    assert_eq!(g.find_path(a, b).unwrap().points, [a, b]);
    assert_eq!(g.find_path(a, a).unwrap().points, [a]);
    assert_eq!(g.find_path(p(0., 0.), p(1., 1.)).unwrap().polygons, [0]);
    assert_eq!(
        NavMesh::from_indexed(&vertices, &[[0, 1, 5]]).unwrap_err(),
        NavError::InvalidPolygon(0)
    );
}

#[test]
fn rejects_bad_surfaces_and_ambiguous_topology() {
    for vertices in [
        vec![],
        vec![p(0., 0.), p(1., 0.)],
        vec![p(0., 0.), p(1., 0.), Vec3::Y],
        vec![p(0., 0.), p(1., 0.), p(2., 0.)],
        vec![p(0., 0.), p(1., 0.), p(1., 1.), p(1., 0.)],
        vec![p(0., 0.), p(1., 0.), p(0.15, 0.2), p(1., 1.), p(0., 1.)],
        vec![p(0., 0.), p(1., 1.), p(1., 0.), p(0., 1.)],
        vec![Vec3::NAN, p(0., 0.), p(1., 1.)],
        vec![p(0., 0.), p(1., 0.), p(1., 1.), Vec3::new(0., 1., 1.)],
    ] {
        assert_eq!(
            NavMesh::new(vec![vertices]).unwrap_err(),
            NavError::InvalidPolygon(0)
        );
    }
    assert_eq!(
        NavMesh::new(vec![tile(0., 0.), tile(0., 0.)]).unwrap_err(),
        NavError::NonManifold(1)
    );
    assert_eq!(
        NavMesh::new(vec![tile(0., 0.), tile(1., 0.), tile(1., 0.)]).unwrap_err(),
        NavError::NonManifold(2)
    );
    let empty = NavMesh::new(vec![]).unwrap();
    assert_eq!(empty.sample(Vec3::ZERO, 1.), Err(NavError::OutsideMesh));
}

#[test]
fn a_flat_corridor_pulls_taut_in_both_directions() {
    let mut g = NavMesh::new((0..12).map(|i| tile(i as f32, 0.)).collect()).unwrap();
    let (a, b) = (p(0.1, 0.8), p(11.9, 0.3));
    let path = g.find_path(a, b).unwrap();
    assert_eq!(path.points, [a, b]);
    assert_eq!(path.polygons, (0..12).collect::<Vec<_>>());
    assert_eq!(g.find_path(b, a).unwrap().points, [b, a]);
    assert_eq!(
        g.find_path(p(0., 0.), p(12., 0.)).unwrap().points,
        [p(0., 0.), p(12., 0.)]
    );
    assert!(path.is_current(&g));
    assert!(!g.set_polygon_enabled(5, true).unwrap());
    assert!(path.is_current(&g));
    assert!(g.set_polygon_enabled(5, false).unwrap());
    assert!(!path.is_current(&g));
    assert_eq!(g.find_path(a, b).unwrap_err(), NavError::Unreachable);
    assert_eq!(
        g.find_path(p(5.5, 0.5), b).unwrap_err(),
        NavError::OutsideMesh
    );
    assert_eq!(
        g.set_polygon_enabled(12, true),
        Err(NavError::UnknownPolygon(12))
    );
}

#[test]
fn funnel_bends_at_inside_corners_and_avoids_a_missing_tile() {
    let g = NavMesh::new(vec![
        tile(0., 0.),
        tile(1., 0.),
        tile(2., 0.),
        tile(2., 1.),
        tile(2., 2.),
        tile(3., 2.),
        tile(4., 2.),
    ])
    .unwrap();
    let a = p(0.25, 0.5);
    let b = p(4.75, 2.5);
    let points = [a, p(2., 1.), p(3., 2.), b];
    assert_eq!(g.find_path(a, b).unwrap().points, points);
    let mut reverse = points;
    reverse.reverse();
    assert_eq!(g.find_path(b, a).unwrap().points, reverse);
    let a = p(0.5, 0.5);
    let b = p(2.5, 2.5);
    assert_eq!(g.find_path(a, b).unwrap().points, [a, p(2., 1.), b]);
}

#[test]
fn funnel_lifts_the_segment_at_both_ramp_creases() {
    let ramp = vec![
        p(1., 0.),
        Vec3::new(2., 1., 0.),
        Vec3::new(2., 1., 1.),
        p(1., 1.),
    ];
    let g = NavMesh::new(vec![tile(0., 0.), ramp, floor(2., 0., 1.)]).unwrap();
    let a = p(0.5, 0.25);
    let b = Vec3::new(2.5, 1., 0.75);
    let mut expected = [a, p(1., 0.375), Vec3::new(2., 1., 0.625), b];
    assert_eq!(g.find_path(a, b).unwrap().points, expected);
    expected.reverse();
    assert_eq!(g.find_path(b, a).unwrap().points, expected);
    let sample = g.sample(Vec3::new(1.5, 0.7, 0.5), 0.25).unwrap();
    assert_eq!(sample.polygon, 1);
    assert!(sample.position.distance(Vec3::new(1.6, 0.6, 0.5)) < 1e-5);
}

#[test]
fn snapping_is_bounded_and_distinguishes_stacked_floors() {
    let g = NavMesh::new(vec![tile(0., 0.), floor(0., 0., 3.)]).unwrap();
    let lower = p(0.5, 0.5);
    let upper = lower + Vec3::Y * 3.;
    assert_eq!(
        g.find_path(lower, upper).unwrap_err(),
        NavError::Unreachable
    );
    assert_eq!(g.sample(lower + Vec3::Y * 1.5, 2.).unwrap().polygon, 0);
    assert_eq!(g.sample(upper - Vec3::Y * 0.1, 0.2).unwrap().polygon, 1);
    assert_eq!(g.sample(p(-0.5, -0.5), 0.8).unwrap().position, p(0., 0.));
    assert_eq!(g.sample(p(-0.5, -0.5), 0.5), Err(NavError::OutsideMesh));
    assert_eq!(g.sample(Vec3::NAN, 1.), Err(NavError::InvalidPoint));
    assert_eq!(g.sample(lower, f32::NAN), Err(NavError::InvalidPoint));
    assert_eq!(
        g.find_path_with_snap(p(-0.1, 0.5), lower, 0.11)
            .unwrap()
            .points,
        [p(0., 0.5), lower]
    );
}

#[test]
fn links_have_explicit_takeoff_and_landing_and_respect_edits() {
    let mut g = NavMesh::new(vec![
        tile(0., 0.),
        tile(1., 0.),
        floor(4., 0., 2.),
        floor(5., 0., 2.),
    ])
    .unwrap();
    let a = p(0.2, 0.5);
    let b = Vec3::new(5.8, 2., 0.5);
    let link = OffMeshLink {
        start: p(1.9, 0.25),
        end: Vec3::new(4.1, 2., 0.7),
        cost: 2.,
        bidirectional: false,
    };
    let id = g.add_link(link).unwrap();
    let path = g.find_path(a, b).unwrap();
    assert_eq!(path.points, [a, link.start, link.end, b]);
    assert_eq!(path.polygons, [0, 1, 2, 3]);
    let traversal = path.links[0];
    assert_eq!(
        (
            traversal.link,
            traversal.takeoff,
            traversal.landing,
            traversal.reversed
        ),
        (id, 1, 2, false)
    );
    assert_eq!(g.find_path(b, a).unwrap_err(), NavError::Unreachable);
    assert!(g.set_link_enabled(id, false).unwrap());
    assert!(!path.is_current(&g));
    assert_eq!(g.find_path(a, b).unwrap_err(), NavError::Unreachable);
    let both = g
        .add_link(OffMeshLink {
            bidirectional: true,
            ..link
        })
        .unwrap();
    let path = g.find_path(link.end, link.start).unwrap();
    assert_eq!(path.points, [link.end, link.start]);
    assert_eq!(path.links[0].link, both);
    assert!(path.links[0].reversed);
    g.set_polygon_enabled(1, false).unwrap();
    assert_eq!(g.find_path(a, b).unwrap_err(), NavError::Unreachable);
    assert_eq!(g.set_link_enabled(2, false), Err(NavError::UnknownLink(2)));
    assert_eq!(
        g.add_link(OffMeshLink {
            cost: f32::NAN,
            ..link
        }),
        Err(NavError::InvalidLink)
    );
}

#[test]
fn cheap_teleports_win_even_when_far_from_the_goal() {
    let mut g = NavMesh::new(vec![tile(0., 0.), tile(10., 0.), tile(999., 0.)]).unwrap();
    let (a, b, c) = (p(0.5, 0.5), p(10.5, 0.5), p(999.5, 0.5));
    for (start, end, cost) in [(a, b, 5.), (a, c, 0.), (c, b, 0.)] {
        g.add_link(OffMeshLink {
            start,
            end,
            cost,
            bidirectional: true,
        })
        .unwrap();
    }
    let path = g.find_path(a, b).unwrap();
    assert_eq!(path.points, [a, c, b]);
    assert_eq!(path.polygons, [0, 2, 1]);
    assert_eq!(path.links[0].landing, path.links[1].takeoff);
    g.set_link_enabled(2, false).unwrap();
    assert_eq!(g.find_path(a, b).unwrap().polygons, [0, 1]);
}

#[test]
fn flat_open_floor_uses_a_direct_corridor_and_reroutes_around_edits() {
    let mut mesh = NavMesh::new(
        (0..64)
            .map(|i| tile((i % 8) as f32, (i / 8) as f32))
            .collect(),
    )
    .unwrap();
    for b in [p(7.5, 7.5), p(7.5, 4.5), p(4.5, 7.5), p(0.3, 7.5)] {
        let a = p(0.5, 0.5);
        let path = mesh.find_path(a, b).unwrap();
        assert_eq!(path.points, [a, b]);
        for pair in path.polygons.windows(2) {
            assert!(
                mesh.portals(pair[0])
                    .unwrap()
                    .iter()
                    .any(|e| e.to == pair[1])
            );
        }
    }
    let a = p(0.5, 0.5);
    let b = p(7.5, 7.5);
    mesh.set_polygon_enabled(27, false).unwrap();
    let path = mesh.find_path(a, b).unwrap();
    assert!(path.points.len() > 2);
    assert!(!path.polygons.contains(&27));
    for pair in path.points.windows(2) {
        for i in 0..101 {
            mesh.sample(pair[0].lerp(pair[1], i as f32 / 100.), 1e-5)
                .unwrap();
        }
    }
}
