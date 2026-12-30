#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod gltf;
mod image;
mod obj;

use glam::{Mat4, Vec3, Vec4};
pub use kestrel_geometry::{Image, Mesh, Vertex};
use std::{error, fmt};

pub use gltf::{import_gltf, import_gltf_with};
pub use image::{decode_image, decode_image_bounded};
pub use obj::{import_obj, import_obj_with};

/// Indices refer to the corresponding vectors in this scene. Meshes are in local space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub meshes: Vec<ImportedMesh>,
    pub materials: Vec<Material>,
    pub images: Vec<Image>,
    /// Includes nodes outside the selected scene for stable glTF indices.
    pub nodes: Vec<Node>,
    /// Top-level nodes of the default scene (first scene if unspecified).
    pub roots: Vec<usize>,
    pub skins: Vec<Skin>,
    pub animations: Vec<Animation>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedMesh {
    pub name: String,
    pub primitives: Vec<Primitive>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Primitive {
    pub mesh: Mesh,
    pub material: Option<usize>,
    /// One entry per vertex, or empty if the primitive has no skin attributes.
    pub influences: Vec<Influence>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Influence {
    /// Indices into the skin's joint palette.
    pub joints: [u16; 4],
    pub weights: Vec4,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub children: Vec<usize>,
    pub local_transform: Mat4,
    /// Rest pose. Recompute after editing local transforms or applying animation.
    pub world_transform: Mat4,
}

/// All texture references index `Scene::images` directly and use UV set zero.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub base_color: Vec4,
    pub base_color_texture: Option<usize>,
    pub metallic: f32,
    pub roughness: f32,
    pub metallic_roughness_texture: Option<usize>,
    pub emissive: Vec3,
    pub emissive_texture: Option<usize>,
    pub normal_texture: Option<usize>,
    pub occlusion_texture: Option<usize>,
    pub double_sided: bool,
    pub alpha_mode: AlphaMode,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_color: Vec4::ONE,
            base_color_texture: None,
            metallic: 1.0,
            roughness: 1.0,
            metallic_roughness_texture: None,
            emissive: Vec3::ZERO,
            emissive_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            double_sided: false,
            alpha_mode: AlphaMode::Opaque,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask { cutoff: f32 },
    Blend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub name: String,
    pub skeleton: Option<usize>,
    /// Node indices in palette order.
    pub joints: Vec<usize>,
    pub inverse_bind_matrices: Vec<Mat4>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<Channel>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub node: usize,
    pub property: Property,
    pub interpolation: Interpolation,
    /// Strictly increasing seconds.
    pub times: Vec<f32>,
    /// Rotations use xyzw. Translation/scale use xyz and a zero w.
    /// Cubic splines store [in tangent, value, out tangent] for each time.
    pub values: Vec<Vec4>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    Translation,
    Rotation,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    Step,
    CubicSpline,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum ImportError {
    Json(serde_json::Error),
    Invalid(&'static str),
    Bounds(&'static str),
    Limit(&'static str),
    Unsupported(&'static str),
    MissingResource(String),
    Image(String),
    Obj { line: usize, message: &'static str },
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "glTF JSON error: {err}"),
            Self::Invalid(what) => write!(f, "invalid {what}"),
            Self::Bounds(what) => write!(f, "{what} out of bounds"),
            Self::Limit(what) => write!(f, "{what} exceeds import limit"),
            Self::Unsupported(what) => write!(f, "unsupported {what}"),
            Self::MissingResource(uri) => write!(f, "missing resource {uri:?}"),
            Self::Image(message) => write!(f, "image decode failed: {message}"),
            Self::Obj { line, message } => write!(f, "OBJ/MTL line {line}: {message}"),
        }
    }
}

impl error::Error for ImportError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            _ => None,
        }
    }
}

type Result<T> = std::result::Result<T, ImportError>;
type Resolver<'a> = dyn FnMut(&str) -> Option<Vec<u8>> + 'a;

// Aggregate budgets also cover amplification by assets reusing a single accessor.
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_VERTICES: usize = 2_000_000;
const MAX_INDICES: usize = 12_000_000;
const MAX_PIXELS: usize = 32 * 1024 * 1024;
const MAX_ITEMS: usize = 100_000;

struct Budget {
    bytes: usize,
    resources: usize,
    image_bytes: usize,
    images: usize,
    vertices: usize,
    indices: usize,
    pixels: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            bytes: MAX_BYTES,
            resources: 4096,
            image_bytes: MAX_BYTES,
            images: 4096,
            vertices: MAX_VERTICES,
            indices: MAX_INDICES,
            pixels: MAX_PIXELS,
        }
    }
}

fn spend(left: &mut usize, amount: usize, what: &'static str) -> Result<()> {
    *left = left.checked_sub(amount).ok_or(ImportError::Limit(what))?;
    Ok(())
}

fn resolve(uri: &str, resolver: &mut Resolver<'_>, budget: &mut Budget) -> Result<Vec<u8>> {
    if uri.is_empty() || uri.len() > 8192 || uri.contains('\0') {
        return Err(ImportError::Invalid("resource URI"));
    }
    spend(&mut budget.resources, 1, "external resource count")?;
    let bytes = resolver(uri).ok_or_else(|| ImportError::MissingResource(uri.into()))?;
    spend(&mut budget.bytes, bytes.len(), "external bytes")?;
    Ok(bytes)
}

/// Area-weighted normals for vertices without explicit normals. Use precise
/// differences even at large coordinates. Give isolated vertices a finite normal.
fn generate_normals(mesh: &mut Mesh) {
    let mut sums = vec![glam::DVec3::ZERO; mesh.vertices.len()];
    for tri in mesh.indices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| i as usize);
        let pa = mesh.vertices[a].position.as_dvec3();
        let ab = mesh.vertices[b].position.as_dvec3() - pa;
        let ac = mesh.vertices[c].position.as_dvec3() - pa;
        let normal = ab.cross(ac);
        for i in [a, b, c] {
            sums[i] += normal;
        }
    }
    for (vertex, normal) in mesh.vertices.iter_mut().zip(sums) {
        if vertex.normal == Vec3::ZERO {
            vertex.normal = normal.try_normalize().map_or(Vec3::Y, |n| n.as_vec3());
        }
    }
}
