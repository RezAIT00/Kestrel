use glam::{Mat4, Vec2, Vec3, Vec4};
use kestrel_import::{AlphaMode, ImportError, import_obj, import_obj_with};
const PANEL: &[u8] = include_bytes!("fixtures/panel.obj");

#[test]
fn panel_materials_normals_and_uv_origin() {
    let mut paths = Vec::new();
    let scene = import_obj_with(PANEL, |uri| {
        paths.push(uri.to_owned());
        match uri {
            "art/paint.mtl" => Some(include_bytes!("fixtures/art/paint.mtl").to_vec()),
            "art/check.png" => Some(include_bytes!("fixtures/art/check.png").to_vec()),
            _ => None,
        }
    })
    .unwrap();
    assert_eq!(paths, ["art/paint.mtl", "art/check.png"]);
    assert_eq!(scene.roots, [0]);
    assert_eq!(scene.nodes[0].world_transform, Mat4::IDENTITY);
    assert_eq!(scene.nodes[0].mesh, Some(0));
    assert_eq!(scene.images.len(), 1);
    let object = &scene.meshes[0];
    assert_eq!(object.name, "panel");
    assert_eq!(object.primitives.len(), 2);
    let front = &object.primitives[0];
    let back = &object.primitives[1];
    front.mesh.validate().unwrap();
    back.mesh.validate().unwrap();
    assert_eq!(front.mesh.indices, [0, 1, 2, 0, 2, 3]);
    assert_eq!(front.mesh.vertices[0].color, Vec4::new(1., 0., 0., 1.));
    assert_eq!(front.mesh.vertices[0].uv, Vec2::Y);
    assert_eq!(front.mesh.vertices[2].uv, Vec2::X);
    assert!(front.mesh.vertices.iter().all(|v| v.normal == Vec3::Z));
    assert!(back.mesh.vertices.iter().all(|v| v.normal == Vec3::NEG_Z));
    let paint = &scene.materials[front.material.unwrap()];
    assert_eq!(paint.name, "Red paint");
    assert_eq!(paint.base_color, Vec4::new(1., 0.25, 0., 0.5));
    assert_eq!(paint.base_color_texture, Some(0));
    assert_eq!(paint.alpha_mode, AlphaMode::Blend);
    assert_eq!((paint.roughness, paint.metallic), (0.25, 0.75));
    assert_eq!(
        scene.materials[back.material.unwrap()].emissive_texture,
        Some(0)
    );
}

#[test]
fn external_resources_are_opt_in() {
    let scene = import_obj(PANEL).unwrap();
    assert!(scene.images.is_empty());
    assert_eq!(scene.materials[0].name, "Red paint");
    assert!(
        matches!(import_obj_with(PANEL,|_|None),Err(ImportError::MissingResource(path)) if path=="art/paint.mtl")
    );
}

#[test]
fn concave_face_keeps_winding_and_area() {
    let src = "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 1 0.5 0\nv 0 2 0\n";
    for (face, sign) in [("f 1 2 3 4 5", 1.), ("f 5 4 3 2 1", -1.)] {
        let scene = import_obj(format!("{src}{face}").as_bytes()).unwrap();
        let mesh = &scene.meshes[0].primitives[0].mesh;
        assert_eq!(mesh.indices.len(), 9);
        let mut area = 0.;
        for tri in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize].position);
            let signed = (b - a).cross(c - a).z * 0.5;
            assert!(signed * sign > 0.);
            area += signed;
        }
        assert_eq!(area, sign * 2.5);
    }
}

#[test]
fn smooth_and_flat_splits_and_groups() {
    let src=b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\ns 1\nf 1 2 3\nf 1 4 2\ng hard\ns off\nf 1 2 3\nf 1 4 2";
    let scene = import_obj(src).unwrap();
    assert_eq!(scene.roots, [0, 1]);
    let smooth = &scene.meshes[0].primitives[0].mesh;
    assert_eq!(smooth.vertices.len(), 4);
    assert!(
        smooth.vertices[0]
            .normal
            .abs_diff_eq((Vec3::Y + Vec3::Z).normalize(), 1e-6)
    );
    assert_eq!(scene.meshes[1].primitives[0].mesh.vertices.len(), 6);
}

#[test]
fn malformed_input_reports_line_or_bounds() {
    for face in [
        "f 0 2 3",
        "f 1 -4 3",
        "f 1 2 4",
        "f 1 2",
        "f 1/1 2 3",
        "f 1//0 2 3",
        "f 1/2/3/4 2 3",
        "f -9223372036854775808 2 3",
    ] {
        let src = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\n{face}");
        assert!(
            matches!(
                import_obj(src.as_bytes()),
                Err(ImportError::Obj { line: 4, .. })
            ),
            "{face}"
        );
    }
    for src in [
        b"v inf 0 0".as_slice(),
        b"vn 0 0 0",
        b"v 0 0 0 0",
        b"",
        b"\xff",
    ] {
        assert!(import_obj(src).is_err());
    }
}
