use crate::{
    BlendMode, Emitter, EmitterConfig, Particle, ParticleError, ParticleId, Playback, SpriteSheet,
    TrailConfig, Transform, reserve,
};
use glam::{Vec2, Vec3, Vec4};

/// Normalized texture coordinates. Origin at the upper left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvRect {
    pub min: Vec2,
    pub max: Vec2,
}

impl SpriteSheet {
    fn cell(self, particle: &Particle) -> (u32, UvRect) {
        let count = self.frames();
        if count == 1 {
            return (
                0,
                UvRect {
                    min: Vec2::ZERO,
                    max: Vec2::ONE,
                },
            );
        }
        let count = count as f64;
        let start = particle.frame_offset as f64;
        let age = particle.age as f64;
        let frame = match self.playback {
            Playback::Lifetime => {
                (start + (age / particle.lifetime as f64 * count).floor()) % count
            }
            Playback::Once { fps } => (start + (age * fps as f64).floor()).min(count - 1.0),
            Playback::Loop { fps } => (start + (age * fps as f64).floor() % count) % count,
        } as u32;
        let cols = self.columns as u32;
        let cell = Vec2::new((frame % cols) as f32, (frame / cols) as f32);
        let grid = Vec2::new(self.columns as f32, self.rows as f32);
        (
            frame,
            UvRect {
                min: cell / grid,
                max: (cell + Vec2::ONE) / grid,
            },
        )
    }
}

/// Camera-facing instance, in world space. Size is full width and height.
/// Colors are straight alpha, including for additive effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Billboard {
    pub id: ParticleId,
    pub position: Vec3,
    pub velocity: Vec3,
    pub size: Vec2,
    pub rotation: f32,
    pub align_to_velocity: bool,
    pub color: Vec4,
    pub frame: u32,
    pub uv: UvRect,
    pub blend: BlendMode,
}

impl Billboard {
    /// Rotated half-axes for orthonormal world-space camera right and up.
    /// Use position ± right ± up for corners. A zero projected velocity
    /// leaves the base angle unchanged.
    pub fn half_axes(self, right: Vec3, up: Vec3) -> (Vec3, Vec3) {
        let mut angle = self.rotation;
        if self.align_to_velocity {
            angle += heading(Vec2::new(self.velocity.dot(right), self.velocity.dot(up)));
        }
        let (sin, cos) = angle.sin_cos();
        (
            (right * cos + up * sin) * (self.size.x * 0.5),
            (up * cos - right * sin) * (self.size.y * 0.5),
        )
    }
}

fn heading(v: Vec2) -> f32 {
    if v == Vec2::ZERO { 0.0 } else { v.y.atan2(v.x) }
}

/// XY projection in pixels, Y down. Positive rotation is clockwise.
/// Depth preserves the world Z coordinate for caller-controlled layering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite2d {
    pub id: ParticleId,
    pub position: Vec2,
    pub velocity: Vec2,
    pub depth: f32,
    pub size: Vec2,
    pub rotation: f32,
    pub color: Vec4,
    pub frame: u32,
    pub uv: UvRect,
    pub blend: BlendMode,
}

impl Emitter {
    fn instance(&self, p: &Particle, pose: Option<Transform>) -> Billboard {
        let cfg = &self.config;
        let t = p.normalized_age();
        let (position, velocity) = match pose {
            Some(pose) => (pose.point(p.position), pose.rotation * p.velocity),
            None => (p.position, p.velocity),
        };
        let (frame, uv) = cfg.sheet.cell(p);
        Billboard {
            id: p.id,
            position,
            velocity,
            size: cfg.aspect * (p.initial_size * cfg.size_over_life.sample(t)),
            rotation: p.rotation,
            align_to_velocity: cfg.align_to_velocity,
            color: cfg.color.sample(t),
            frame,
            uv,
            blend: cfg.blend,
        }
    }

    /// Iterate without allocating. Dense pool order, no depth sorting.
    pub fn billboards(&self) -> impl ExactSizeIterator<Item = Billboard> + '_ {
        let pose = self.local_pose();
        self.particles().iter().map(move |p| self.instance(p, pose))
    }

    /// World XY projection with emitter roll or velocity heading applied.
    /// Use 2D shapes and poses to keep motion in the XY plane.
    pub fn sprites_2d(&self) -> impl ExactSizeIterator<Item = Sprite2d> + '_ {
        let pose = self.local_pose();
        self.particles().iter().map(move |p| {
            let b = self.instance(p, pose);
            let velocity = b.velocity.truncate();
            let offset = if b.align_to_velocity && velocity != Vec2::ZERO {
                heading(velocity)
            } else if pose.is_some() {
                self.roll
            } else {
                p.birth_roll
            };
            Sprite2d {
                id: b.id,
                position: b.position.truncate(),
                depth: b.position.z,
                velocity,
                size: b.size,
                rotation: b.rotation + offset,
                color: b.color,
                frame: b.frame,
                uv: b.uv,
                blend: b.blend,
            }
        })
    }
}

/// Interleaved ribbon data with world-space positions. UV.x goes from
/// tail to head. UV.y goes across the strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RibbonVertex {
    pub position: Vec3,
    pub color: Vec4,
    pub uv: Vec2,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RibbonMesh {
    pub vertices: Vec<RibbonVertex>,
    pub indices: Vec<u32>,
}

impl RibbonMesh {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
    }

    fn ensure_space(&mut self, vertices: usize, indices: usize) -> Result<(), ParticleError> {
        self.vertices
            .try_reserve(vertices.saturating_sub(self.vertices.len()))
            .map_err(|_| ParticleError::AllocationFailed)?;
        self.indices
            .try_reserve(indices.saturating_sub(self.indices.len()))
            .map_err(|_| ParticleError::AllocationFailed)?;
        self.clear();
        Ok(())
    }
}

// Only small ring descriptors move when the dense particle array swaps slots.
struct Ring {
    base: usize,
    first: usize,
    len: usize,
}

impl Ring {
    fn index(&self, offset: usize, stride: usize) -> usize {
        self.base + (self.first + offset) % stride
    }
}

struct TrailBuffer {
    rings: Vec<Ring>,
    points: Vec<Vec3>,
    stride: usize,
    spacing: f32,
    width: f32,
}

pub(crate) struct TrailStore(Option<TrailBuffer>);

impl TrailStore {
    pub(crate) fn new(config: &EmitterConfig) -> Result<Self, ParticleError> {
        let Some(TrailConfig {
            points,
            min_distance,
            width,
        }) = config.trail
        else {
            return Ok(Self(None));
        };
        let stride = points as usize;
        Ok(Self(Some(TrailBuffer {
            rings: reserve(config.capacity)?,
            points: reserve(config.capacity * stride)?,
            stride,
            spacing: min_distance,
            width,
        })))
    }

    pub(crate) fn begin(&mut self, index: usize, position: Vec3) {
        let Some(buf) = &mut self.0 else { return };
        if index == buf.rings.len() {
            buf.rings.push(Ring {
                base: buf.points.len(),
                first: 0,
                len: 0,
            });
            buf.points.resize(buf.points.len() + buf.stride, Vec3::ZERO);
        }
        let ring = &mut buf.rings[index];
        ring.first = 0;
        ring.len = 1;
        buf.points[ring.base] = position;
    }

    pub(crate) fn remove(&mut self, index: usize, last: usize) {
        if let Some(buf) = &mut self.0 {
            buf.rings.swap(index, last);
        }
    }

    pub(crate) fn follow(&mut self, index: usize, position: Vec3) {
        let Some(buf) = &mut self.0 else { return };
        let ring = &mut buf.rings[index];
        let last = ring.index(ring.len - 1, buf.stride);
        if buf.points[last] == position {
            return;
        }
        // Keep a live tip between samples, even below the spacing threshold.
        if ring.len > 1 && buf.spacing > 0.0 {
            let previous = buf.points[ring.index(ring.len - 2, buf.stride)];
            if previous.distance_squared(buf.points[last]) < buf.spacing * buf.spacing {
                buf.points[last] = position;
                return;
            }
        }
        let next = ring.index(ring.len, buf.stride);
        buf.points[next] = position;
        if ring.len == buf.stride {
            ring.first = (ring.first + 1) % buf.stride;
        } else {
            ring.len += 1;
        }
    }
}

impl Emitter {
    /// Replace a reusable mesh with tapered, fading, camera-facing trails.
    /// Supply the direction from the scene toward the camera (+Z for XY).
    /// A particle needs at least two samples to produce triangles.
    pub fn write_ribbons(
        &self,
        toward_camera: Vec3,
        mesh: &mut RibbonMesh,
    ) -> Result<(), ParticleError> {
        let view = toward_camera.try_normalize().ok_or(ParticleError::Invalid(
            "view direction must be finite and nonzero",
        ))?;
        let Some(buf) = &self.trails.0 else {
            mesh.clear();
            return Ok(());
        };
        let rings = &buf.rings[..self.len()];
        let (mut vertices, mut indices) = (0, 0);
        for r in rings.iter().filter(|r| r.len > 1) {
            vertices += r.len * 2;
            indices += (r.len - 1) * 6;
        }
        mesh.ensure_space(vertices, indices)?;
        let pose = self.local_pose();
        for (ring, particle) in rings.iter().zip(self.particles()) {
            if ring.len < 2 {
                continue;
            }
            let point = |i| {
                let p = buf.points[ring.index(i, buf.stride)];
                pose.map_or(p, |transform| transform.point(p))
            };
            let mut color = self.config.color.sample(particle.normalized_age());
            let alpha = color.w;
            let mut side = view.any_orthonormal_vector();
            for i in 0..ring.len {
                let center = point(i);
                let tangent = point((i + 1).min(ring.len - 1)) - point(i.saturating_sub(1));
                side = view.cross(tangent).try_normalize().unwrap_or(side);
                let t = i as f32 / (ring.len - 1) as f32;
                let offset = side * (0.5 * buf.width * (0.15 + 0.85 * t));
                color.w = alpha * t;
                let v = mesh.vertices.len() as u32;
                mesh.vertices.push(RibbonVertex {
                    position: center + offset,
                    color,
                    uv: Vec2::new(t, 0.0),
                });
                mesh.vertices.push(RibbonVertex {
                    position: center - offset,
                    color,
                    uv: Vec2::new(t, 1.0),
                });
                if i > 0 {
                    mesh.indices
                        .extend_from_slice(&[v - 2, v - 1, v, v, v - 1, v + 1]);
                }
            }
        }
        Ok(())
    }
}
