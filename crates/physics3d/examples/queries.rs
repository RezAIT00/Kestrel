//! Repeated downward probes like a navigation bake. Includes the snapshot
//! construction in its pass. Assert equivalent hit counts on every pass.
use glam::{Vec3, vec3};
use kestrel_physics3d::{Body, QueryFilter, RayHit, Shape, World};
use std::{hint::black_box, time::Instant};
fn sample(mut hit: impl FnMut(Vec3) -> Option<RayHit>) -> (usize, f32) {
    let mut n = 0;
    let mut distance = 0.;
    for y in 0..128 {
        for x in 0..128 {
            let point = vec3(x as f32 * 0.125, 5., y as f32 * 0.125);
            if let Some(h) = hit(black_box(point)) {
                n += 1;
                distance += h.distance;
            }
        }
    }
    (n, distance)
}
fn main() {
    let mut w = World::new();
    for i in 0..256 {
        let p = vec3(
            (i % 16) as f32,
            ((i * 19) % 13) as f32 * 0.1,
            (i / 16) as f32,
        );
        w.add_body(Body::fixed(Shape::cuboid(vec3(0.34, 0.16, 0.41)), p))
            .unwrap();
    }
    let mut linear = Vec::new();
    let mut indexed = Vec::new();
    let f = QueryFilter::default();
    for _ in 0..9 {
        let t = Instant::now();
        let a = sample(|p| w.raycast(p, Vec3::NEG_Y, 12., f));
        linear.push(t.elapsed());
        let t = Instant::now();
        let tree = w.static_index(f);
        let b = sample(|p| tree.raycast(p, Vec3::NEG_Y, 12.));
        indexed.push(t.elapsed());
        assert_eq!(a, b);
        assert!(a.0 > 6000);
    }
    linear.sort();
    indexed.sort();
    println!(
        "256 boxes, 16384 rays, 9 passes. Median linear {:?}, indexed {:?} including construction, {:.1}x",
        linear[4],
        indexed[4],
        linear[4].as_secs_f64() / indexed[4].as_secs_f64()
    );
}
