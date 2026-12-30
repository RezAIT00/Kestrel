use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{Mat4, Vec2, Vec3, Vec4};
use kestrel_import::{
    AlphaMode, ImportError, Interpolation, Property, Scene, import_gltf, import_gltf_with,
};
use serde_json::{Value, json};

const GLTF: &[u8] = include_bytes!("fixtures/rig.gltf");
const BIN: &[u8] = include_bytes!("fixtures/rig.bin");
const GLB: &[u8] = include_bytes!("fixtures/rig.glb");
const PNG: &[u8] = include_bytes!("fixtures/art/check.png");

fn load(doc: &Value, bytes: &[u8]) -> Result<Scene, ImportError> {
    import_gltf_with(&serde_json::to_vec(doc).unwrap(), |uri| match uri {
        "rig.bin" => Some(bytes.to_vec()),
        "art/check.png" => Some(PNG.to_vec()),
        _ => None,
    })
}

#[test]
fn external_and_binary_scenes_are_identical() {
    assert!(matches!(import_gltf(GLTF),Err(ImportError::MissingResource(uri)) if uri=="rig.bin"));
    let mut calls = Vec::new();
    let scene = import_gltf_with(GLTF, |uri| {
        calls.push(uri.to_owned());
        match uri {
            "rig.bin" => Some(BIN.to_vec()),
            "art/check.png" => Some(PNG.to_vec()),
            _ => None,
        }
    })
    .unwrap();
    assert_eq!(calls, ["rig.bin", "art/check.png"]);
    assert_eq!(scene, import_gltf(GLB).unwrap());
    let p = &scene.meshes[0].primitives[0];
    let mesh = &p.mesh;
    mesh.validate().unwrap();
    assert_eq!(mesh.indices, [0, 1, 2]);
    assert_eq!(mesh.vertices[1].position, Vec3::X);
    assert_eq!(mesh.vertices[2].uv, Vec2::Y);
    assert_eq!(mesh.vertices[1].normal, Vec3::Z);
    assert_eq!(mesh.vertices[0].tangent, Vec4::new(1., 0., 0., -1.));
    assert_eq!(
        mesh.vertices[0].color,
        Vec4::new(1., 128. / 255., 0., 128. / 255.)
    );
    assert_eq!(p.material, Some(0));
    let mat = &scene.materials[0];
    assert_eq!(mat.base_color, Vec4::new(0.25, 0.5, 1., 1.));
    assert_eq!((mat.metallic, mat.roughness), (0.2, 0.7));
    assert_eq!(mat.alpha_mode, AlphaMode::Mask { cutoff: 0.25 });
    assert!(mat.double_sided);
    assert_eq!(scene.images[mat.base_color_texture.unwrap()].width, 2);
}

#[test]
fn hierarchy_skin_and_animation_data() {
    let scene = import_gltf(GLB).unwrap();
    assert_eq!(scene.roots, [0]);
    assert_eq!(scene.nodes[0].children, [1, 2]);
    assert_eq!(scene.nodes[1].mesh, Some(0));
    assert_eq!(scene.nodes[1].skin, Some(0));
    assert_eq!(
        scene.nodes[3].local_transform,
        Mat4::from_translation(Vec3::Y)
    );
    assert_eq!(
        scene.nodes[3].world_transform,
        Mat4::from_translation(Vec3::new(10., 1., 0.))
    );
    let skin = &scene.skins[0];
    assert_eq!(skin.joints, [2, 3]);
    assert_eq!(skin.skeleton, Some(2));
    assert_eq!(
        skin.inverse_bind_matrices[1],
        Mat4::from_translation(Vec3::NEG_Y)
    );
    let influence = scene.meshes[0].primitives[0].influences[0];
    assert_eq!(influence.joints, [0, 1, 0, 0]);
    assert_eq!(
        influence.weights,
        Vec4::new(128. / 255., 127. / 255., 0., 0.)
    );
    let anim = &scene.animations[0];
    assert_eq!(anim.duration, 2.);
    let channels = &anim.channels;
    assert_eq!(channels[0].node, 3);
    assert_eq!(channels[0].property, Property::Translation);
    assert_eq!(channels[0].times, [0., 2.]);
    assert_eq!(channels[0].values, [Vec4::Y, 2. * Vec4::Y]);
    assert_eq!(channels[1].interpolation, Interpolation::Step);
    assert_eq!(channels[1].values, [Vec4::W, Vec4::Z]);
    assert_eq!(channels[2].interpolation, Interpolation::CubicSpline);
    assert_eq!(channels[2].values.len(), 6);
    assert_eq!(channels[2].values[4], Vec4::new(2., 2., 2., 0.));
}

#[test]
fn normalized_signed_rotation_keys() {
    for (component, values) in [
        (5120, vec![0, 0, 0, 127, 0, 0, 128, 0]),
        (
            5122,
            [0i16, 0, 0, 32767, 0, 0, -32768, 0]
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect(),
        ),
    ] {
        let mut bytes = vec![0; 4];
        bytes.extend(1f32.to_le_bytes());
        bytes.extend(&values);
        let doc = json!({
            "asset":{"version":"2.0"},
            "buffers":[{"uri":"rig.bin","byteLength":bytes.len()}],
            "bufferViews":[{"buffer":0,"byteLength":8},{"buffer":0,"byteOffset":8,"byteLength":values.len()}],
            "accessors":[
                {"bufferView":0,"type":"SCALAR","componentType":5126,"count":2},
                {"bufferView":1,"type":"VEC4","componentType":component,"normalized":true,"count":2}
            ],
            "nodes":[{}],
            "animations":[{
                "samplers":[{"input":0,"output":1}],
                "channels":[{"sampler":0,"target":{"node":0,"path":"rotation"}}]
            }]
        });
        let scene = load(&doc, &bytes).unwrap();
        assert_eq!(scene.animations[0].channels[0].values, [Vec4::W, -Vec4::Z]);
    }
}

#[test]
fn matrix_and_trs_order() {
    let scene = import_gltf(
        br#"{"asset":{"version":"2.0"},"nodes":[
        {"translation":[1,2,3],"rotation":[0,0,1,0],"scale":[2,3,4],"children":[1]},
        {"matrix":[1,0,0,0,0,1,0,0,0,0,1,0,1,1,1,1]}]}"#,
    )
    .unwrap();
    assert_eq!(scene.roots, [0]);
    assert_eq!(
        scene.nodes[1].world_transform.transform_point3(Vec3::ZERO),
        Vec3::new(-1., -1., 7.)
    );
}

fn sparse(indices: [u8; 2]) -> Value {
    let mut bin = vec![indices[0], indices[1], 0, 0];
    for v in [1f32, 0., 0., 0., 1., 0.] {
        bin.extend(v.to_le_bytes());
    }
    json!({
        "asset":{"version":"2.0"},
        "buffers":[{"byteLength":28,"uri":format!("data:application/octet-stream;base64,{}",STANDARD.encode(&bin))}],
        "bufferViews":[{"buffer":0,"byteLength":2},{"buffer":0,"byteOffset":4,"byteLength":24}],
        "accessors":[{"type":"VEC3","count":3,"componentType":5126,"sparse":{
            "count":2,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":1}
        }}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]
    })
}

#[test]
fn sparse_without_base_and_generated_normals() {
    let scene = load(&sparse([1, 2]), &[]).unwrap();
    let mesh = &scene.meshes[0].primitives[0].mesh;
    assert_eq!(mesh.indices, [0, 1, 2]);
    assert_eq!(mesh.vertices[0].position, Vec3::ZERO);
    assert_eq!(mesh.vertices[1].position, Vec3::X);
    assert_eq!(mesh.vertices[2].position, Vec3::Y);
    assert!(mesh.vertices.iter().all(|v| v.normal == Vec3::Z));
    for invalid in [[1, 1], [2, 0], [1, 3]] {
        assert!(load(&sparse(invalid), &[]).is_err());
    }
}

#[test]
fn u8_and_u32_indices_and_strip_fan_winding() {
    for (component, uri, size) in [
        (5121, "data:,%00%01%02%03", 4),
        (5125, "data:;base64,AAAAAAEAAAACAAAAAwAAAA==", 16),
    ] {
        let doc = json!({
            "asset":{"version":"2.0"},
            "buffers":[{"byteLength":size,"uri":uri}],
            "bufferViews":[{"buffer":0,"byteLength":size}],
            "accessors":[{"componentType":5126,"type":"VEC3","count":4},
                        {"bufferView":0,"componentType":component,"type":"SCALAR","count":4}],
            "meshes":[{"primitives":[
                {"attributes":{"POSITION":0},"mode":5,"indices":1},
                {"attributes":{"POSITION":0},"mode":6,"indices":1}
            ]}]
        });
        let scene = load(&doc, &[]).unwrap();
        let p = &scene.meshes[0].primitives;
        assert_eq!(p[0].mesh.indices, [0, 1, 2, 2, 1, 3]);
        assert_eq!(p[1].mesh.indices, [0, 1, 2, 0, 2, 3]);
    }
}

#[test]
fn rejects_truncated_or_misordered_glb_chunks() {
    for i in 0..GLB.len() {
        assert!(import_gltf(&GLB[..i]).is_err());
    }
    // Also exercise chunk bounds with a consistent outer length.
    for i in [12, 16, 20, GLB.len() - 4, GLB.len() - 1] {
        let mut bytes = GLB[..i].to_vec();
        bytes[8..12].copy_from_slice(&(i as u32).to_le_bytes());
        assert!(import_gltf(&bytes).is_err());
    }
    for (pos, word) in [(4, 1u32), (12, u32::MAX), (12, 4), (16, 0), (8, 0)] {
        let mut malformed = GLB.to_vec();
        malformed[pos..pos + 4].copy_from_slice(&word.to_le_bytes());
        assert!(import_gltf(&malformed).is_err());
    }
    let mut unknown = GLB.to_vec();
    unknown.extend([0, 0, 0, 0, 1, 2, 3, 4]);
    let len = unknown.len() as u32;
    unknown[8..12].copy_from_slice(&len.to_le_bytes());
    assert_eq!(import_gltf(&unknown).unwrap(), import_gltf(GLB).unwrap());
}

#[test]
fn rejects_unsupported_or_inconsistent_features() {
    let mut doc: Value = serde_json::from_slice(GLTF).unwrap();
    doc["extensionsRequired"] = json!(["EXT_missing"]);
    assert!(matches!(load(&doc, BIN), Err(ImportError::Unsupported(_))));
    doc["extensionsRequired"] = json!([]);
    doc["nodes"][0]["matrix"] = json!(Mat4::IDENTITY.to_cols_array());
    assert!(load(&doc, BIN).is_err());
    doc["nodes"][0]["matrix"] = Value::Null;
    doc["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":0}]);
    assert!(matches!(load(&doc, BIN), Err(ImportError::Unsupported(_))));
}

#[test]
fn rejects_out_of_range_data_and_invalid_references() {
    let original: Value = serde_json::from_slice(GLTF).unwrap();
    assert!(load(&original, &BIN[..BIN.len() - 1]).is_err());
    for (ptr, v) in [
        ("/asset/version", json!("1.0")),
        ("/accessors/0/count", json!(usize::MAX)),
        ("/accessors/0/byteOffset", json!(usize::MAX)),
        ("/accessors/0/componentType", json!(5123)),
        ("/accessors/1/count", json!(2)),
        ("/accessors/3/byteOffset", json!(29)),
        ("/bufferViews/0/byteLength", json!(130)),
        ("/bufferViews/0/byteStride", json!(2)),
        ("/bufferViews/0/byteOffset", json!(usize::MAX)),
        ("/bufferViews/1/buffer", json!(1)),
        ("/meshes/0/primitives/0/material", json!(1)),
        ("/meshes/0/primitives/0/mode", json!(0)),
        ("/meshes/0/primitives/0/attributes/WEIGHTS_0", Value::Null),
        ("/nodes/0/children", json!([1, 1])),
        ("/nodes/0/children", json!([1, 2, 3])),
        ("/nodes/0/children", json!([1, 2, 5])),
        ("/nodes/0/children", json!([0])),
        ("/nodes/1/skin", json!(1)),
        ("/skins/0/joints", json!([2])),
        ("/skins/0/joints", json!([2, 2])),
        ("/scene", json!(2)),
        ("/scenes/1/nodes", json!([1])),
        ("/textures/0/source", json!(1)),
        ("/animations/0/channels/0/sampler", json!(50)),
        ("/animations/0/samplers/0/input", json!(0)),
        ("/animations/0/samplers/0/output", json!(12)),
        ("/buffers/0/uri", json!("data:;base64,!")),
        ("/buffers/0/uri", json!("data:,%0")),
    ] {
        let mut doc = original.clone();
        *doc.pointer_mut(ptr).unwrap() = v;
        assert!(load(&doc, BIN).is_err(), "accepted {ptr}");
    }
    let mut data = BIN.to_vec();
    data[..4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(load(&original, &data).is_err());
    let mut data = BIN.to_vec();
    data[168] = 3;
    assert!(load(&original, &data).is_err());
    let mut data = BIN.to_vec();
    data[308..312].fill(0);
    assert!(load(&original, &data).is_err());
}

#[test]
fn rejects_large_implicit_geometry_before_allocation() {
    let doc = json!({"asset":{"version":"2.0"},"accessors":[{"type":"VEC3","componentType":5126,"count":12_000_000}],
    "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]});
    assert!(matches!(load(&doc, &[]), Err(ImportError::Limit(_))));
}

#[test]
fn deep_hierarchy_does_not_recurse() {
    let mut nodes: Vec<Value> = (0..9999).map(|i| json!({"children":[i+1]})).collect();
    nodes.push(json!({}));
    let scene = load(&json!({"asset":{"version":"2.0"},"nodes":nodes}), &[]).unwrap();
    assert_eq!(scene.nodes.len(), 10000);
    assert_eq!(scene.roots, [0]);
}
