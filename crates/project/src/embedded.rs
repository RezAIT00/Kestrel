//! Portable embedded files. The player, editor and authoring tools use the
//! same decoder before accepting a new resource into a document.
use crate::{Asset, AssetInfo, ClipInfo};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use glam::{Vec3, vec3};
use kestrel_geometry::{Aabb, Image};
use kestrel_import as import;

/// Decode on import or first playback. Keep decoded buffers out of the
/// simulation so planning and resetting do not allocate sample storage.
pub fn decode_wave(node: &crate::Node) -> Result<kestrel_audio::Sound, String> {
    let data = node
        .components
        .get("audio")
        .and_then(|v| v.get("data"))
        .and_then(|v| v.as_str())
        .ok_or("missing WAV data")?;
    if data.len() > 12 * 1024 * 1024 {
        return Err("WAV files are limited to 9 MiB".into());
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|e| format!("invalid WAV encoding: {e}"))?;
    kestrel_audio::Sound::from_wav(&bytes).map_err(|e| e.to_string())
}

pub enum Decoded {
    Model(import::Scene),
    Sprite(Image),
}
pub fn decode(asset: &Asset) -> Result<Decoded, String> {
    let raw = STANDARD
        .decode(&asset.data)
        .map_err(|e| format!("invalid asset encoding: {e}"))?;
    match asset.format.as_str() {
        "obj" => import::import_obj(&raw).map(Decoded::Model),
        "glb" | "gltf" => import::import_gltf(&raw).map(Decoded::Model),
        "png" | "jpg" | "jpeg" => import::decode_image(&raw).map(Decoded::Sprite),
        _ => return Err("unsupported asset type".into()),
    }
    .map_err(|e| e.to_string())
}
pub fn check_asset(asset: &Asset) -> Result<Vec3, String> {
    Ok(inspect_asset(asset)?.0)
}
pub fn inspect_asset(asset: &Asset) -> Result<(Vec3, AssetInfo), String> {
    match decode(asset)? {
        Decoded::Sprite(img) => Ok((
            vec3(img.width as f32 / img.height as f32, 1., 1.),
            AssetInfo::Image {
                width: img.width,
                height: img.height,
            },
        )),
        Decoded::Model(m) => {
            let mut bounds = None::<Aabb>;
            for n in &m.nodes {
                if let Some(mesh) = n.mesh {
                    for p in &m.meshes[mesh].primitives {
                        if let Some(b) = p.mesh.bounds() {
                            let b = b.transformed(n.world_transform);
                            bounds = Some(bounds.map_or(b, |a| a.union(b)));
                        }
                    }
                }
            }
            let size = bounds.ok_or("missing model geometry")?.size().max_element();
            let parts = m.meshes.iter().flat_map(|mesh| mesh.primitives.iter());
            let vertices = parts.clone().map(|p| p.mesh.vertices.len()).sum();
            let triangles = parts.map(|p| p.mesh.indices.len() / 3).sum();
            let clips = m
                .animations
                .iter()
                .map(|a| ClipInfo {
                    name: a.name.chars().take(120).collect(),
                    duration: a.duration,
                })
                .collect();
            let info = AssetInfo::Model {
                vertices,
                triangles,
                skins: m.skins.len(),
                clips,
            };
            Ok((
                Vec3::splat((2. / size.max(0.001)).clamp(0.001, 1000.)),
                info,
            ))
        }
    }
}
pub fn embedded(format: &str, bytes: &[u8]) -> Result<(Asset, Vec3), String> {
    if bytes.len() > 9 * 1024 * 1024 {
        return Err("embedded asset limit is 9 MiB".into());
    }
    let asset = Asset {
        format: format.to_ascii_lowercase(),
        data: STANDARD.encode(bytes),
    };
    let scale = check_asset(&asset)?;
    Ok((asset, scale))
}
