use crate::{DrawError, DrawList, TextureId, list::rgba};
use glam::{DVec2, Vec2, Vec4};

/// A single contour. Curves flatten adaptively, using a default tolerance
/// of 0.25 local units and at most 1024 segments per curve.
#[derive(Clone, Debug)]
pub struct Path {
    points: Vec<Vec2>,
    closed: bool,
    tolerance: f32,
}

impl Path {
    pub fn new(start: Vec2) -> Self {
        Self {
            points: vec![start],
            closed: false,
            tolerance: 0.25,
        }
    }

    /// Uses the given positive finite tolerance for subsequent curves.
    pub fn set_tolerance(&mut self, tolerance: f32) -> &mut Self {
        if tolerance.is_finite() && tolerance > 0. {
            self.tolerance = tolerance;
        }
        self
    }

    pub fn points(&self) -> &[Vec2] {
        &self.points
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn line_to(&mut self, p: Vec2) -> &mut Self {
        if self.points.last() != Some(&p) {
            self.points.push(p);
        }
        self
    }

    pub fn quadratic_to(&mut self, control: Vec2, end: Vec2) -> &mut Self {
        let start = *self.points.last().unwrap();
        self.cubic_to(
            start.lerp(control, 2. / 3.),
            end.lerp(control, 2. / 3.),
            end,
        )
    }

    pub fn cubic_to(&mut self, c1: Vec2, c2: Vec2, end: Vec2) -> &mut Self {
        let start = *self.points.last().unwrap();
        if ![start, c1, c2, end].into_iter().all(Vec2::is_finite) {
            return self.line_to(Vec2::NAN);
        }
        self.flatten([start, c1, c2, end].map(|p| p.as_dvec2()), 0);
        self
    }

    fn flatten(&mut self, [a, b, c, d]: [DVec2; 4], depth: u8) {
        // Distance to the finite chord also catches collinear curves doubling back.
        let ab = d - a;
        let flat = |p: DVec2| {
            let t = if a == d {
                0.
            } else {
                ((p - a).dot(ab) / ab.length_squared()).clamp(0., 1.)
            };
            p.distance_squared(a + ab * t) <= (self.tolerance as f64).powi(2)
        };
        if depth >= 10 || (flat(b) && flat(c)) {
            self.line_to(d.as_vec2());
            return;
        }
        let e = (a + b) * 0.5;
        let f = (b + c) * 0.5;
        let g = (c + d) * 0.5;
        let h = (e + f) * 0.5;
        let i = (f + g) * 0.5;
        let mid = (h + i) * 0.5;
        self.flatten([a, e, h, mid], depth + 1);
        self.flatten([mid, i, g, d], depth + 1);
    }

    /// Joins the endpoints when stroking. Does not duplicate the first point.
    pub fn close(&mut self) -> &mut Self {
        self.closed = true;
        self
    }
}

impl DrawList {
    pub fn stroke_path(&mut self, path: &Path, width: f32, color: Vec4) {
        self.polyline(path.points(), path.is_closed(), width, color);
    }

    /// Implicitly closes an open path. See [Self::polygon] for limits.
    pub fn fill_path(&mut self, path: &Path, color: Vec4) -> Result<(), DrawError> {
        self.polygon(path.points(), color)
    }

    /// Triangulates a simple, optionally concave polygon in either winding.
    /// Up to 2048 points including duplicates, no intersections or holes.
    /// Errors leave the list unchanged.
    pub fn polygon(&mut self, points: &[Vec2], color: Vec4) -> Result<(), DrawError> {
        if points.len() > 2048 {
            return Err(DrawError::TooManyPoints);
        }
        let transform = self.transform;
        if !color.is_finite()
            || points
                .iter()
                .any(|&p| !transform.transform_point2(p).is_finite())
        {
            return Err(DrawError::InvalidPolygon);
        }
        let mut ring = points.to_vec();
        ring.dedup();
        if ring.first() == ring.last() {
            ring.pop();
        }
        let triangles = triangulate(&ring)?;
        let packed = rgba(color);
        self.emit(TextureId::BUILTIN, ring.len(), triangles.len() * 3, |out| {
            for p in ring {
                out.solid(transform.transform_point2(p), packed);
            }
            for [a, b, c] in triangles {
                out.tri(a, b, c);
            }
        });
        Ok(())
    }
}

fn turn(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let a = a.as_dvec2();
    (b.as_dvec2() - a).perp_dot(c.as_dvec2() - a)
}

fn intersects(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    if a.max(b).cmplt(c.min(d)).any() || c.max(d).cmplt(a.min(b)).any() {
        return false;
    }
    let separated = |x: f64, y: f64| x != 0. && y != 0. && x.signum() == y.signum();
    !separated(turn(a, b, c), turn(a, b, d)) && !separated(turn(c, d, a), turn(c, d, b))
}

fn triangulate(p: &[Vec2]) -> Result<Vec<[usize; 3]>, DrawError> {
    let n = p.len();
    if n < 3 {
        return Err(DrawError::InvalidPolygon);
    }
    let mut area = 0.;
    for i in 0..n {
        let a = p[i];
        let b = p[(i + 1) % n];
        let c = p[(i + 2) % n];
        area += turn(p[0], a, b);
        // Adjacent edges may share an endpoint but may not double back.
        if turn(a, b, c) == 0.
            && (a.as_dvec2() - b.as_dvec2()).dot(c.as_dvec2() - b.as_dvec2()) > 0.
        {
            return Err(DrawError::InvalidPolygon);
        }
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if intersects(a, b, p[j], p[(j + 1) % n]) {
                return Err(DrawError::InvalidPolygon);
            }
        }
    }
    if area == 0. {
        return Err(DrawError::InvalidPolygon);
    }
    let winding = area.signum();
    let mut ring: Vec<_> = (0..n).collect();
    let mut result = Vec::with_capacity(n - 2);
    // Remove ears, restarting at the previous vertex after each cut. Points
    // on the proposed diagonal also block an ear to prevent cracked triangles.
    let mut cursor = 0;
    let mut misses = 0;
    while ring.len() > 3 {
        let len = ring.len();
        let a = ring[(cursor + len - 1) % len];
        let b = ring[cursor];
        let c = ring[(cursor + 1) % len];
        let ear = turn(p[a], p[b], p[c]) * winding > 0.
            && !ring.iter().any(|&i| {
                i != a
                    && i != b
                    && i != c
                    && turn(p[a], p[b], p[i]) * winding >= 0.
                    && turn(p[b], p[c], p[i]) * winding >= 0.
                    && turn(p[c], p[a], p[i]) * winding >= 0.
            });
        if ear {
            result.push([a, b, c]);
            ring.remove(cursor);
            cursor = (cursor + len - 2) % (len - 1);
            misses = 0;
        } else {
            cursor = (cursor + 1) % len;
            misses += 1;
            if misses >= len {
                return Err(DrawError::InvalidPolygon);
            }
        }
    }
    result.push([ring[0], ring[1], ring[2]]);
    Ok(result)
}
