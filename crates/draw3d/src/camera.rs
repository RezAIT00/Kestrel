use glam::{Mat4, Vec2, Vec3, Vec4};
use kestrel_geometry::{Bvh, Hit, Ray};

/// Right-handed projection with OpenGL depth (-1..1 before viewport mapping).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Vertical field of view in radians.
    Perspective { fov_y: f32 },
    /// Vertical size in world units.
    Orthographic { height: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera3D {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub projection: Projection,
    /// Width divided by height. Update when resizing the viewport.
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self::perspective(
            Vec3::Z * 5.,
            Vec3::ZERO,
            60_f32.to_radians(),
            1.,
            0.1,
            1000.,
        )
    }
}

impl Camera3D {
    pub fn perspective(
        eye: Vec3,
        target: Vec3,
        fov_y: f32,
        aspect: f32,
        near: f32,
        far: f32,
    ) -> Self {
        Self {
            eye,
            target,
            up: Vec3::Y,
            projection: Projection::Perspective { fov_y },
            aspect,
            near,
            far,
        }
    }

    pub fn orthographic(
        eye: Vec3,
        target: Vec3,
        height: f32,
        aspect: f32,
        near: f32,
        far: f32,
    ) -> Self {
        Self {
            eye,
            target,
            up: Vec3::Y,
            projection: Projection::Orthographic { height },
            aspect,
            near,
            far,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.eye.is_finite()
            && self.target.is_finite()
            && (self.target - self.eye).try_normalize().is_some()
            && self.up.try_normalize().is_some()
            && self.aspect.is_finite()
            && self.aspect > 0.
            && self.far.is_finite()
            && self.far > self.near
            && self.near.is_finite()
            && match self.projection {
                Projection::Perspective { fov_y } => {
                    self.near > 0. && fov_y > 0. && fov_y < std::f32::consts::PI
                }
                Projection::Orthographic { height } => height.is_finite() && height > 0.,
            }
    }

    /// Vertical views fall back to a stable perpendicular up axis.
    pub fn view(&self) -> Mat4 {
        let forward = (self.target - self.eye).normalize_or(Vec3::NEG_Z);
        let mut up = self.up.normalize_or(Vec3::Y);
        if forward.dot(up).abs() > 0.99999 {
            up = if forward.z.abs() < 0.99 {
                Vec3::NEG_Z
            } else {
                Vec3::Y
            };
        }
        Mat4::look_to_rh(self.eye, forward, up)
    }

    /// Invalid camera parameters produce a non-finite matrix. Rendering and
    /// picking reject such cameras before using the matrix.
    pub fn view_projection(&self) -> Mat4 {
        if !self.is_valid() {
            return Mat4::NAN;
        }
        let projection = match self.projection {
            Projection::Perspective { fov_y } => {
                Mat4::perspective_rh_gl(fov_y, self.aspect, self.near, self.far)
            }
            Projection::Orthographic { height } => {
                let h = height * 0.5;
                let w = h * self.aspect;
                Mat4::orthographic_rh_gl(-w, w, -h, h, self.near, self.far)
            }
        };
        projection * self.view()
    }

    /// Project to top-left pixels and normalized depth. Off-screen coordinates
    /// are preserved, but points behind the eye or outside the depth range fail.
    pub fn world_to_screen(&self, world: Vec3, viewport: Vec2) -> Option<Vec3> {
        if !valid_size(viewport) {
            return None;
        }
        let ndc = divide(self.view_projection() * world.extend(1.))?;
        // Reject in world units. A tiny tolerance in NDC would admit points
        // many meters beyond a distant perspective far plane.
        let distance = (world - self.eye).dot((self.target - self.eye).normalize());
        let tolerance = 4. * f32::EPSILON * distance.abs().max(1.);
        if distance < self.near - tolerance || distance > self.far + tolerance {
            return None;
        }
        let pixel = (ndc.truncate() * Vec2::new(0.5, -0.5) + Vec2::splat(0.5)) * viewport;
        pixel
            .is_finite()
            .then(|| pixel.extend((ndc.z * 0.5 + 0.5).clamp(0., 1.)))
    }

    pub fn screen_to_world(&self, pixel_depth: Vec3, viewport: Vec2) -> Option<Vec3> {
        let depth = pixel_depth.z;
        if !(0.0..=1.0).contains(&depth) {
            return None;
        }
        let (origin, step) = self.view_line(pixel_depth.truncate(), viewport)?;
        let distance = match self.projection {
            Projection::Perspective { .. } => ((1. - depth) / self.near + depth / self.far).recip(),
            Projection::Orthographic { .. } => self.near * (1. - depth) + self.far * depth,
        };
        let world = origin + distance * step;
        world.is_finite().then_some(world)
    }

    /// The ray starts at the near plane for both projection modes.
    pub fn screen_ray(&self, pixel: Vec2, viewport: Vec2) -> Option<Ray> {
        let (origin, step) = self.view_line(pixel, viewport)?;
        Ray::new(origin + step * self.near, step)
    }

    // Analytic unprojection keeps direction independent of world translation.
    // A unit step advances one unit along the camera's optical axis.
    fn view_line(&self, pixel: Vec2, viewport: Vec2) -> Option<(Vec3, Vec3)> {
        if !valid_size(viewport) || !self.is_valid() || !pixel.is_finite() {
            return None;
        }
        let xy = ndc_xy(pixel, viewport);
        let view = self.view();
        let forward = -view.row(2).truncate();
        let offset = view.row(0).truncate() * (xy.x * self.aspect) + view.row(1).truncate() * xy.y;
        Some(match self.projection {
            Projection::Perspective { fov_y } => (self.eye, forward + offset * (0.5 * fov_y).tan()),
            Projection::Orthographic { height } => (self.eye + offset * (0.5 * height), forward),
        })
    }

    /// Two-sided geometric picking with an object-space acceleration
    /// structure. Distance is measured in world units from the near plane.
    pub fn pick(&self, pixel: Vec2, viewport: Vec2, bvh: &Bvh, model: Mat4) -> Option<Hit> {
        if model.row(3) != Vec4::W {
            return None;
        }
        let ray = self.screen_ray(pixel, viewport)?;
        let forward = (self.target - self.eye).normalize();
        let max_distance = (self.far - self.near) / ray.direction.dot(forward);
        bvh.cast(ray.transformed(invert(model)?), max_distance)
    }

    pub fn frustum(&self) -> Option<Frustum> {
        Frustum::from_view_projection(self.view_projection())
    }
}

fn valid_size(v: Vec2) -> bool {
    v.is_finite() && v.min_element() > 0.
}

fn ndc_xy(pixel: Vec2, viewport: Vec2) -> Vec2 {
    (pixel / viewport - Vec2::splat(0.5)) * Vec2::new(2., -2.)
}

fn invert(m: Mat4) -> Option<Mat4> {
    let det = m.determinant();
    if det == 0. || !det.is_finite() {
        return None;
    }
    let inverse = m.inverse();
    inverse.is_finite().then_some(inverse)
}

fn divide(p: Vec4) -> Option<Vec3> {
    if !p.is_finite() || p.w <= 0. {
        return None;
    }
    let v = p.truncate() / p.w;
    v.is_finite().then_some(v)
}

/// Six inward-facing normalized clipping planes.
#[derive(Clone, Copy, Debug)]
pub struct Frustum([Vec4; 6]);

impl Frustum {
    pub fn from_view_projection(m: Mat4) -> Option<Self> {
        let [x, y, z, w] = m.transpose().to_cols_array_2d().map(Vec4::from_array);
        let mut planes = [w + x, w - x, w + y, w - y, w + z, w - z];
        for plane in &mut planes {
            let length = plane.truncate().length();
            if !length.is_finite() || length == 0. {
                return None;
            }
            *plane /= length;
            if !plane.is_finite() {
                return None;
            }
        }
        Some(Self(planes))
    }

    pub fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        center.is_finite()
            && radius.is_finite()
            && radius >= 0.
            && self.0.iter().all(|p| p.dot(center.extend(1.)) >= -radius)
    }

    pub fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        min.cmple(max).all() && self.intersects_box(min * 0.5 + max * 0.5, max * 0.5 - min * 0.5)
    }

    pub(crate) fn intersects_box(&self, center: Vec3, extent: Vec3) -> bool {
        self.0
            .iter()
            .all(|p| p.dot(center.extend(1.)) + p.truncate().abs().dot(extent) >= 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel_geometry::Mesh;
    use std::f32::consts::FRAC_PI_2;

    const SIZE: Vec2 = Vec2::new(800., 400.);

    fn perspective() -> Camera3D {
        Camera3D::perspective(Vec3::ZERO, Vec3::NEG_Z, FRAC_PI_2, 2., 1., 50.)
    }

    #[test]
    fn viewport_origin_and_depth_are_gl_consistent() {
        let camera = perspective();
        for (point, expected) in [
            (Vec3::new(-2., 1., -1.), Vec3::ZERO),
            (Vec3::new(2., -1., -1.), SIZE.extend(0.)),
            (Vec3::NEG_Z * 50., (SIZE * 0.5).extend(1.)),
        ] {
            let pixel = camera.world_to_screen(point, SIZE).unwrap();
            assert!(pixel.abs_diff_eq(expected, 0.0001), "{pixel:?}");
            assert!(
                camera
                    .screen_to_world(pixel, SIZE)
                    .unwrap()
                    .abs_diff_eq(point, 0.0002)
            );
        }
        assert!(camera.world_to_screen(Vec3::Z, SIZE).is_none());
        assert!(camera.world_to_screen(Vec3::NEG_Z * 0.9, SIZE).is_none());
        assert!(camera.world_to_screen(Vec3::NEG_Z * 100., SIZE).is_none());
        let offscreen = camera
            .world_to_screen(Vec3::new(9., 0., -2.), SIZE)
            .unwrap();
        assert!(offscreen.x > SIZE.x);
    }

    #[test]
    fn perspective_rays_diverge_and_orthographic_rays_are_parallel() {
        let ray = perspective().screen_ray(Vec2::ZERO, SIZE).unwrap();
        assert!(ray.origin.abs_diff_eq(Vec3::new(-2., 1., -1.), 1e-5));
        assert!(ray.direction.abs_diff_eq(ray.origin.normalize(), 1e-5));
        let camera = Camera3D::orthographic(Vec3::Y * 4., Vec3::ZERO, 4., 2., 0., 10.);
        let left = camera.screen_ray(Vec2::ZERO, SIZE).unwrap();
        let center = camera.screen_ray(SIZE / 2., SIZE).unwrap();
        assert!(left.direction.abs_diff_eq(center.direction, 1e-5));
        assert!(center.direction.abs_diff_eq(Vec3::NEG_Y, 1e-5));
        assert!(left.origin.abs_diff_eq(Vec3::new(-4., 4., -2.), 1e-5));
        let world = Vec3::new(-2., 0.75, 0.2);
        let pixel = camera.world_to_screen(world, SIZE).unwrap();
        assert!(
            camera
                .screen_to_world(pixel, SIZE)
                .unwrap()
                .abs_diff_eq(world, 1e-5)
        );
    }

    #[test]
    fn picking_preserves_world_distance_and_respects_clips() {
        let camera = perspective();
        let bvh = Bvh::build(&Mesh::cube(2.)).unwrap();
        let matrix =
            Mat4::from_translation(Vec3::NEG_Z * 9.) * Mat4::from_scale(Vec3::new(-2., 1., 3.));
        let hit = camera.pick(SIZE * 0.5, SIZE, &bvh, matrix).unwrap();
        assert!((hit.distance - 5.).abs() < 1e-5);
        assert!((hit.barycentric.element_sum() - 1.).abs() < 1e-5);
        assert!(camera.pick(Vec2::ZERO, SIZE, &bvh, matrix).is_none());
        for matrix in [
            Mat4::ZERO,
            Mat4::from_translation(Vec3::Z * 5.),
            Mat4::from_translation(Vec3::NEG_Z * 55.),
        ] {
            assert!(camera.pick(SIZE * 0.5, SIZE, &bvh, matrix).is_none());
        }
    }

    #[test]
    fn distant_camera_rays_and_far_plane_stay_stable() {
        let camera = Camera3D::perspective(
            Vec3::splat(100_000.),
            Vec3::splat(100_000.) - Vec3::Z,
            FRAC_PI_2,
            2.,
            0.001,
            1000.,
        );
        let ray = camera.screen_ray(Vec2::ZERO, SIZE).unwrap();
        assert!(
            ray.direction
                .abs_diff_eq(Vec3::new(-2., 1., -1.).normalize(), 1e-5)
        );
        let c = Camera3D::default();
        let far = c.eye - Vec3::Z * c.far;
        assert!(c.world_to_screen(far - Vec3::Z, SIZE).is_none());
        let recovered = c.screen_to_world((SIZE * 0.5).extend(1.), SIZE).unwrap();
        assert!(recovered.abs_diff_eq(far, 0.0001));
    }

    #[test]
    fn rejects_degenerate_inputs_without_panics() {
        let camera = perspective();
        for invalid in [
            Camera3D {
                aspect: 0.,
                ..camera
            },
            Camera3D {
                near: -1.,
                ..camera
            },
            Camera3D { far: 1., ..camera },
            Camera3D {
                target: camera.eye,
                ..camera
            },
            Camera3D {
                up: Vec3::ZERO,
                ..camera
            },
            Camera3D {
                eye: Vec3::NAN,
                ..camera
            },
            Camera3D {
                projection: Projection::Perspective {
                    fov_y: std::f32::consts::PI,
                },
                ..camera
            },
            Camera3D {
                projection: Projection::Orthographic { height: 0. },
                ..camera
            },
        ] {
            assert!(!invalid.is_valid());
            assert!(invalid.screen_ray(Vec2::ZERO, SIZE).is_none());
            assert!(invalid.frustum().is_none());
        }
        assert!(camera.screen_ray(Vec2::NAN, SIZE).is_none());
        assert!(camera.screen_ray(Vec2::ZERO, Vec2::ZERO).is_none());
        assert!(camera.screen_to_world(Vec3::Z * 1.5, SIZE).is_none());
        assert!(Frustum::from_view_projection(Mat4::ZERO).is_none());
    }

    #[test]
    fn frustum_culls_all_six_sides_but_retains_crossing_boxes() {
        let f = perspective().frustum().unwrap();
        let center = Vec3::NEG_Z * 3.;
        assert!(f.intersects_sphere(center, 0.));
        for p in [
            Vec3::X * 7.,
            Vec3::NEG_X * 7.,
            Vec3::Y * 4.,
            Vec3::NEG_Y * 4.,
            Vec3::Z * 5.,
            Vec3::NEG_Z * 49.,
        ] {
            let outside = p + center;
            assert!(!f.intersects_sphere(outside, 0.1));
            assert!(!f.intersects_aabb(outside - Vec3::splat(0.1), outside + Vec3::splat(0.1)));
            assert!(f.intersects_aabb(outside.min(center), outside.max(center)));
        }
        assert!(!f.intersects_aabb(Vec3::ONE, Vec3::ZERO));
        assert!(!f.intersects_sphere(center, -1.));
    }
}
