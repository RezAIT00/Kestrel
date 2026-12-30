mod accessor;
mod mesh;
mod nodes;
mod schema;

use crate::{
    AlphaMode, Budget, ImportError as Error, MAX_BYTES, MAX_ITEMS, Material, Resolver, Result,
    Scene, image, resolve, spend,
};
use accessor::{Data, View};
use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{Vec3, Vec4};
use std::borrow::Cow;

/// Import glTF 2.0 JSON or GLB bytes containing all their own resources.
pub fn import_gltf(bytes: &[u8]) -> Result<Scene> {
    import_gltf_with(bytes, |_| None)
}

/// Import glTF 2.0 JSON or GLB. Non-data URIs go to the resolver unchanged.
/// Only resolve paths permitted by the application's resource policy.
pub fn import_gltf_with(
    bytes: &[u8],
    mut resolver: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Scene> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Limit("glTF bytes"));
    }
    let (json, bin) = if bytes.starts_with(b"glTF") {
        glb(bytes)?
    } else {
        (bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes), None)
    };
    check_metadata(json)?;
    let doc: schema::Document = serde_json::from_slice(json).map_err(Error::Json)?;
    if doc.images.len() > 4096 || doc.buffers.len() > 4096 {
        return Err(Error::Limit("glTF JSON metadata"));
    }
    if doc.asset.version != "2.0" || doc.asset.min_version.as_deref().is_some_and(|v| v != "2.0") {
        return Err(Error::Unsupported("glTF version"));
    }
    if !doc.extensions_required.is_empty() {
        return Err(Error::Unsupported("required glTF extension"));
    }
    if doc.nodes.len() > MAX_ITEMS
        || doc.meshes.len() > MAX_ITEMS
        || doc.accessors.len() > MAX_ITEMS
    {
        return Err(Error::Limit("glTF table length"));
    }
    let mut budget = Budget::default();
    let buffers = read_buffers(&doc.buffers, bin, &mut resolver, &mut budget)?;
    let views = doc
        .buffer_views
        .iter()
        .map(|v| View::new(v, &buffers))
        .collect::<Result<Vec<_>>>()?;
    let data = Data::new(&doc.accessors, &views)?;
    for texture in &doc.textures {
        get(&doc.images, texture.source, "texture source")?;
    }
    let materials = doc
        .materials
        .into_iter()
        .map(|m| material(m, &doc.textures))
        .collect::<Result<Vec<_>>>()?;
    let meshes = mesh::meshes(doc.meshes, &data, &mut budget, materials.len())?;
    let skins = nodes::skins(doc.skins, &data, doc.nodes.len())?;
    let animations = nodes::animations(doc.animations, &data, &doc.nodes)?;
    let (nodes, roots) = nodes::hierarchy(doc.nodes, doc.scenes, doc.scene, &meshes, &skins)?;
    let mut images = Vec::with_capacity(doc.images.len());
    for source in doc.images {
        let bytes = match (source.uri, source.buffer_view) {
            (Some(uri), None) => Cow::Owned(resource(&uri, &mut resolver, &mut budget)?),
            (None, Some(id)) => Cow::Borrowed(get(&views, id, "image bufferView")?.bytes),
            _ => return Err(Error::Invalid("image source")),
        };
        images.push(image::decode(&bytes, &mut budget)?);
    }
    Ok(Scene {
        meshes,
        materials,
        nodes,
        roots,
        skins,
        animations,
        images,
    })
}

// Cap expansion of JSON tables before deserialization, including flat index
// arrays. Only count structural bytes outside strings (URIs may contain commas).
fn check_metadata(json: &[u8]) -> Result<()> {
    if json.len() > 64 * 1024 * 1024 {
        return Err(Error::Limit("glTF JSON bytes"));
    }
    let mut containers = 4 * MAX_ITEMS;
    let mut separators = 4_000_000;
    let mut quoted = false;
    let mut bytes = json.iter();
    while let Some(&b) = bytes.next() {
        match b {
            b'"' => quoted = !quoted,
            b'\\' if quoted => {
                bytes.next();
            }
            b'{' | b'[' if !quoted => spend(&mut containers, 1, "JSON containers")?,
            b',' if !quoted => spend(&mut separators, 1, "JSON separators")?,
            _ => (),
        }
    }
    Ok(())
}

fn get<'a, T>(table: &'a [T], index: usize, what: &'static str) -> Result<&'a T> {
    table.get(index).ok_or(Error::Bounds(what))
}

fn glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    fn word(data: &mut &[u8]) -> Result<u32> {
        let (word, rest) = data
            .split_first_chunk::<4>()
            .ok_or(Error::Bounds("GLB header"))?;
        *data = rest;
        Ok(u32::from_le_bytes(*word))
    }
    let mut input = &bytes[4..];
    if word(&mut input)? != 2 {
        return Err(Error::Unsupported("GLB version"));
    }
    if word(&mut input)? as usize != bytes.len() {
        return Err(Error::Invalid("GLB length"));
    }
    let mut json = None;
    let mut bin = None;
    let mut index = 0;
    while !input.is_empty() {
        let length = word(&mut input)? as usize;
        let kind = word(&mut input)?.to_le_bytes();
        if !length.is_multiple_of(4) {
            return Err(Error::Invalid("GLB chunk alignment"));
        }
        let (chunk, rest) = input
            .split_at_checked(length)
            .ok_or(Error::Bounds("GLB chunk"))?;
        match (&kind, index) {
            (b"JSON", 0) => json = Some(chunk),
            (b"BIN\0", 1) => bin = Some(chunk),
            (_, 0) | (b"JSON" | b"BIN\0", _) => return Err(Error::Invalid("GLB chunk order")),
            _ => (), // Unknown chunk types must be ignored.
        }
        input = rest;
        index += 1;
    }
    Ok((json.ok_or(Error::Invalid("missing JSON chunk"))?, bin))
}

fn read_buffers<'a>(
    buffers: &[schema::Buffer],
    bin: Option<&'a [u8]>,
    resolver: &mut Resolver<'_>,
    budget: &mut Budget,
) -> Result<Vec<Cow<'a, [u8]>>> {
    let mut out = Vec::with_capacity(buffers.len());
    for (id, buffer) in buffers.iter().enumerate() {
        let len = buffer.byte_length;
        if len == 0 || len > MAX_BYTES {
            return Err(Error::Invalid("buffer byteLength"));
        }
        let data = match &buffer.uri {
            Some(uri) => {
                let mut bytes = resource(uri, resolver, budget)?;
                if bytes.len() < len {
                    return Err(Error::Bounds("buffer byteLength"));
                }
                bytes.truncate(len);
                Cow::Owned(bytes)
            }
            None if id == 0 => {
                let chunk = bin.ok_or(Error::Invalid("missing GLB binary chunk"))?;
                if !(len..=len + 3).contains(&chunk.len()) {
                    return Err(Error::Invalid("GLB binary chunk length"));
                }
                Cow::Borrowed(&chunk[..len])
            }
            None => return Err(Error::Invalid("missing buffer URI")),
        };
        out.push(data);
    }
    Ok(out)
}

fn resource(uri: &str, resolver: &mut Resolver<'_>, budget: &mut Budget) -> Result<Vec<u8>> {
    let Some(data) = uri.strip_prefix("data:") else {
        return resolve(uri, resolver, budget);
    };
    let (header, payload) = data.split_once(',').ok_or(Error::Invalid("data URI"))?;
    let payload = if payload.contains('%') {
        let mut bytes = Vec::with_capacity(payload.len());
        let mut it = payload.bytes();
        while let Some(b) = it.next() {
            if b == b'%' {
                let mut digit = || {
                    it.next()
                        .and_then(|c| (c as char).to_digit(16))
                        .ok_or(Error::Invalid("data URI escape"))
                };
                bytes.push((digit()? * 16 + digit()?) as u8);
            } else {
                bytes.push(b);
            }
        }
        Cow::Owned(bytes)
    } else {
        Cow::Borrowed(payload.as_bytes())
    };
    let bytes = if header.ends_with(";base64") {
        STANDARD
            .decode(payload)
            .map_err(|_| Error::Invalid("base64 data URI"))?
    } else {
        payload.into_owned()
    };
    spend(&mut budget.bytes, bytes.len(), "resource bytes")?;
    Ok(bytes)
}

fn material(m: schema::Material, textures: &[schema::Texture]) -> Result<Material> {
    let texture = |info: Option<schema::TextureInfo>| -> Result<Option<usize>> {
        let Some(info) = info else { return Ok(None) };
        if info.tex_coord != 0 {
            return Err(Error::Unsupported("nonzero texture coordinate set"));
        }
        Ok(Some(get(textures, info.index, "material texture")?.source))
    };
    let pbr = m.pbr_metallic_roughness;
    let base_color = pbr.base_color_factor.unwrap_or([1.; 4]);
    let metallic = pbr.metallic_factor.unwrap_or(1.);
    let roughness = pbr.roughness_factor.unwrap_or(1.);
    if !base_color
        .into_iter()
        .chain(m.emissive_factor)
        .chain([metallic, roughness])
        .all(|v| (0.0..=1.0).contains(&v))
    {
        return Err(Error::Invalid("material factor"));
    }
    let alpha_mode = match m.alpha_mode.as_deref().unwrap_or("OPAQUE") {
        "OPAQUE" => AlphaMode::Opaque,
        "BLEND" => AlphaMode::Blend,
        "MASK" => {
            let cutoff = m.alpha_cutoff.unwrap_or(0.5);
            if !cutoff.is_finite() || cutoff < 0. {
                return Err(Error::Invalid("alpha cutoff"));
            }
            AlphaMode::Mask { cutoff }
        }
        _ => return Err(Error::Invalid("alpha mode")),
    };
    Ok(Material {
        name: m.name,
        base_color: Vec4::from_array(base_color),
        base_color_texture: texture(pbr.base_color_texture)?,
        metallic,
        roughness,
        metallic_roughness_texture: texture(pbr.metallic_roughness_texture)?,
        emissive: Vec3::from_array(m.emissive_factor),
        emissive_texture: texture(m.emissive_texture)?,
        normal_texture: texture(m.normal_texture)?,
        occlusion_texture: texture(m.occlusion_texture)?,
        double_sided: m.double_sided,
        alpha_mode,
    })
}
