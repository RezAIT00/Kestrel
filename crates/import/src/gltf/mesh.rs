use super::{Data, accessor::Encoding, schema};
use crate::{
    Budget, ImportError as Error, ImportedMesh, Influence, MAX_ITEMS, Mesh, Primitive, Result,
    Vertex, generate_normals, spend,
};
use glam::{Vec2, Vec3, Vec4};

pub(super) fn meshes(
    meshes: Vec<schema::Mesh>,
    data: &Data<'_>,
    budget: &mut Budget,
    material_count: usize,
) -> Result<Vec<ImportedMesh>> {
    let mut remaining = MAX_ITEMS;
    meshes
        .into_iter()
        .map(|m| {
            if m.primitives.is_empty() {
                return Err(Error::Invalid("empty mesh"));
            }
            spend(&mut remaining, m.primitives.len(), "primitive count")?;
            let primitives = m
                .primitives
                .into_iter()
                .map(|p| {
                    if p.material.is_some_and(|id| id >= material_count) {
                        return Err(Error::Bounds("material index"));
                    }
                    primitive(p, data, budget)
                })
                .collect::<Result<_>>()?;
            Ok(ImportedMesh {
                name: m.name,
                primitives,
            })
        })
        .collect()
}

fn matching<I: ExactSizeIterator>(it: I, count: usize) -> Result<I> {
    if it.len() != count {
        return Err(Error::Invalid("mismatched vertex attribute counts"));
    }
    Ok(it)
}

fn primitive(p: schema::Primitive, data: &Data<'_>, budget: &mut Budget) -> Result<Primitive> {
    if p.targets.is_some() {
        return Err(Error::Unsupported("morph targets"));
    }
    let a = p.attributes;
    let positions = data.floats::<3>(a.position, Encoding::Float)?;
    let n = positions.len();
    spend(&mut budget.vertices, n, "vertices")?;
    let mode = p.mode.unwrap_or(4);
    let indices = match p.indices {
        Some(id) => triangles(data.indices(id)?, mode, n, budget)?,
        None => triangles(0..n as u32, mode, n, budget)?,
    };
    let mut vertices = Vec::with_capacity(n);
    for pos in positions {
        vertices.push(Vertex::new(Vec3::from_array(pos?), Vec3::ZERO, Vec2::ZERO));
    }
    if let Some(id) = a.normal {
        let normals = matching(data.floats::<3>(id, Encoding::Float)?, n)?;
        for (vertex, normal) in vertices.iter_mut().zip(normals) {
            vertex.normal = Vec3::from_array(normal?)
                .try_normalize()
                .ok_or(Error::Invalid("vertex normal"))?;
        }
    }
    if let Some(id) = a.uv {
        let uv = matching(data.floats::<2>(id, Encoding::FloatOrUnorm)?, n)?;
        for (vertex, value) in vertices.iter_mut().zip(uv) {
            vertex.uv = Vec2::from_array(value?);
        }
    }
    if let Some(id) = a.color {
        if data.is_rgb(id)? {
            let colors = matching(data.floats::<3>(id, Encoding::FloatOrUnorm)?, n)?;
            for (vertex, color) in vertices.iter_mut().zip(colors) {
                vertex.color = Vec3::from_array(color?).extend(1.);
            }
        } else {
            let colors = matching(data.floats::<4>(id, Encoding::FloatOrUnorm)?, n)?;
            for (vertex, color) in vertices.iter_mut().zip(colors) {
                vertex.color = Vec4::from_array(color?);
            }
        }
        if vertices
            .iter()
            .any(|v| v.color.min_element() < 0. || v.color.max_element() > 1.)
        {
            return Err(Error::Invalid("vertex color"));
        }
    }
    if let Some(id) = a.tangent {
        let tangents = matching(data.floats::<4>(id, Encoding::Float)?, n)?;
        for (vertex, tangent) in vertices.iter_mut().zip(tangents) {
            let t = Vec4::from_array(tangent?);
            if t.w.abs() != 1. {
                return Err(Error::Invalid("tangent handedness"));
            }
            vertex.tangent = t
                .truncate()
                .try_normalize()
                .ok_or(Error::Invalid("tangent direction"))?
                .extend(t.w);
        }
    }
    if a.more_joints.is_some() || a.more_weights.is_some() {
        return Err(Error::Unsupported("more than four joint influences"));
    }
    let mut influences = Vec::new();
    match (a.joints, a.weights) {
        (None, None) => (),
        (Some(joints), Some(weights)) => {
            let joints = matching(data.joints(joints)?, n)?;
            let weights = matching(data.floats::<4>(weights, Encoding::FloatOrUnorm)?, n)?;
            influences.reserve(n);
            for (joints, weights) in joints.zip(weights) {
                let weights = Vec4::from_array(weights?);
                let sum = weights.element_sum();
                if weights.min_element() < 0. || weights.max_element() > 1. || sum <= 0. {
                    return Err(Error::Invalid("joint weights"));
                }
                influences.push(Influence {
                    joints,
                    weights: weights / sum,
                });
            }
        }
        _ => return Err(Error::Invalid("unpaired skin attributes")),
    }
    let mut mesh = Mesh::new(vertices, indices);
    if a.normal.is_none() {
        generate_normals(&mut mesh);
    }
    if a.uv.is_some() && a.tangent.is_none() {
        mesh.recalculate_tangents()
            .map_err(|_| Error::Invalid("mesh attributes"))?;
    }
    Ok(Primitive {
        mesh,
        influences,
        material: p.material,
    })
}

// Expand strips and fans directly into the final index buffer.
fn triangles(
    input: impl ExactSizeIterator<Item = u32>,
    mode: u32,
    n: usize,
    budget: &mut Budget,
) -> Result<Vec<u32>> {
    let count = input.len();
    if count < 3 {
        return Err(Error::Invalid("incomplete triangle"));
    }
    let len = match mode {
        4 if count.is_multiple_of(3) => count,
        4 => return Err(Error::Invalid("triangle index count")),
        5 | 6 => (count - 2) * 3,
        _ => return Err(Error::Unsupported("non-triangle primitive mode")),
    };
    spend(&mut budget.indices, len, "triangle indices")?;
    let mut indices = Vec::with_capacity(len);
    let (mut a, mut b) = (0, 0);
    for (i, c) in input.enumerate() {
        if c as usize >= n {
            return Err(Error::Bounds("vertex index"));
        }
        if mode == 4 {
            indices.push(c);
        } else if i == 0 {
            a = c;
        } else {
            if i >= 2 {
                if mode == 5 && i % 2 != 0 {
                    indices.extend([b, a, c]);
                } else {
                    indices.extend([a, b, c]);
                }
                if mode == 5 {
                    a = b;
                }
            }
            b = c;
        }
    }
    Ok(indices)
}
