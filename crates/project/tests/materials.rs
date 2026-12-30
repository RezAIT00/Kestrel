use kestrel_project::{Project, Surface};
use serde_json::{Value, json};
use std::sync::Arc;

fn document(material: Value) -> Value {
    json!({"version":1,"name":"Materials","nodes":[
        {"id":1,"name":"World","components":{"world":{"mode":"3d"}}},
        {"id":2,"name":"Box","components":{"mesh":{},"material":material}},
        {"id":3,"name":"Sphere","components":{"mesh":{"shape":"sphere"},"material":material}}
    ]})
}
fn project(material: Value) -> Project {
    Project::from_json(&document(material).to_string()).unwrap()
}
fn surface(p: &Project, id: u32) -> &Arc<Surface> {
    p.simulation.object(id).unwrap().material.as_ref().unwrap()
}
fn edit(p: &mut Project, material: Value) -> Result<Value, kestrel_project::Error> {
    let patch = json!({"base_revision":p.scene().revision(),"ops":[{"op":"set_component","key":"material","id":2,"value":material}]});
    p.invoke("apply", &json!({"patch":patch}))
}

#[test]
fn two_meshes_and_an_edit_share_images_but_keep_independent_styles() {
    let mut p = project(json!({"maps":{"pattern":"panel","seed":42}}));
    let first = surface(&p, 2).textures.clone();
    assert!(Arc::ptr_eq(&first, &surface(&p, 3).textures));
    edit(
        &mut p,
        json!({"maps":{"pattern":"panel","seed":42},"roughness":0.34,"glow":1.5,"uv_scale":[2,4]}),
    )
    .unwrap();
    assert!(Arc::ptr_eq(&first, &surface(&p, 2).textures));
    assert_eq!(surface(&p, 2).style.roughness, 0.34);
    assert_eq!(surface(&p, 3).style.roughness, 0.72);
    edit(&mut p, json!({"maps":{"pattern":"panel","seed":41}})).unwrap();
    assert!(!Arc::ptr_eq(&first, &surface(&p, 2).textures));
    assert!(Arc::ptr_eq(&first, &surface(&p, 3).textures));
    p.invoke("undo", &json!({"base_revision":2})).unwrap();
    assert!(Arc::ptr_eq(
        &surface(&p, 3).textures,
        &surface(&p, 2).textures
    ));
}

#[test]
fn invalid_edits_leave_history_and_authored_mesh_intact() {
    let mut p = project(json!({}));
    let before = p.inspect();
    for invalid in [
        json!({"uv_scale":[0,1]}),
        json!({"normal_scale":9}),
        json!({"metallic":1.5}),
        json!({"maps":{"pattern":"lava"}}),
        json!({"maps":{"color":"path.jpg"}}),
        json!({"maps":{"albedo":{"format":"obj","data":"Zg=="}}}),
        json!({"alpha":"unknown"}),
        json!({"cutoff":-0.1}),
    ] {
        assert!(edit(&mut p, invalid).is_err());
        assert_eq!(p.inspect(), before);
    }
    let mut wrong = document(json!({}));
    wrong["nodes"][0]["components"]["world"]["mode"] = json!("2d");
    assert!(Project::from_json(&wrong.to_string()).is_err());
    let mut empty = document(json!({}));
    empty["nodes"][1]["components"]
        .as_object_mut()
        .unwrap()
        .remove("mesh");
    assert!(Project::from_json(&empty.to_string()).is_err());
}

#[cfg(feature = "import")]
#[test]
fn all_baked_sets_are_opaque_nonempty_and_reproducible() {
    for name in ["checker", "panel", "brick", "wood", "basalt", "carbon"] {
        let a = project(json!({"maps":{"pattern":name,"seed":4294967295u32}}));
        let b = Project::from_json(&a.scene().to_snapshot_json().unwrap()).unwrap();
        let images = &surface(&a, 2).textures.images;
        assert_eq!(images, &surface(&b, 2).textures.images);
        for slot in images {
            let image = slot.as_ref().unwrap();
            assert_eq!((image.width, image.height), (256, 256));
            assert!(image.rgba.chunks_exact(4).all(|p| p[3] == 255));
        }
        let base = &images[0].as_ref().unwrap().rgba;
        assert!(base.chunks_exact(4).any(|p| p != &base[..4]), "{name}");
        let normals = &images[1].as_ref().unwrap().rgba;
        assert!(normals.chunks_exact(4).all(|p| p[2] > 127));
    }
}

#[cfg(feature = "import")]
#[test]
fn custom_image_wins_over_baked_slot_and_is_redacted_for_agents() {
    let data = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let material = json!({"maps":{"pattern":"brick","albedo":{"format":"png","data":data}}});
    let mut p = project(material);
    let maps = &surface(&p, 2).textures;
    assert_eq!(maps.texels, 4 * 256 * 256 + 1);
    assert_eq!(maps.images[0].as_ref().unwrap().width, 1);
    let inspected = p.inspect().to_string();
    assert!(!inspected.contains(data));
    assert!(inspected.contains("encoded_bytes"));
    assert!(p.scene().to_snapshot_json().unwrap().contains(data));
    let swatch = p.invoke("swatch", &json!({"id":2})).unwrap();
    assert_eq!(swatch["slots"][0], json!([1, 1]));
    assert_eq!(swatch["slots"][1], json!([256, 256]));
    assert!(swatch["rgba"].as_str().unwrap().len() > 40_000);
    for data in ["bad encoding", "AQIDBA=="] {
        assert!(
            edit(
                &mut p,
                json!({"maps":{"normal":{"format":"png","data":data}}})
            )
            .is_err()
        );
    }
    assert_eq!(p.scene().revision(), 0);
}
