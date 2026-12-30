//! One GPU upload per unique decoded material set. Keep each Arc alive until
//! deletion so that a recycled allocation can never alias an old GPU handle.
use kestrel::{
    Graphics,
    draw3d::{AlphaMode, Material, TextureId, TextureOptions},
    project::{Simulation, Surface, SurfaceAlpha, SurfaceImages},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Cache {
    sets: HashMap<usize, Resident>,
    by_node: HashMap<u32, Material>,
}
struct Resident {
    _owner: Arc<SurfaceImages>,
    ids: [Option<TextureId>; 5],
}
fn key(source: &Surface) -> usize {
    Arc::as_ptr(&source.textures) as usize
}
impl Resident {
    fn upload(g: &mut Graphics, source: &Surface) -> Result<Self, String> {
        let settings = &source.style.maps;
        let sampler = TextureOptions {
            repeat: settings.repeat,
            nearest: settings.pixel_art,
            mipmaps: !settings.pixel_art,
        };
        let mut uploaded = Self {
            _owner: source.textures.clone(),
            ids: [None; 5],
        };
        for (i, image) in source.textures.images.iter().enumerate() {
            let Some(image) = image else {
                continue;
            };
            match g.scene.upload_texture_with(&mut *g.backend, image, sampler) {
                Ok(tex) => uploaded.ids[i] = Some(tex),
                Err(err) => {
                    uploaded.destroy(g);
                    return Err(err.to_string());
                }
            }
        }
        Ok(uploaded)
    }
    fn destroy(&self, g: &mut Graphics) {
        for id in self.ids.into_iter().flatten() {
            g.scene.remove_texture(&mut *g.backend, id);
        }
    }
    fn build(&self, source: &Surface) -> Material {
        let s = &source.style;
        let [
            base_color_map,
            normal_map,
            metallic_roughness_map,
            emissive_map,
            occlusion_map,
        ] = self.ids;
        Material {
            base_color: s.color.rgba(s.opacity),
            metallic: s.metallic,
            roughness: s.roughness,
            emissive: s.emission_color.0 * s.glow,
            base_color_map,
            normal_map,
            metallic_roughness_map,
            emissive_map,
            occlusion_map,
            normal_scale: s.normal_scale,
            uv_scale: s.uv_scale,
            uv_offset: s.uv_offset,
            alpha_mode: match s.alpha {
                SurfaceAlpha::Opaque => AlphaMode::Opaque,
                SurfaceAlpha::Mask => AlphaMode::Mask(s.cutoff),
                SurfaceAlpha::Blend => AlphaMode::Blend,
            },
            double_sided: s.double_sided,
            unlit: s.unlit,
            cast_shadows: s.cast,
            receive_shadows: s.receive,
        }
    }
}
impl Cache {
    pub fn sync(&mut self, g: &mut Graphics, sim: &Simulation) -> Result<(), String> {
        let live: HashSet<_> = sim
            .objects()
            .filter_map(|o| o.material.as_deref().map(key))
            .collect();
        self.sets.retain(|id, set| {
            if live.contains(id) {
                true
            } else {
                set.destroy(g);
                false
            }
        });
        self.by_node.clear();
        for o in sim.objects() {
            let Some(source) = o.material.as_deref() else {
                continue;
            };
            let resident = match self.sets.entry(key(source)) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(Resident::upload(g, source)?)
                }
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            };
            self.by_node.insert(o.id, resident.build(source));
        }
        Ok(())
    }
    pub fn map_count(&self) -> usize {
        self.sets
            .values()
            .map(|m| m.ids.iter().flatten().count())
            .sum()
    }
    pub fn material(&self, id: u32) -> Option<Material> {
        self.by_node.get(&id).copied()
    }
}
