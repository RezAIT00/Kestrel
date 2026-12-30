//! Serializable material overrides for procedural meshes and imported models.
//! A map set owns the expensive work. Scalar edits retain its shared images.
#[cfg(feature = "import")]
use crate::Error;
use crate::{Asset, Color, Result, require};
use glam::Vec2;
#[cfg(feature = "import")]
use kestrel_geometry::Image;
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};
#[cfg(feature = "import")]
mod pattern;
#[cfg(feature = "import")]
mod preview;

pub(crate) const MAX_TEXELS: usize = 16 * 1024 * 1024;
pub(crate) const MAX_SETS: usize = 96;
const SIDE: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialPattern {
    #[default]
    None,
    Checker,
    Panel,
    Brick,
    Wood,
    Basalt,
    Carbon,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceAlpha {
    #[default]
    Opaque,
    Mask,
    Blend,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct MaterialMaps {
    pub pattern: MaterialPattern,
    pub seed: u32,
    pub repeat: bool,
    pub pixel_art: bool,
    pub albedo: Option<Asset>,
    pub normal: Option<Asset>,
    pub metal_rough: Option<Asset>,
    pub emission: Option<Asset>,
    pub occlusion: Option<Asset>,
}
impl Default for MaterialMaps {
    fn default() -> Self {
        Self {
            pattern: MaterialPattern::None,
            seed: 1,
            repeat: true,
            pixel_art: false,
            albedo: None,
            normal: None,
            metal_rough: None,
            emission: None,
            occlusion: None,
        }
    }
}
impl MaterialMaps {
    pub fn slots(&self) -> [Option<&Asset>; 5] {
        [
            self.albedo.as_ref(),
            self.normal.as_ref(),
            self.metal_rough.as_ref(),
            self.emission.as_ref(),
            self.occlusion.as_ref(),
        ]
    }
    fn build(&self, budget: usize) -> Result<SurfaceImages> {
        let uses_pattern = self.pattern != MaterialPattern::None;
        let generated = if uses_pattern {
            self.slots().iter().filter(|s| s.is_none()).count() * SIDE * SIDE
        } else {
            0
        };
        require(
            generated <= budget,
            "material images exceed the scene texel budget",
        )?;
        #[cfg(feature = "import")]
        let mut images = if uses_pattern {
            pattern::bake(self.pattern, self.seed).map(Some)
        } else {
            Default::default()
        };
        #[cfg(feature = "import")]
        let mut texels = generated;
        for (i, slot) in self.slots().into_iter().enumerate() {
            let Some(asset) = slot else {
                continue;
            };
            require(
                matches!(asset.format.as_str(), "png" | "jpg" | "jpeg") && !asset.data.is_empty(),
                "material slots require inline PNG or JPEG images",
            )?;
            #[cfg(feature = "import")]
            {
                use base64::{Engine, engine::general_purpose::STANDARD};
                let bytes = STANDARD
                    .decode(&asset.data)
                    .map_err(|_| Error(format!("map {i} has invalid base64")))?;
                let image = kestrel_import::decode_image_bounded(&bytes, budget - texels)
                    .map_err(|e| Error(format!("material map {i}: {e}")))?;
                require(
                    image.width <= 4096 && image.height <= 4096,
                    "material image dimensions must be at most 4096 by 4096",
                )?;
                texels += image.rgba.len() / 4;
                images[i] = Some(image);
            }
            #[cfg(not(feature = "import"))]
            let _ = i;
        }
        #[cfg(not(feature = "import"))]
        let texels = generated;
        Ok(SurfaceImages {
            texels,
            #[cfg(feature = "import")]
            images,
        })
    }
}

/// A material override applies to every submesh of a model. Removing it
/// restores the source materials. UVs use the original mesh coordinates.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaterialStyle {
    pub color: Color,
    pub metallic: f32,
    pub roughness: f32,
    pub emission_color: Color,
    pub glow: f32,
    pub normal_scale: f32,
    pub uv_scale: Vec2,
    pub uv_offset: Vec2,
    pub opacity: f32,
    pub alpha: SurfaceAlpha,
    pub cutoff: f32,
    pub double_sided: bool,
    pub unlit: bool,
    pub cast: bool,
    pub receive: bool,
    pub maps: Arc<MaterialMaps>,
}
impl Default for MaterialStyle {
    fn default() -> Self {
        Self {
            color: Color::default(),
            metallic: 0.,
            roughness: 0.72,
            emission_color: Color::default(),
            glow: 0.,
            normal_scale: 1.,
            uv_scale: Vec2::ONE,
            uv_offset: Vec2::ZERO,
            opacity: 1.,
            alpha: SurfaceAlpha::Opaque,
            cutoff: 0.5,
            double_sided: false,
            unlit: false,
            cast: true,
            receive: true,
            maps: Arc::default(),
        }
    }
}
impl MaterialStyle {
    fn validate(&self) -> Result<()> {
        require(
            [self.opacity, self.metallic, self.roughness, self.cutoff]
                .into_iter()
                .all(|x| (0.0..=1.).contains(&x)),
            "opacity, metallic, roughness and cutoff must be in 0..1",
        )?;
        require(
            (0.0..=100.).contains(&self.glow) && (0.0..=8.).contains(&self.normal_scale),
            "glow must be 0..100 and normal scale 0..8",
        )?;
        require(
            self.uv_scale.is_finite()
                && self.uv_scale.abs().min_element() >= 0.0001
                && self.uv_scale.abs().max_element() <= 1024.
                && self.uv_offset.is_finite()
                && self.uv_offset.abs().max_element() <= 10000.,
            "UV scale needs nonzero axes up to 1024 and offsets within 10000",
        )
    }
}
#[derive(Debug)]
pub struct SurfaceImages {
    /// Total retained decoded pixels in this shared set.
    pub texels: usize,
    /// Albedo, tangent normal, metal/rough, emission and occlusion in order.
    #[cfg(feature = "import")]
    pub images: [Option<Image>; 5],
}
#[derive(Debug)]
pub struct Surface {
    pub style: MaterialStyle,
    pub textures: Arc<SurfaceImages>,
}

#[derive(Default)]
pub(crate) struct MapBank {
    sets: HashMap<Arc<MaterialMaps>, Arc<SurfaceImages>>,
    used: usize,
}
impl MapBank {
    pub fn material(
        &mut self,
        style: MaterialStyle,
        previous: Option<&MapBank>,
    ) -> Result<Arc<Surface>> {
        style.validate()?;
        let textures = match self.sets.get(&style.maps) {
            Some(images) => images.clone(),
            None => {
                require(
                    self.sets.len() < MAX_SETS,
                    "at most 96 distinct texture sets per scene",
                )?;
                let images = if let Some(cached) = previous.and_then(|b| b.sets.get(&style.maps)) {
                    cached.clone()
                } else {
                    Arc::new(style.maps.build(MAX_TEXELS - self.used)?)
                };
                self.used += images.texels;
                require(
                    self.used <= MAX_TEXELS,
                    "scene exceeds 16 million material texels",
                )?;
                self.sets.insert(style.maps.clone(), images.clone());
                images
            }
        };
        Ok(Arc::new(Surface { style, textures }))
    }
}

pub(crate) fn summary(value: &serde_json::Value) -> serde_json::Value {
    use serde_json::{Value, json};
    let mut result = value.clone();
    if let Some(maps) = result.get_mut("maps").and_then(Value::as_object_mut) {
        for slot in maps.values_mut() {
            if let Some(data) = slot.get("data").and_then(Value::as_str) {
                *slot = json!({"format":slot.get("format"),"encoded_bytes":data.len()});
            }
        }
    }
    result
}
