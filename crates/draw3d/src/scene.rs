use crate::{Camera3D, RenderError, TextureId};
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::cmp::Ordering;

/// Number of point lights shaded in a single pass. Extra lights are ignored.
pub const MAX_POINT_LIGHTS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AlphaMode {
    #[default]
    Opaque,
    /// Discard fragments whose combined alpha is below the given cutoff.
    Mask(f32),
    /// Straight-alpha, back-to-front source-over blending.
    Blend,
}

impl AlphaMode {
    pub(crate) fn cutoff(self) -> f32 {
        match self {
            Self::Opaque => -1.,
            Self::Blend => -2.,
            Self::Mask(t) => t,
        }
    }
}

/// The same material value can be copied into any number of submissions.
/// Base color and vertex tints are display RGB. Lighting is evaluated in linear RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub base_color: Vec4,
    pub metallic: f32,
    pub roughness: f32,
    /// Linear emission. Values above one are useful for glowing surfaces.
    pub emissive: Vec3,
    pub base_color_map: Option<TextureId>,
    /// Tangent-space +Y normal map.
    pub normal_map: Option<TextureId>,
    pub normal_scale: f32,
    /// Green multiplies roughness, blue multiplies metallic.
    pub metallic_roughness_map: Option<TextureId>,
    pub emissive_map: Option<TextureId>,
    /// Red multiplies indirect lighting.
    pub occlusion_map: Option<TextureId>,
    pub uv_scale: Vec2,
    pub uv_offset: Vec2,
    pub alpha_mode: AlphaMode,
    pub double_sided: bool,
    pub unlit: bool,
    pub cast_shadows: bool,
    pub receive_shadows: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            base_color: Vec4::ONE,
            metallic: 0.,
            roughness: 0.65,
            emissive: Vec3::ZERO,
            base_color_map: None,
            normal_map: None,
            normal_scale: 1.,
            metallic_roughness_map: None,
            emissive_map: None,
            occlusion_map: None,
            uv_scale: Vec2::ONE,
            uv_offset: Vec2::ZERO,
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
            unlit: false,
            cast_shadows: true,
            receive_shadows: true,
        }
    }
}

impl Material {
    pub fn color(base_color: Vec4) -> Self {
        Self {
            base_color,
            ..Default::default()
        }
    }

    pub fn textured(texture: TextureId) -> Self {
        Self {
            base_color_map: Some(texture),
            ..Default::default()
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.base_color.is_finite()
            && self.metallic.is_finite()
            && self.roughness.is_finite()
            && self.emissive.is_finite()
            && self.normal_scale.is_finite()
            && self.uv_scale.is_finite()
            && self.uv_offset.is_finite()
            && !matches!(self.alpha_mode, AlphaMode::Mask(t) if !(0.0..=1.0).contains(&t))
    }

    pub(crate) fn maps(&self) -> [Option<TextureId>; 5] {
        [
            self.base_color_map,
            self.normal_map,
            self.metallic_roughness_map,
            self.emissive_map,
            self.occlusion_map,
        ]
    }

    /// Exclude per-instance tint. Only alpha-tested casters need a texture
    /// or UV transform, so the shadow pass can merge more materials.
    pub(crate) fn batch_material(self, shadow_pass: bool) -> Self {
        if !shadow_pass {
            return Self {
                base_color: Vec4::ONE,
                cast_shadows: true,
                ..self
            };
        }
        let mut shadow = Self {
            double_sided: self.double_sided,
            ..Self::default()
        };
        if let AlphaMode::Mask(_) = self.alpha_mode {
            shadow.alpha_mode = self.alpha_mode;
            shadow.base_color_map = self.base_color_map;
            shadow.uv_scale = self.uv_scale;
            shadow.uv_offset = self.uv_offset;
        }
        shadow
    }

    pub(crate) fn compare(&self, other: &Self) -> Ordering {
        // A total ordering keeps equal materials adjacent without hash collisions.
        let key = |m: &Self| {
            let [x, y, z] = m.emissive.to_array();
            [
                x,
                y,
                z,
                m.metallic,
                m.roughness,
                m.normal_scale,
                m.uv_scale.x,
                m.uv_scale.y,
                m.uv_offset.x,
                m.uv_offset.y,
                m.alpha_mode.cutoff(),
            ]
            .map(|f| if f == 0. { 0 } else { f.to_bits() })
        };
        self.maps()
            .cmp(&other.maps())
            .then_with(|| self.unlit.cmp(&other.unlit))
            .then_with(|| self.receive_shadows.cmp(&other.receive_shadows))
            .then_with(|| self.double_sided.cmp(&other.double_sided))
            .then_with(|| key(self).cmp(&key(other)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionalLight {
    /// Direction of the rays, pointing from the sun toward the scene.
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            direction: Vec3::new(0.48, -1., -0.35).normalize(),
            color: Vec3::new(1., 0.93, 0.82),
            intensity: 3.2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    pub position: Vec3,
    pub color: Vec3,
    /// Radiant strength with inverse-square falloff and a smooth finite range.
    pub intensity: f32,
    pub range: f32,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            position: Vec3::Y,
            color: Vec3::ONE,
            intensity: 8.,
            range: 8.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// Display RGB at infinite distance. Match the pass clear color.
    pub color: Vec3,
    /// Inverse world units. Transmittance is exp(-(density * distance)^2).
    pub density: f32,
}

impl Default for Fog {
    fn default() -> Self {
        Self {
            color: Vec3::new(0.6, 0.72, 0.86),
            density: 0.015,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    /// Center of the region covered by the shadow map.
    pub center: Vec3,
    /// Half-width of the orthographic projection. Depth spans +/- twice this.
    pub radius: f32,
    /// Power of two from 16 to 4096. Must fit the device.
    pub resolution: u32,
    /// Normalized depth offset. A slope term is added by the shader.
    pub bias: f32,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self {
            center: Vec3::ZERO,
            radius: 24.,
            resolution: 1024,
            bias: 0.00035,
        }
    }
}

impl ShadowSettings {
    /// Texel-snapped light projection avoids subpixel crawl as the focus moves.
    pub fn view_projection(&self, direction: Vec3) -> Option<Mat4> {
        if !(16..=4096).contains(&self.resolution)
            || !self.resolution.is_power_of_two()
            || !self.center.is_finite()
            || !self.radius.is_finite()
            || self.radius <= 0.
            || !(0.0..=1.).contains(&self.bias)
        {
            return None;
        }
        let direction = direction.try_normalize()?;
        let camera = Camera3D::orthographic(
            Vec3::ZERO,
            direction,
            2. * self.radius,
            1.,
            -2. * self.radius,
            2. * self.radius,
        );
        let clip = camera.view_projection();
        let target = clip.transform_point3(self.center);
        let half_size = self.resolution as f32 * 0.5;
        let snapped = ((target.truncate() * half_size).round() / half_size).extend(target.z);
        let m = Mat4::from_translation(-snapped) * clip;
        m.is_finite().then_some(m)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    pub sun: DirectionalLight,
    /// Linear sky irradiance tint. The lower hemisphere gets a dimmer bounce.
    pub ambient: Vec3,
    /// First four lights in priority order.
    pub points: Vec<PointLight>,
    pub exposure: f32,
    pub fog: Option<Fog>,
    pub shadows: Option<ShadowSettings>,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            sun: DirectionalLight::default(),
            ambient: Vec3::new(0.29, 0.34, 0.43),
            points: Vec::new(),
            exposure: 1.,
            fog: None,
            shadows: None,
        }
    }
}

impl Lighting {
    pub(crate) fn validate(&self) -> Result<(), RenderError> {
        if !self.ambient.is_finite()
            || !self.exposure.is_finite()
            || self.exposure < 0.
            || self.sun.direction.try_normalize().is_none()
            || !valid_color(self.sun.color, self.sun.intensity)
            || self
                .fog
                .is_some_and(|f| !f.color.is_finite() || f.density < 0. || !f.density.is_finite())
            || self.points.iter().take(MAX_POINT_LIGHTS).any(|p| {
                !p.position.is_finite()
                    || !valid_color(p.color, p.intensity)
                    || !p.range.is_finite()
                    || p.range <= 0.
                    || !p.range.recip().is_finite()
            })
        {
            return Err(RenderError::InvalidLighting);
        }
        Ok(())
    }
}

fn valid_color(color: Vec3, intensity: f32) -> bool {
    intensity >= 0. && (color * intensity).is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_volume_is_centered_snapped_and_faces_down_sun_direction() {
        let base = ShadowSettings {
            center: Vec3::new(2., 6., -1.),
            radius: 16.,
            resolution: 512,
            ..Default::default()
        };
        let clip = base.view_projection(Vec3::NEG_Y).unwrap();
        assert!(
            clip.transform_point3(base.center)
                .abs_diff_eq(Vec3::ZERO, 1e-6)
        );
        let toward_light = clip.transform_point3(base.center + Vec3::Y * 32.);
        assert!(toward_light.abs_diff_eq(Vec3::NEG_Z, 1e-6));
        let shifted = ShadowSettings {
            center: base.center + Vec3::X * 0.01,
            ..base
        };
        assert_eq!(shifted.view_projection(Vec3::NEG_Y), Some(clip));
        let advanced = ShadowSettings {
            center: base.center + Vec3::X * 0.04,
            ..base
        };
        assert_ne!(advanced.view_projection(Vec3::NEG_Y), Some(clip));
    }

    #[test]
    fn invalid_light_parameters_are_rejected() {
        let settings = ShadowSettings::default();
        assert!(settings.view_projection(Vec3::ZERO).is_none());
        for bad in [
            ShadowSettings {
                resolution: 300,
                ..settings
            },
            ShadowSettings {
                radius: -1.,
                ..settings
            },
            ShadowSettings {
                bias: f32::NAN,
                ..settings
            },
            ShadowSettings {
                center: Vec3::INFINITY,
                ..settings
            },
        ] {
            assert!(bad.view_projection(Vec3::Y).is_none());
        }
        let lights = Lighting {
            points: vec![PointLight {
                range: 0.,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(lights.validate().is_err());
        let lights = Lighting {
            fog: Some(Fog {
                density: -1.,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(lights.validate().is_err());
    }
}
