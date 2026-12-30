//! Embedded models and textures survive a round trip through scene JSON.
use super::*;
use kestrel::project::embedded::{Decoded, decode};
use kestrel::{
    draw2d::{Filter, TextureId},
    geometry::{Aabb, Ray},
    model::{ClipSample, Model},
    project::{Asset, Object, Simulation},
};
use std::collections::HashMap;
mod materials;

enum Resident {
    Model(Box<Model>),
    Sprite(TextureId, bool),
}
#[derive(Default)]
pub struct Resources {
    entries: HashMap<u32, (std::sync::Arc<Asset>, Option<Resident>)>,
    materials: materials::Cache,
    pub clean: bool,
}
impl Resources {
    pub fn sync(&mut self, g: &mut Graphics, sim: &Simulation) -> Result<(), String> {
        if self.clean {
            return Ok(());
        }
        self.materials.sync(g, sim)?;
        self.entries.retain(|id, (asset, item)| {
            let filter_matches = match item {
                Some(Resident::Sprite(_, nearest)) => {
                    *nearest
                        == sim
                            .object(*id)
                            .and_then(|o| o.sheet)
                            .is_some_and(|s| s.pixel_art)
                }
                _ => true,
            };
            let keep = filter_matches
                && sim
                    .object(*id)
                    .and_then(|o| o.asset.as_ref())
                    .is_some_and(|a| {
                        std::sync::Arc::ptr_eq(a, asset)
                            || a.format == asset.format && a.data == asset.data
                    });
            if !keep && let Some(item) = item.take() {
                match item {
                    Resident::Model(m) => m.destroy(g),
                    Resident::Sprite(id, _) => {
                        let _ = g.sprites.remove_texture(&mut *g.backend, id);
                    }
                }
            }
            keep
        });
        for o in sim.objects() {
            let Some(asset) = &o.asset else {
                continue;
            };
            if self.entries.contains_key(&o.id) {
                continue;
            }
            let gpu = match decode(asset)? {
                Decoded::Sprite(image) => {
                    let nearest = o.sheet.is_some_and(|s| s.pixel_art);
                    let filter = if nearest {
                        Filter::Nearest
                    } else {
                        Filter::Linear
                    };
                    Resident::Sprite(
                        g.upload_sprite(&image, filter).map_err(|e| e.to_string())?,
                        nearest,
                    )
                }
                Decoded::Model(scene) => Resident::Model(Box::new(
                    Model::upload(g, scene).map_err(|e| e.to_string())?,
                )),
            };
            self.entries.insert(o.id, (asset.clone(), Some(gpu)));
        }
        self.clean = true;
        Ok(())
    }
    pub fn material(&self, id: u32) -> Option<Material> {
        self.materials.material(id)
    }
    pub fn material_maps(&self) -> usize {
        self.materials.map_count()
    }
    pub fn sprite(&self, id: u32) -> Option<TextureId> {
        match self.entries.get(&id)?.1.as_ref()? {
            Resident::Sprite(t, _) => Some(*t),
            _ => None,
        }
    }
    pub fn bounds(&self, id: u32) -> Option<Aabb> {
        match self.entries.get(&id)?.1.as_ref()? {
            Resident::Model(m) => Some(m.bounds()),
            _ => None,
        }
    }
    pub fn pick(&self, o: &Object, ray: Ray, best: f32) -> Option<f32> {
        let b = self.bounds(o.id)?;
        ray.transformed(o.model.inverse())
            .hit_box(b, best)
            .map(|h| h.0)
    }
    pub fn draw_model(
        &mut self,
        g: &mut Graphics,
        o: &Object,
        model: Mat4,
        time: f32,
        unlit: bool,
    ) -> Result<(), String> {
        if let Some((_, Some(Resident::Model(m)))) = self.entries.get_mut(&o.id) {
            if !m.clips().is_empty() {
                let anim = o.animator.unwrap_or_default();
                let sample = |index: usize| -> Result<ClipSample, String> {
                    let clip = m.clips().get(index).ok_or("missing glTF clip")?;
                    Ok(ClipSample::new(
                        index,
                        anim.sample_time(time, clip.duration),
                    ))
                };
                let primary = sample(anim.clip)?;
                let secondary = anim.blend_clip.map(sample).transpose()?;
                m.sample_clips(g, Some(primary), secondary, anim.blend)
                    .map_err(|e| e.to_string())?;
            }
            let material = self.materials.material(o.id);
            let tint = if material.is_some() {
                Vec4::ONE
            } else {
                o.mesh.map_or(Vec4::ONE, |s| s.color.rgba(s.opacity))
            };
            m.draw_with_material(g, model, tint * o.tint.extend(1.), unlit, material);
        }
        Ok(())
    }
}
