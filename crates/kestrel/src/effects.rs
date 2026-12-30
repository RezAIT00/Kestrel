//! Particle submission to the 2D and 3D renderers.
#[cfg(feature = "2d")]
use crate::draw2d::{BlendMode, DrawList, Rect, Sprite, TextureId};
use crate::particles;

/// Submit an emitter in world units. All visible billboard geometry is
/// streamed in batches with a shared depth buffer for opaque occlusion.
#[cfg(feature = "3d")]
pub fn billboards(
    scene: &mut crate::draw3d::Renderer3D,
    camera: &crate::draw3d::Camera3D,
    emitter: &particles::Emitter,
    texture: Option<crate::draw3d::TextureId>,
    softness: f32,
) {
    use crate::draw3d::{Billboard, BillboardBlend};
    let view = camera.view();
    for p in emitter.billboards() {
        let v = view.transform_vector3(p.velocity);
        let angle = if p.align_to_velocity && (v.x != 0. || v.y != 0.) {
            v.y.atan2(v.x)
        } else {
            0.
        };
        scene.billboard(Billboard {
            position: p.position,
            size: p.size,
            rotation: p.rotation + angle,
            color: p.color,
            texture,
            uv_min: p.uv.min,
            uv_max: p.uv.max,
            softness,
            blend: match p.blend {
                particles::BlendMode::Alpha => BillboardBlend::Alpha,
                particles::BlendMode::Additive => BillboardBlend::Additive,
            },
        });
    }
}

/// Draw live XY particles in pool order, honoring atlas rectangles, velocity
/// alignment and blend mode. No per-particle heap allocations are required.
#[cfg(feature = "2d")]
pub fn sprites(list: &mut DrawList, emitter: &particles::Emitter, texture: Option<TextureId>) {
    let blend = list.blend();
    for p in emitter.sprites_2d() {
        list.set_blend(match p.blend {
            particles::BlendMode::Alpha => BlendMode::Alpha,
            particles::BlendMode::Additive => BlendMode::Additive,
        });
        if let Some(id) = texture {
            let min = p.position - p.size * 0.5;
            let uv = p.uv.max - p.uv.min;
            let sprite = Sprite::new(id, Rect::new(min.x, min.y, p.size.x, p.size.y))
                .with_uv(Rect::new(p.uv.min.x, p.uv.min.y, uv.x, uv.y))
                .with_rotation(p.rotation)
                .with_tint(p.color);
            list.sprite(sprite);
        } else {
            list.ellipse(p.position, p.size * 0.5, p.color);
        }
    }
    list.set_blend(blend);
}
