use super::*;
use kestrel::{
    project::{TerrainLayer, TerrainPreset},
    terrain::HeightField,
};
use std::sync::{Arc, Weak};

// A weak identity avoids hashing dense sample arrays every time a frame is
// drawn. The first brush edit detaches its draft from the persistent field.
pub(super) struct Resident {
    source: Weak<HeightField>,
    mesh: MeshId,
    bounds: Aabb,
    scatter: Vec<(Shape, Mat4)>,
    id: u32,
}
impl Resident {
    pub(super) fn bounds(&self, id: u32) -> Option<Aabb> {
        (id == self.id).then_some(self.bounds)
    }
}
impl Painter {
    pub(super) fn landscape(
        &mut self,
        g: &mut Graphics,
        layer: Option<&TerrainLayer>,
        origin: Mat4,
    ) -> Result<(), String> {
        let Some(t) = layer.filter(|t| t.visible) else {
            if let Some(old) = self.land.take() {
                g.scene.remove_mesh(&mut *g.backend, old.mesh);
            }
            return Ok(());
        };
        let current = Arc::downgrade(&t.field);
        if self
            .land
            .as_ref()
            .is_none_or(|r| !r.source.ptr_eq(&current))
        {
            let geometry = t.field.mesh(t.options()).map_err(|e| e.to_string())?;
            let (lo, hi) = t.field.height_range();
            let p = t.field.origin();
            let q = t.field.max();
            let bounds = Aabb {
                min: vec3(p.x, lo - t.config.skirt, p.y),
                max: vec3(q.x, hi, q.y),
            };
            let mut scatter = Vec::new();
            if t.config.foliage > 0. {
                for plant in t.scatter().map_err(|e| e.to_string())? {
                    let rock = t.config.preset == TerrainPreset::Badlands || plant.yaw < 1.05;
                    let (shape, scale) = if rock {
                        (Shape::Rock, 0.67)
                    } else {
                        (Shape::Pine, 1.)
                    };
                    self.ensure_shape(g, shape)?;
                    let m = Mat4::from_scale_rotation_translation(
                        Vec3::splat(plant.scale * scale),
                        Quat::from_rotation_y(plant.yaw),
                        plant.position - Vec3::Y * 0.065,
                    );
                    scatter.push((shape, m));
                }
            }
            if t.config.water {
                self.ensure_shape(g, Shape::Plane)?;
            }
            let mesh = if let Some(old) = &self.land {
                g.scene
                    .replace_mesh(&mut *g.backend, old.mesh, &geometry)
                    .map_err(|e| e.to_string())?;
                old.mesh
            } else {
                g.upload_mesh(&geometry).map_err(|e| e.to_string())?
            };
            self.land = Some(Resident {
                source: current,
                mesh,
                bounds,
                scatter,
                id: t.id,
            });
        }
        let land = self.land.as_ref().unwrap();
        let mat = Material {
            roughness: 0.94,
            unlit: self.unlit,
            ..Default::default()
        };
        g.scene.draw(land.mesh, origin, mat);
        for &(shape, model) in &land.scatter {
            g.scene.draw(self.shapes[&shape].id, origin * model, mat);
        }
        if t.config.water {
            let width = t.config.cells as f32 * t.config.spacing;
            let model = Mat4::from_scale_rotation_translation(
                vec3(width, 1., width),
                Quat::IDENTITY,
                Vec3::Y * t.config.water_level,
            );
            let water = Material {
                base_color: vec4(0.16, 0.74, 0.8, 0.69),
                metallic: 0.18,
                roughness: 0.24,
                alpha_mode: AlphaMode::Blend,
                double_sided: true,
                cast_shadows: false,
                unlit: self.unlit,
                ..Default::default()
            };
            g.scene
                .draw(self.shapes[&Shape::Plane].id, origin * model, water);
        }
        Ok(())
    }
}
