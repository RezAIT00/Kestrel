//! A procedural field plus a compact ordered list of editable brush stamps.
//! Scene translations stay independent of the generated sample positions.
use crate::{Error, Node, Result, require};
use glam::{Mat4, Quat, UVec2, Vec2, Vec3, Vec3Swizzles};
use kestrel_terrain::{Brush, Generator, HeightField, Instance, MeshOptions, Preset, Scatter};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainPreset {
    #[default]
    Meadow,
    Alpine,
    Archipelago,
    Badlands,
}
impl From<TerrainPreset> for Preset {
    fn from(t: TerrainPreset) -> Self {
        match t {
            TerrainPreset::Meadow => Self::Meadow,
            TerrainPreset::Alpine => Self::Alpine,
            TerrainPreset::Archipelago => Self::Archipelago,
            TerrainPreset::Badlands => Self::Badlands,
        }
    }
}
/// Offset a root object's Y coordinate by the height beneath its XZ position.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ground {
    pub align: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SculptTool {
    Raise,
    Lower,
    Smooth,
    Flatten,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sculpt {
    pub tool: SculptTool,
    /// XZ coordinates relative to the centre of the field.
    pub at: Vec2,
    pub radius: f32,
    pub strength: f32,
    #[serde(default)]
    pub level: f32,
}

impl Sculpt {
    pub fn apply(self, field: &mut HeightField) -> Result<usize> {
        require(
            self.at.is_finite()
                && self.at.abs().max_element() <= 10000.
                && (0.01..=500.).contains(&self.radius)
                && (0.0..=1.).contains(&self.strength)
                && self.level.abs() <= 2000.,
            "invalid terrain brush parameters",
        )?;
        let op = match self.tool {
            SculptTool::Raise => Brush::Raise(self.strength),
            SculptTool::Lower => Brush::Raise(-self.strength),
            SculptTool::Smooth => Brush::Smooth(self.strength),
            SculptTool::Flatten => Brush::Flatten {
                height: self.level,
                strength: self.strength,
            },
        };
        field
            .apply_brush(self.at, self.radius, op)
            .map_err(|e| Error(e.to_string()))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Landscape {
    pub preset: TerrainPreset,
    pub seed: u32,
    pub cells: u32,
    pub spacing: f32,
    pub frequency: f32,
    pub height_scale: f32,
    pub erosion: u32,
    pub skirt: f32,
    pub water: bool,
    pub water_level: f32,
    pub foliage: f32,
    pub edits: Vec<Sculpt>,
}
impl Default for Landscape {
    fn default() -> Self {
        Self {
            preset: TerrainPreset::Meadow,
            seed: 42,
            cells: 64,
            spacing: 1.,
            frequency: 2.4,
            height_scale: 0.65,
            erosion: 1,
            skirt: 5.,
            water: true,
            water_level: 0.,
            foliage: 0.25,
            edits: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TerrainLayer {
    pub id: u32,
    pub visible: bool,
    pub translation: Vec3,
    pub config: Landscape,
    pub field: Arc<HeightField>,
}

impl TerrainLayer {
    pub(crate) fn new(n: &Node, config: Landscape) -> Result<Self> {
        let c = &config;
        require(
            (4..=192).contains(&c.cells)
                && (0.05..=16.).contains(&c.spacing)
                && (0.01..=128.).contains(&c.frequency)
                && (0.0..=12.).contains(&c.height_scale)
                && c.erosion <= 8
                && (0.0..=1000.).contains(&c.skirt)
                && c.water_level.abs() <= 1000.
                && (0.0..=1.).contains(&c.foliage),
            "invalid terrain dimensions, settings or foliage",
        )?;
        require(c.edits.len() <= 2048, "at most 2048 terrain brush stamps")?;
        let g = Generator::new(u64::from(c.seed), c.preset.into());
        let origin = Vec2::splat(-0.5 * c.cells as f32 * c.spacing);
        let mut field = HeightField::from_fn(UVec2::splat(c.cells + 1), origin, c.spacing, |p| {
            g.height_at(p * c.frequency) * c.height_scale
        })
        .map_err(|e| Error(e.to_string()))?;
        if c.erosion > 0 {
            field
                .erode(c.erosion, 0.55, 0.46)
                .map_err(|e| Error(e.to_string()))?;
        }
        let mut budget = 3_000_000u32;
        for stamp in &c.edits {
            let width = (2. * stamp.radius / c.spacing).ceil().min(c.cells as f32) as u32 + 3;
            budget = budget
                .checked_sub(width * width)
                .ok_or_else(|| Error("terrain brush work budget exceeded".into()))?;
            stamp.apply(&mut field)?;
        }
        let (lo, hi) = field.height_range();
        require(lo >= -4000. && hi <= 4000., "terrain height exceeds range")?;
        Ok(Self {
            id: n.id,
            visible: n.visible,
            translation: n.translation,
            config,
            field: Arc::new(field),
        })
    }
    pub fn options(&self) -> MeshOptions {
        let mut opts = Preset::from(self.config.preset).mesh_options();
        opts.skirt_depth = self.config.skirt;
        let amplitude = self.config.height_scale.max(0.1);
        opts.palette.tree_line *= amplitude;
        opts.palette.summit_line *= amplitude;
        opts
    }
    /// Decoration is rendered in batches. It has no physical colliders.
    pub fn scatter(&self) -> Result<Vec<Instance>> {
        let config = &self.config;
        if config.foliage <= 0. {
            return Ok(Vec::new());
        }
        let width = config.cells as f32 * config.spacing;
        self.field
            .scatter(Scatter {
                seed: u64::from(config.seed),
                spacing: (width / 36.).max(1.6),
                probability: config.foliage,
                min_height: if config.water {
                    config.water_level + 0.18
                } else {
                    -4000.
                },
                max_height: self
                    .options()
                    .palette
                    .tree_line
                    .max(config.water_level + 0.2)
                    * 1.28
                    + 2.,
                ..Default::default()
            })
            .map_err(|e| Error(e.to_string()))
    }
    pub fn height_at(&self, world_xz: Vec2) -> Option<f32> {
        self.field
            .height_at(world_xz - self.translation.xz())
            .map(|h| h + self.translation.y)
    }
    /// Apply the same terrain offset and orientation as runtime objects.
    pub fn snap(&self, model: Mat4, ground: Ground) -> Mat4 {
        if !self.visible {
            return model;
        }
        let pos = model.w_axis.truncate();
        let Some(sample) = self.field.sample(pos.xz() - self.translation.xz()) else {
            return model;
        };
        let mut out = if ground.align {
            Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, sample.normal)) * model
        } else {
            model
        };
        out.w_axis = model.w_axis;
        out.w_axis.y += sample.height + self.translation.y;
        out
    }
}
