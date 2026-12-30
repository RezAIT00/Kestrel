use super::{Data, accessor::Encoding, get, schema};
use crate::{
    Animation, Channel, ImportError as Error, ImportedMesh, Interpolation, MAX_ITEMS, Node,
    Property, Result, Skin, spend,
};
use glam::{Mat4, Quat, Vec3, Vec4};
use std::collections::HashSet;

fn local(node: &schema::Node) -> Result<Mat4> {
    if let Some(values) = node.matrix {
        if node.translation.is_some() || node.rotation.is_some() || node.scale.is_some() {
            return Err(Error::Invalid("combined matrix and TRS"));
        }
        let matrix = Mat4::from_cols_array(&values);
        if matrix.row(3) != Vec4::W || !matrix.is_finite() {
            return Err(Error::Invalid("affine matrix"));
        }
        Ok(matrix)
    } else {
        let translation = Vec3::from_array(node.translation.unwrap_or([0.; 3]));
        let rotation = Vec4::from_array(node.rotation.unwrap_or([0., 0., 0., 1.]))
            .try_normalize()
            .ok_or(Error::Invalid("node rotation"))?;
        let scale = Vec3::from_array(node.scale.unwrap_or([1.; 3]));
        let transform = Mat4::from_scale_rotation_translation(
            scale,
            Quat::from_array(rotation.to_array()),
            translation,
        );
        if !transform.is_finite() {
            return Err(Error::Invalid("node transform"));
        }
        Ok(transform)
    }
}

pub(super) fn hierarchy(
    source: Vec<schema::Node>,
    scenes: Vec<schema::Scene>,
    selected: Option<usize>,
    meshes: &[ImportedMesh],
    skins: &[Skin],
) -> Result<(Vec<Node>, Vec<usize>)> {
    // Compute requirements once for shared meshes, even with many skin instances.
    let palettes: Vec<_> = meshes
        .iter()
        .map(|mesh| {
            if mesh.primitives.iter().any(|p| p.influences.is_empty()) {
                return None;
            }
            mesh.primitives
                .iter()
                .flat_map(|p| &p.influences)
                .flat_map(|i| i.joints)
                .max()
        })
        .collect();
    let mut parented = vec![false; source.len()];
    let mut nodes = Vec::with_capacity(source.len());
    for node in source {
        for &child in &node.children {
            let used = parented.get_mut(child).ok_or(Error::Bounds("child node"))?;
            if *used {
                return Err(Error::Invalid("multiple parents or duplicate child"));
            }
            *used = true;
        }
        if let Some(id) = node.mesh {
            let palette = get(&palettes, id, "node mesh")?;
            if let Some(id) = node.skin {
                let skin = get(skins, id, "node skin")?;
                let max = palette.ok_or(Error::Invalid("skinned mesh without influences"))?;
                if max as usize >= skin.joints.len() {
                    return Err(Error::Bounds("joint palette index"));
                }
            }
        } else if node.skin.is_some() {
            return Err(Error::Invalid("skin without mesh"));
        }
        let local_transform = local(&node)?;
        nodes.push(Node {
            local_transform,
            world_transform: local_transform,
            name: node.name,
            mesh: node.mesh,
            skin: node.skin,
            children: node.children,
        });
    }
    // A forest with unique parents can be evaluated in breadth-first order.
    // Cycles, including disconnected ones, leave unreachable nodes.
    let mut order: Vec<usize> = (0..nodes.len()).filter(|&i| !parented[i]).collect();
    let root_count = order.len();
    let mut cursor = 0;
    while cursor < order.len() {
        let parent = order[cursor];
        let world = nodes[parent].world_transform;
        cursor += 1;
        let start = order.len();
        order.extend_from_slice(&nodes[parent].children);
        for &child in &order[start..] {
            let node = &mut nodes[child];
            node.world_transform = world * node.local_transform;
            if !node.world_transform.is_finite() {
                return Err(Error::Invalid("world transform overflow"));
            }
        }
    }
    if order.len() != nodes.len() {
        return Err(Error::Invalid("node cycle"));
    }
    let roots = if scenes.is_empty() && selected.is_none() {
        order.truncate(root_count);
        order
    } else {
        for scene in &scenes {
            let mut seen = HashSet::new();
            for &node in &scene.nodes {
                if *get(&parented, node, "scene node")? || !seen.insert(node) {
                    return Err(Error::Invalid("scene root"));
                }
            }
        }
        scenes
            .into_iter()
            .nth(selected.unwrap_or(0))
            .ok_or(Error::Bounds("default scene"))?
            .nodes
    };
    Ok((nodes, roots))
}

pub(super) fn skins(source: Vec<schema::Skin>, data: &Data<'_>, nodes: usize) -> Result<Vec<Skin>> {
    let mut remaining = 1_000_000;
    source
        .into_iter()
        .map(|skin| {
            let n = skin.joints.len();
            spend(&mut remaining, n, "skin joints")?;
            if n == 0 || n > 65_536 || skin.skeleton.is_some_and(|i| i >= nodes) {
                return Err(Error::Invalid("skin size or skeleton"));
            }
            let mut seen = HashSet::with_capacity(n);
            if skin.joints.iter().any(|&i| i >= nodes || !seen.insert(i)) {
                return Err(Error::Invalid("skin joint node"));
            }
            let inverse_bind_matrices = if let Some(id) = skin.inverse_bind_matrices {
                let matrices = data.floats::<16>(id, Encoding::Float)?;
                if matrices.len() < n {
                    return Err(Error::Invalid("inverse bind matrix count"));
                }
                matrices
                    .take(n)
                    .map(|values| {
                        let matrix = Mat4::from_cols_array(&values?);
                        if matrix.row(3) != Vec4::W {
                            return Err(Error::Invalid("inverse bind matrix"));
                        }
                        Ok(matrix)
                    })
                    .collect::<Result<_>>()?
            } else {
                vec![Mat4::IDENTITY; n]
            };
            Ok(Skin {
                name: skin.name,
                skeleton: skin.skeleton,
                joints: skin.joints,
                inverse_bind_matrices,
            })
        })
        .collect()
}

pub(super) fn animations(
    source: Vec<schema::Animation>,
    data: &Data<'_>,
    nodes: &[schema::Node],
) -> Result<Vec<Animation>> {
    let mut remaining = 2_000_000;
    let mut channel_budget = MAX_ITEMS;
    source
        .into_iter()
        .map(|animation| {
            if animation.channels.is_empty() {
                return Err(Error::Invalid("empty animation"));
            }
            spend(
                &mut channel_budget,
                animation.channels.len(),
                "animation channels",
            )?;
            let mut channels = Vec::with_capacity(animation.channels.len());
            let mut duration = 0f32;
            let mut targets = HashSet::new();
            for channel in animation.channels {
                let sampler = get(&animation.samplers, channel.sampler, "animation sampler")?;
                let node = channel.target.node;
                if get(nodes, node, "animation target")?.matrix.is_some() {
                    return Err(Error::Invalid("animation targeting matrix node"));
                }
                let property = match channel.target.path.as_str() {
                    "translation" => Property::Translation,
                    "rotation" => Property::Rotation,
                    "scale" => Property::Scale,
                    _ => return Err(Error::Unsupported("animation target path")),
                };
                if !targets.insert((node, property)) {
                    return Err(Error::Invalid("duplicate animation target"));
                }
                let interpolation = match sampler.interpolation.as_deref().unwrap_or("LINEAR") {
                    "LINEAR" => Interpolation::Linear,
                    "STEP" => Interpolation::Step,
                    "CUBICSPLINE" => Interpolation::CubicSpline,
                    _ => return Err(Error::Invalid("animation interpolation")),
                };
                let cubic = interpolation == Interpolation::CubicSpline;
                let input = data.floats::<1>(sampler.input, Encoding::Float)?;
                let count = input.len() * if cubic { 3 } else { 1 };
                if cubic && input.len() < 2 {
                    return Err(Error::Invalid("cubic spline key count"));
                }
                spend(&mut remaining, count, "animation values")?;
                let mut times = Vec::with_capacity(input.len());
                for sample in input {
                    let [t] = sample?;
                    if t < 0. || times.last().is_some_and(|&prev| prev >= t) {
                        return Err(Error::Invalid("keyframe times"));
                    }
                    duration = duration.max(t);
                    times.push(t);
                }
                let values = key_values(data, sampler.output, property, cubic, count)?;
                channels.push(Channel {
                    node,
                    property,
                    interpolation,
                    times,
                    values,
                });
            }
            Ok(Animation {
                name: animation.name,
                duration,
                channels,
            })
        })
        .collect()
}

fn key_values(
    data: &Data<'_>,
    id: usize,
    property: Property,
    cubic: bool,
    count: usize,
) -> Result<Vec<Vec4>> {
    if property == Property::Rotation {
        let output = data.floats::<4>(id, Encoding::Rotation)?;
        if output.len() != count {
            return Err(Error::Invalid("rotation key count"));
        }
        output
            .enumerate()
            .map(|(i, v)| {
                let q = Vec4::from_array(v?);
                if cubic && i % 3 != 1 {
                    Ok(q) // Spline derivatives are not unit quaternions.
                } else {
                    q.try_normalize().ok_or(Error::Invalid("rotation key"))
                }
            })
            .collect()
    } else {
        let output = data.floats::<3>(id, Encoding::Float)?;
        if output.len() != count {
            return Err(Error::Invalid("vector key count"));
        }
        output
            .map(|v| Ok(Vec3::from_array(v?).extend(0.)))
            .collect()
    }
}
