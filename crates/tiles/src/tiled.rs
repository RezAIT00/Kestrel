//! Tiled JSON adapter for orthogonal/isometric tile layers. Uses numeric arrays,
//! never reads files, and strips all four flag bits before converting GIDs to
//! zero-based IDs. See [Tiled GIDs](https://doc.mapeditor.org/en/stable/reference/global-tile-ids/)
//! and the [JSON schema](https://doc.mapeditor.org/en/stable/reference/json-map-format/).
use crate::{Atlas, Flip, Frame, Grid, Layer, Sheet, Tile, TileError, TileMap};
use glam::{IVec2, UVec2, Vec2, Vec4};
use serde_json::Value;
use std::{collections::HashSet, fmt};

const ID_MASK: u32 = 0x0fff_ffff;

#[derive(Debug)]
pub enum ImportError {
    Json(serde_json::Error),
    Invalid(&'static str),
    Unsupported(&'static str),
    Length { expected: u64, actual: usize },
    Tile(TileError),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "invalid Tiled JSON: {err}"),
            Self::Invalid(field) => write!(f, "missing or invalid Tiled {field}"),
            Self::Unsupported(feature) => write!(f, "unsupported Tiled {feature}"),
            Self::Length { expected, actual } => {
                write!(f, "expected {expected} Tiled cells, found {actual}")
            }
            Self::Tile(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for ImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            Self::Tile(err) => Some(err),
            _ => None,
        }
    }
}

impl From<TileError> for ImportError {
    fn from(err: TileError) -> Self {
        Self::Tile(err)
    }
}

type Result<T> = std::result::Result<T, ImportError>;
use ImportError::{Invalid, Unsupported};

/// Paths as authored, relative to the file containing the reference.
/// An unresolved external set has a `source` but no `image` or atlas sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tileset {
    pub first_id: u32,
    pub source: Option<String>,
    pub image: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TiledMap {
    pub map: TileMap,
    pub atlas: Atlas,
    pub tilesets: Vec<Tileset>,
    pub size: UVec2,
    pub infinite: bool,
}

/// Zero means empty. For other GIDs the ID is the unflagged GID minus one.
pub fn decode_gid(gid: u32) -> Option<Tile> {
    let id = (gid & ID_MASK).checked_sub(1)?;
    Some(Tile::new(id).with_flip(Flip {
        horizontal: gid & 0x8000_0000 != 0,
        vertical: gid & 0x4000_0000 != 0,
        diagonal: gid & 0x2000_0000 != 0,
    }))
}

/// Import embedded regular sheets and preserve external references.
pub fn from_json(json: &str) -> Result<TiledMap> {
    from_json_with(json, |_| None)
}

/// Resolve external JSON tilesets from caller-provided text. Returning `None`
/// leaves a reference unresolved. Images remain the caller's responsibility.
pub fn from_json_with<'a>(
    json: &str,
    mut resolve: impl FnMut(&str) -> Option<&'a str>,
) -> Result<TiledMap> {
    let root: Value = serde_json::from_str(json).map_err(ImportError::Json)?;
    let infinite = boolean(&root, "infinite", false)?;
    let size = if infinite {
        UVec2::new(
            optional_uint(&root, "width", 0)?,
            optional_uint(&root, "height", 0)?,
        )
    } else {
        dimensions(&root)?
    };
    let tile_size = UVec2::new(uint(&root, "tilewidth")?, uint(&root, "tileheight")?);
    let grid = match string(&root, "orientation")? {
        "orthogonal" => Grid::orthogonal(tile_size.as_vec2())?,
        "isometric" => {
            // Tiled offsets diamond maps horizontally by half the projected height.
            let origin_x = (u64::from(size.y) * u64::from(tile_size.x) / 2) as f32;
            Grid::isometric(tile_size.as_vec2())?.with_origin(Vec2::new(origin_x, 0.0))?
        }
        _ => return Err(Unsupported("orientation")),
    };
    let mut out = TiledMap {
        map: TileMap::new(grid),
        atlas: Atlas::default(),
        tilesets: Vec::new(),
        size,
        infinite,
    };
    let mut solids = HashSet::new();
    for set in optional_array(&root, "tilesets")? {
        let gid = uint(set, "firstgid")?;
        if !(1..=ID_MASK).contains(&gid) {
            return Err(Invalid("firstgid"));
        }
        let first_id = gid - 1;
        let source = set
            .get("source")
            .map(|_| string(set, "source").map(str::to_owned))
            .transpose()?;
        let image = if let Some(path) = &source {
            if let Some(text) = resolve(path) {
                let resolved = serde_json::from_str(text).map_err(ImportError::Json)?;
                Some(load_sheet(
                    &mut out.atlas,
                    &mut solids,
                    first_id,
                    &resolved,
                )?)
            } else {
                None
            }
        } else {
            Some(load_sheet(&mut out.atlas, &mut solids, first_id, set)?)
        };
        out.tilesets.push(Tileset {
            first_id,
            source,
            image,
        });
    }
    out.tilesets.sort_unstable_by_key(|s| s.first_id);
    for pair in out.tilesets.windows(2) {
        if pair[0].first_id == pair[1].first_id
            || out
                .atlas
                .sheet_for(pair[1].first_id)
                .is_some_and(|(first, _)| first < pair[1].first_id)
        {
            return Err(Invalid("overlapping tilesets"));
        }
    }
    let style = Style {
        visible: true,
        offset: Vec2::ZERO,
        tint: Vec4::ONE,
    };
    load_layers(&root, &mut out, &solids, style)?;
    Ok(out)
}

fn load_sheet(
    atlas: &mut Atlas,
    solids: &mut HashSet<u32>,
    first: u32,
    set: &Value,
) -> Result<String> {
    let image = set
        .get("image")
        .ok_or(Unsupported("image collection tileset"))?;
    let image = image.as_str().ok_or(Invalid("image"))?;
    let sheet = Sheet::with_padding(
        UVec2::new(uint(set, "imagewidth")?, uint(set, "imageheight")?),
        UVec2::new(uint(set, "tilewidth")?, uint(set, "tileheight")?),
        optional_uint(set, "margin", 0)?,
        optional_uint(set, "spacing", 0)?,
    )?;
    let sheet = sheet.with_count(optional_uint(set, "tilecount", sheet.count())?)?;
    if sheet.count() > ID_MASK - first
        || optional_uint(set, "columns", sheet.columns())? != sheet.columns()
    {
        return Err(Invalid("tileset extent"));
    }
    atlas.insert(first, sheet)?;
    let global = |local: u32| {
        if local >= sheet.count() {
            Err(Invalid("local tile ID"))
        } else {
            Ok(first + local)
        }
    };
    for tile in optional_array(set, "tiles")? {
        let id = global(uint(tile, "id")?)?;
        if solid(tile)? {
            solids.insert(id);
        }
        if let Some(frames) = tile.get("animation") {
            let mut animation = Vec::new();
            for frame in frames.as_array().ok_or(Invalid("animation"))? {
                let id = global(uint(frame, "tileid")?)?;
                animation.push(Frame::new(id, uint(frame, "duration")? as f32 / 1000.0));
            }
            atlas.set_animation(id, &animation)?;
        }
    }
    Ok(image.to_owned())
}

#[derive(Clone, Copy)]
struct Style {
    visible: bool,
    tint: Vec4,
    offset: Vec2,
}

impl Style {
    fn child(mut self, value: &Value) -> Result<Self> {
        self.visible &= boolean(value, "visible", true)?;
        self.offset += Vec2::new(
            number(value, "offsetx", 0.0)?,
            number(value, "offsety", 0.0)?,
        );
        if !self.offset.is_finite() {
            return Err(Invalid("layer offset"));
        }
        let opacity = number(value, "opacity", 1.0)?;
        if !(0.0..=1.0).contains(&opacity) {
            return Err(Invalid("opacity"));
        }
        self.tint.w *= opacity;
        if let Some(color) = value.get("tintcolor") {
            let hex = color
                .as_str()
                .and_then(|s| s.strip_prefix('#'))
                .ok_or(Invalid("tintcolor"))?;
            if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(Invalid("tintcolor"));
            }
            let argb = u32::from_str_radix(hex, 16).map_err(|_| Invalid("tintcolor"))?;
            let [a, r, g, b] = argb.to_be_bytes();
            let alpha = if hex.len() == 6 { 255 } else { a };
            self.tint *= Vec4::new(r as f32, g as f32, b as f32, alpha as f32) / 255.0;
        }
        Ok(self)
    }
}

fn load_layers(
    parent: &Value,
    out: &mut TiledMap,
    solids: &HashSet<u32>,
    style: Style,
) -> Result<()> {
    for value in parent["layers"].as_array().ok_or(Invalid("layers"))? {
        match string(value, "type")? {
            "group" => {
                load_layers(value, out, solids, style.child(value)?)?;
                continue;
            }
            "tilelayer" => {}
            "imagelayer" | "objectgroup" => continue,
            _ => return Err(Unsupported("layer type")),
        }
        let style = style.child(value)?;
        let mut layer = Layer::new(
            value
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
        layer.visible = style.visible;
        layer.tint = style.tint;
        layer.offset = style.offset;
        let all_solid = solid(value)?;
        if value.get("encoding").is_some_and(|s| s != "csv" && s != "")
            || value.get("compression").is_some_and(|s| s != "")
        {
            return Err(Unsupported("encoded or compressed layer"));
        }
        if let Some(chunks) = value.get("chunks") {
            if value.get("data").is_some() {
                return Err(Invalid("simultaneous chunks and layer data"));
            }
            for chunk in chunks.as_array().ok_or(Invalid("chunks"))? {
                load_data(chunk, &mut layer, out, solids, all_solid)?;
            }
        } else {
            load_data(value, &mut layer, out, solids, all_solid)?;
        }
        out.map.layers.push(layer);
    }
    Ok(())
}

fn load_data(
    value: &Value,
    layer: &mut Layer,
    out: &TiledMap,
    solids: &HashSet<u32>,
    all_solid: bool,
) -> Result<()> {
    let size = dimensions(value)?;
    let data = value["data"]
        .as_array()
        .ok_or(Invalid("numeric tile data"))?;
    let expected = u64::from(size.x) * u64::from(size.y);
    if expected != data.len() as u64 {
        return Err(ImportError::Length {
            expected,
            actual: data.len(),
        });
    }
    let x = coordinate(value, "x")?;
    let y = coordinate(value, "y")?;
    if x + i64::from(size.x) - 1 > i64::from(i32::MAX)
        || y + i64::from(size.y) - 1 > i64::from(i32::MAX)
    {
        return Err(Invalid("cell coordinate range"));
    }
    for (index, raw) in data.iter().enumerate() {
        let gid = raw
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or(Invalid("GID"))?;
        let Some(mut tile) = decode_gid(gid) else {
            continue;
        };
        if !out.tilesets.is_empty() {
            let end = out.tilesets.partition_point(|set| set.first_id <= tile.id);
            if end == 0
                || (out.tilesets[end - 1].image.is_some() && out.atlas.sheet_for(tile.id).is_none())
            {
                return Err(Invalid("GID outside tileset"));
            }
        }
        tile.solid = all_solid || solids.contains(&tile.id);
        // The nonempty data and checked dimensions imply size.x is nonzero.
        let cx = x + (index % size.x as usize) as i64;
        let cy = y + (index / size.x as usize) as i64;
        if layer.set(IVec2::new(cx as i32, cy as i32), tile).is_some() {
            return Err(Invalid("overlapping chunk cells"));
        }
    }
    Ok(())
}

fn solid(value: &Value) -> Result<bool> {
    for property in optional_array(value, "properties")? {
        if property["name"] == "solid" {
            return property["value"].as_bool().ok_or(Invalid("solid property"));
        }
    }
    Ok(false)
}

fn dimensions(value: &Value) -> Result<UVec2> {
    Ok(UVec2::new(uint(value, "width")?, uint(value, "height")?))
}

fn uint(value: &Value, key: &'static str) -> Result<u32> {
    value[key]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or(Invalid(key))
}

fn optional_uint(value: &Value, key: &'static str, default: u32) -> Result<u32> {
    value.get(key).map_or(Ok(default), |_| uint(value, key))
}

fn coordinate(value: &Value, key: &'static str) -> Result<i64> {
    value.get(key).map_or(Ok(0), |v| {
        v.as_i64()
            .filter(|&x| i32::try_from(x).is_ok())
            .ok_or(Invalid(key))
    })
}

fn number(value: &Value, key: &'static str, default: f32) -> Result<f32> {
    value.get(key).map_or(Ok(default), |v| {
        v.as_f64()
            .map(|n| n as f32)
            .filter(|n| n.is_finite())
            .ok_or(Invalid(key))
    })
}

fn boolean(value: &Value, key: &'static str, default: bool) -> Result<bool> {
    value
        .get(key)
        .map_or(Ok(default), |v| v.as_bool().ok_or(Invalid(key)))
}

fn string<'a>(value: &'a Value, key: &'static str) -> Result<&'a str> {
    value[key].as_str().ok_or(Invalid(key))
}

fn optional_array<'a>(value: &'a Value, key: &'static str) -> Result<&'a [Value]> {
    value.get(key).map_or(Ok(&[]), |v| {
        v.as_array().map(Vec::as_slice).ok_or(Invalid(key))
    })
}
