//! Visual-only emitters run on fixed ticks. Headless navigation and replay
//! verification never need a graphics device or a particle pool.
use super::*;
use kestrel::{
    draw2d::{Filter, TextureId},
    geometry::Image,
    particles::{
        BlendMode, Curve, Direction, EmitterConfig, Gradient, ParticleError, Range, Shape, Space,
        Transform,
    },
    project::{DT, NodeId, ParticlePreset, ParticleStyle, Simulation},
};
use std::f32::consts::TAU;

fn config(s: ParticleStyle, flat: bool) -> Result<EmitterConfig, ParticleError> {
    use ParticlePreset::*;
    let up = if flat { Vec3::NEG_Y } else { Vec3::Y };
    let axis = match s.preset {
        Snow => -up,
        Trail if flat => Vec3::NEG_X,
        Trail => Vec3::NEG_Z,
        _ => up,
    };
    let half = s.spread.to_radians();
    let direction = if flat {
        Direction::Arc {
            angle: axis.y.atan2(axis.x),
            spread: (2. * half).min(TAU),
        }
    } else {
        Direction::Cone {
            axis,
            half_angle: half.min(std::f32::consts::PI),
        }
    };
    let r = s.radius;
    let shape = match (s.preset, flat) {
        (Snow, true) => Shape::Line {
            start: -Vec3::X * r,
            end: Vec3::X * r,
        },
        (Snow, false) => Shape::Box {
            half_extents: vec3(r, 0., r),
        },
        (_, true) => Shape::Disk {
            inner_radius: 0.,
            radius: r,
        },
        (_, false) => Shape::Sphere {
            radius: r,
            surface: false,
        },
    };
    let (aspect, curve) = match s.preset {
        Flame => (
            vec2(0.84, 1.35),
            [(0., 0.7), (0.18, 1.15), (0.8, 0.45), (1., 0.05)],
        ),
        Smoke => (Vec2::ONE, [(0., 0.42), (0.2, 0.82), (0.7, 1.5), (1., 2.1)]),
        Trail => (
            vec2(1.5, 0.86),
            [(0., 1.), (0.2, 0.88), (0.75, 0.32), (1., 0.01)],
        ),
        Fireflies => (
            Vec2::ONE,
            [(0., 0.02), (0.25, 1.2), (0.8, 0.84), (1., 0.01)],
        ),
        Fountain => (
            vec2(1.36, 0.86),
            [(0., 0.54), (0.25, 1.), (0.8, 0.82), (1., 0.16)],
        ),
        Snow => (Vec2::ONE, [(0., 0.38), (0.1, 1.), (0.9, 1.), (1., 0.48)]),
    };
    let alpha = s.opacity;
    Ok(EmitterConfig {
        capacity: s.capacity(),
        rate: s.rate,
        space: if s.local { Space::Local } else { Space::World },
        direction,
        shape,
        aspect,
        size: Range::new(s.size * 0.55, s.size),
        speed: Range::new(s.speed * 0.76, s.speed),
        lifetime: Range::new(s.lifetime * 0.76, s.lifetime),
        size_over_life: Curve::new(curve)?,
        color: Gradient::new([
            (
                0.,
                s.color
                    .rgba(if matches!(s.preset, Fireflies | Smoke | Snow) {
                        0.
                    } else {
                        alpha
                    }),
            ),
            (0.13, s.color.rgba(alpha)),
            (0.73, s.fade.rgba(alpha * 0.65)),
            (1., s.fade.rgba(0.)),
        ])?,
        blend: if s.additive {
            BlendMode::Additive
        } else {
            BlendMode::Alpha
        },
        align_to_velocity: matches!(s.preset, Trail | Fountain),
        acceleration: -up * s.gravity,
        drag: if matches!(s.preset, Flame | Smoke) {
            0.46
        } else {
            0.
        },
        ..EmitterConfig::default()
    })
}

fn pose(model: Mat4, offset: Vec3) -> Transform {
    let x = model.x_axis.truncate().normalize_or(Vec3::X);
    let z = x.cross(model.y_axis.truncate()).normalize_or_zero();
    let rotation = if z.length_squared() > 0.9 {
        Quat::from_mat3(&kestrel::math::Mat3::from_cols(x, z.cross(x), z))
    } else {
        Quat::IDENTITY
    };
    Transform {
        translation: model.transform_point3(offset),
        rotation,
    }
}

struct Active {
    id: NodeId,
    offset: Vec3,
    fx: Emitter,
}

#[derive(Default)]
pub struct Effects {
    sources: Vec<Active>,
    soft_disc: Option<TextureId>,
    ready: bool,
}

impl Effects {
    pub fn clear(&mut self) {
        self.sources.clear();
        self.ready = false;
    }
    pub fn live_count(&self) -> usize {
        self.sources.iter().map(|s| s.fx.len()).sum()
    }
    pub fn advance(&mut self, sim: &Simulation) -> Result<(), ParticleError> {
        if !self.ready {
            self.sources.clear();
            for &(id, s) in &sim.emitters {
                if !s.enabled || s.rate == 0. {
                    continue;
                }
                let mut fx = Emitter::new(config(s, sim.environment.is_2d())?, u64::from(s.seed))?;
                let Some(node) = sim.object(id) else { continue };
                fx.set_transform(pose(node.model, s.offset))?;
                if node.visible && s.preset != ParticlePreset::Trail {
                    // Give ambient effects a populated first frame without an
                    // unbounded catch-up loop on a long-lived emitter.
                    let steps = (s.lifetime * 24.).ceil().min(36.) as u32;
                    for _ in 0..steps {
                        fx.update(s.lifetime / steps as f32)?;
                    }
                }
                self.sources.push(Active {
                    id,
                    offset: s.offset,
                    fx,
                });
            }
            self.ready = true;
        }
        for a in &mut self.sources {
            let Some(node) = sim.object(a.id) else {
                continue;
            };
            a.fx.set_emitting(node.visible);
            a.fx.set_transform(pose(node.model, a.offset))?;
            a.fx.update(DT)?;
        }
        Ok(())
    }
    pub fn render(&mut self, g: &mut Graphics, view: View) -> Result<(), String> {
        if self.sources.is_empty() {
            return Ok(());
        }
        if view.flat {
            if self.soft_disc.is_none() {
                let mut bytes = Vec::with_capacity(64 * 64 * 4);
                for y in 0..64 {
                    for x in 0..64 {
                        let p = (vec2(x as f32 + 0.5, y as f32 + 0.5) - Vec2::splat(32.)) / 32.;
                        let t = ((1. - p.length()) / 0.78).clamp(0., 1.);
                        bytes.extend([255, 255, 255, (255. * t * t * (3. - 2. * t)) as u8]);
                    }
                }
                let image = Image::new(64, 64, bytes).map_err(|e| e.to_string())?;
                self.soft_disc = Some(
                    g.upload_sprite(&image, Filter::Linear)
                        .map_err(|e| e.to_string())?,
                );
            }
            g.world2d
                .push_transform(view.camera2d().transform(view.size));
            for a in &self.sources {
                kestrel::effects::sprites(&mut g.world2d, &a.fx, self.soft_disc);
            }
            g.world2d.pop_transform();
        } else {
            for a in &self.sources {
                kestrel::effects::billboards(&mut g.scene, &g.camera, &a.fx, None, 0.78);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_presets_emit_repeatable_bounded_streams_in_both_dimensions() {
        let catalog = kestrel::project::describe();
        for name in catalog["particle_presets"].as_object().unwrap().keys() {
            for mode in ["2d", "3d"] {
                let doc = serde_json::json!({"name":"FX","version":1,"nodes":[{"id":1,"components":{
                    "world":{"mode":mode},"particles":{"preset":name,"seed":987}}}]});
                let project = Project::from_json(&doc.to_string()).unwrap();
                let mut fx = Effects::default();
                let mut samples = vec![];
                for _ in 0..2 {
                    for _ in 0..40 {
                        fx.advance(&project.simulation).unwrap();
                    }
                    assert!(fx.live_count() > 0);
                    let source = &fx.sources[0];
                    assert!(fx.live_count() <= source.fx.config().capacity);
                    samples.push(source.fx.billboards().collect::<Vec<_>>());
                    fx.clear();
                }
                assert_eq!(samples[0], samples[1]);
            }
        }
    }
}
