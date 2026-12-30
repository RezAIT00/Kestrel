//! Compact CPU swatch for an editor inspector, independent of camera,
//! viewport lighting, object size and the availability of a graphics device.
use super::{Image, Surface, SurfaceAlpha};
use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{Vec2, Vec3, Vec4, vec2, vec3};
use serde_json::{Value, json};

const SIZE: usize = 104;
fn texel(image: &Image, uv: Vec2, repeat: bool) -> Vec4 {
    let uv = if repeat && image.width.is_power_of_two() && image.height.is_power_of_two() {
        uv - uv.floor()
    } else {
        uv.clamp(Vec2::ZERO, Vec2::ONE)
    };
    let x = ((uv.x * image.width as f32) as u32).min(image.width - 1);
    let y = ((uv.y * image.height as f32) as u32).min(image.height - 1);
    let i = ((y * image.width + x) * 4) as usize;
    let p = &image.rgba[i..i + 4];
    Vec4::new(p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32) / 255.
}
impl Surface {
    /// Return a base64 RGBA8 sphere preview and per-slot dimensions.
    pub fn swatch(&self) -> Value {
        let mut pixels = vec![0; SIZE * SIZE * 4];
        for y in 0..SIZE {
            for x in 0..SIZE {
                let pos =
                    (vec2(x as f32, y as f32) + Vec2::splat(0.5)) * (2. / SIZE as f32) - Vec2::ONE;
                let rr = pos.length_squared();
                if rr > 1. {
                    continue;
                }
                let n = vec3(pos.x, -pos.y, (1. - rr).sqrt());
                let result = self.shade(n);
                let i = (y * SIZE + x) * 4;
                pixels[i..i + 4]
                    .copy_from_slice(&(result * 255.).round().to_array().map(|c| c as u8));
            }
        }
        let slots = self
            .textures
            .images
            .iter()
            .map(|i| i.as_ref().map(|image| [image.width, image.height]))
            .collect::<Vec<_>>();
        json!({"size":SIZE,"rgba":STANDARD.encode(pixels),"slots":slots,"texels":self.textures.texels})
    }
    fn shade(&self, n: Vec3) -> Vec4 {
        let s = &self.style;
        let uv = vec2(
            0.5 + 0.5 * n.x.atan2(n.z) / std::f32::consts::PI,
            0.5 - n.y.asin() / std::f32::consts::PI,
        ) * s.uv_scale
            + s.uv_offset;
        let sample = |i: usize, default: Vec4| {
            self.textures.images[i]
                .as_ref()
                .map_or(default, |im| texel(im, uv, s.maps.repeat))
        };
        let base = sample(0, Vec4::ONE) * s.color.rgba(s.opacity);
        let alpha = match s.alpha {
            SurfaceAlpha::Mask => {
                if base.w < s.cutoff {
                    0.
                } else {
                    1.
                }
            }
            SurfaceAlpha::Blend => base.w,
            SurfaceAlpha::Opaque => 1.,
        };
        let emit = sample(3, Vec4::ONE).truncate().powf(2.2) * s.emission_color.0 * s.glow;
        if s.unlit {
            return (base.truncate() + emit).extend(alpha);
        }
        let t = vec3(n.z, 0., -n.x).normalize_or(Vec3::X);
        let b = n.cross(t);
        let normal = sample(1, Vec4::new(0.5, 0.5, 1., 1.)).truncate() * 2. - Vec3::ONE;
        let v = (normal.z * n + s.normal_scale * (normal.x * t + normal.y * b)).normalize_or(n);
        let orm = sample(2, Vec4::ONE);
        let metal = orm.z * s.metallic;
        let rough = (orm.y * s.roughness).max(0.055);
        let ao = sample(4, Vec4::ONE).x;
        let albedo = base.truncate().powf(2.2);
        let light = vec3(-0.58, 0.72, 0.56).normalize();
        let h = (light + Vec3::Z).normalize();
        let r = v.dot(h).max(0.).powf(4. + 2. / rough.powi(2));
        let fresnel = Vec3::splat(0.04).lerp(albedo, metal);
        let rim = (1. - v.z.clamp(0., 1.)).powi(3) * vec3(0.3, 0.52, 0.83);
        let color = albedo * (1. - metal * 0.7) * (0.17 * ao + v.dot(light).max(0.) * 1.16)
            + fresnel * (r * (0.7 + 2.4 * (1. - rough)) + ao * 0.22)
            + rim * 0.8
            + emit;
        color.max(Vec3::ZERO).powf(1. / 2.2).extend(alpha)
    }
}
