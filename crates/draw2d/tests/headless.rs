use glam::{Affine2, Vec2, Vec3, Vec4, vec2, vec4};
use kestrel_draw2d::{
    Atlas, BitmapFont, BlendMode, Camera2D, DrawError, DrawList, Glyph, Path, Rect, Sprite,
    TextureId, builtin_image, measure_text,
};
use kestrel_geometry::{Mesh, Vertex};
use std::f32::consts::FRAC_PI_2;

const WHITE: Vec4 = Vec4::ONE;

fn close(a: Vec2, b: Vec2) {
    assert!(a.abs_diff_eq(b, 1.0e-4), "{a:?} differs from {b:?}");
}

fn assert_stream(list: &DrawList) {
    let (mut v, mut i, mut b) = (0, 0, 0);
    for chunk in list.chunks() {
        assert_eq!(chunk.vertices.start, v);
        assert_eq!(chunk.indices.start, i);
        assert_eq!(chunk.batches.start, b);
        assert!(!chunk.vertices.is_empty() && chunk.vertices.len() <= u16::MAX as usize);
        assert!(!chunk.indices.is_empty() && chunk.indices.len() <= u16::MAX as usize * 3);
        for batch in &list.batches()[chunk.batches.clone()] {
            assert_eq!(batch.indices.start, i);
            assert!(batch.indices.len().is_multiple_of(3));
            for &idx in &list.indices()[batch.indices.clone()] {
                assert!((idx as usize) < chunk.vertices.len());
                let vert = list.vertices()[v + idx as usize];
                assert!(vert.position.is_finite() && vert.uv.is_finite());
            }
            i = batch.indices.end;
            b += 1;
        }
        assert_eq!(i, chunk.indices.end);
        assert_eq!(b, chunk.batches.end);
        v = chunk.vertices.end;
    }
    assert_eq!(
        (v, i, b),
        (
            list.vertices().len(),
            list.indices().len(),
            list.batches().len()
        )
    );
    assert_eq!(list.stats().triangles, i / 3);
    assert_eq!(list.stats().draw_calls, b);
}

#[test]
fn painter_order_and_adjacent_merging() {
    let mut d = DrawList::new();
    d.rect(Rect::UNIT, WHITE);
    d.text("A", Vec2::ZERO, 1., WHITE);
    d.sprite(Sprite::new(TextureId(7), Rect::UNIT));
    d.sprite(Sprite::new(TextureId(7), Rect::UNIT));
    d.set_blend(BlendMode::Additive);
    d.sprite(Sprite::new(TextureId(7), Rect::UNIT));
    d.set_blend(BlendMode::Alpha);
    d.rect(Rect::UNIT, WHITE);
    let b = d.batches();
    assert_eq!(b.len(), 4);
    assert_eq!(b[0].indices, 0..12);
    assert_eq!(b[1].indices, 12..24);
    assert_eq!(b[2].indices, 24..30);
    assert_eq!(b[3].indices, 30..36);
    assert_eq!(b[0].texture, TextureId::BUILTIN);
    assert_eq!(b[1].texture, TextureId(7));
    assert_eq!(b[2].blend, BlendMode::Additive);
    assert_eq!(b[3].blend, BlendMode::Alpha);
    assert_eq!(d.stats().chunks, 1);
    assert_stream(&d);
}

#[test]
fn nested_clip_and_transform_stacks_reset() {
    let mut d = DrawList::default();
    assert!(!d.pop_clip() && !d.pop_transform());
    d.push_transform(Affine2::from_translation(vec2(10., 12.)));
    d.push_transform(Affine2::from_scale(Vec2::splat(2.)));
    d.push_clip(Rect::new(1., 2., 20., 20.));
    d.push_clip(Rect::new(3., 0., 6., 8.));
    d.rect(Rect::UNIT, WHITE);
    close(d.vertices()[2].position, vec2(12., 14.));
    assert_eq!(d.batches()[0].clip, Some(Rect::new(3., 2., 6., 6.)));
    d.push_clip(Rect::new(40., 40., 1., 1.));
    d.circle(Vec2::ZERO, 3., WHITE);
    assert_eq!(d.vertices().len(), 4);
    assert!(d.pop_clip() && d.pop_transform());
    d.rect(Rect::UNIT, WHITE);
    close(d.vertices()[6].position, vec2(11., 13.));
    assert_eq!(d.batches().len(), 1);
    d.set_blend(BlendMode::Additive);
    d.clear();
    assert!(d.is_empty());
    assert_eq!(d.blend(), BlendMode::Alpha);
    assert_eq!(d.clip(), None);
    assert_eq!(d.transform(), Affine2::IDENTITY);
    assert!(!d.pop_clip() && !d.pop_transform());
    assert_stream(&d);
}

#[test]
fn atlas_rotation_pivot_and_tint() {
    let mut d = DrawList::new();
    let atlas = Atlas::new(TextureId(9), 128, 64);
    let dest = Rect::new(3., 4., 8., 16.);
    let sprite = atlas
        .sprite(Rect::new(64., 16., 32., 32.), dest)
        .unwrap()
        .with_pivot(Vec2::ZERO)
        .with_rotation(FRAC_PI_2)
        .with_tint(vec4(1., 0., 0.5, 0.25));
    d.sprite(sprite);
    close(d.vertices()[0].position, vec2(3., 4.));
    close(d.vertices()[2].position, vec2(-13., 12.));
    close(d.vertices()[0].uv, vec2(0.5, 0.25));
    close(d.vertices()[2].uv, vec2(0.75, 0.75));
    assert_eq!(d.vertices()[3].color, [255, 0, 128, 64]);
    assert!(atlas.uv(Rect::new(-1., 0., 1., 4.)).is_err());
    assert!(atlas.uv(Rect::new(127., 0., 2., 1.)).is_err());
    assert!(atlas.uv(Rect::ZERO).is_err());
    d.sprite(sprite.with_uv(Rect::new(1., 0., -1., 1.)));
    assert_eq!(d.vertices()[4].uv, Vec2::X);
    assert_eq!(d.vertices()[6].uv, Vec2::Y);
}

#[test]
fn camera_round_trip_in_y_down_coordinates() {
    let size = vec2(800., 600.);
    let mut camera = Camera2D::new(vec2(20., 30.), 2.);
    camera.rotation = FRAC_PI_2;
    let point = vec2(25., 30.);
    let screen = camera.world_to_screen(point, size);
    close(screen, vec2(400., 290.));
    close(camera.screen_to_world(screen, size).unwrap(), point);
    camera.zoom = 0.;
    assert!(camera.screen_to_world(screen, size).is_none());
}

#[test]
fn full_index_space_and_new_chunk_rebase() {
    let mut d = DrawList::new();
    for _ in 0..16383 {
        d.rect(Rect::UNIT, WHITE);
    }
    d.triangle(Vec2::ZERO, Vec2::X, Vec2::Y, WHITE);
    assert_eq!(d.vertices().len(), 65535);
    assert_eq!(d.indices().last(), Some(&65534));
    d.rect(Rect::UNIT, WHITE);
    assert_eq!(d.stats().chunks, 2);
    assert_eq!(d.stats().draw_calls, 2);
    let second = &d.chunks()[1];
    assert_eq!(&d.indices()[second.indices.clone()], &[0, 1, 2, 0, 2, 3]);
    assert_stream(&d);
}

#[test]
fn nonfinite_or_empty_input_cannot_leave_partial_geometry() {
    let mut d = DrawList::new();
    d.line(Vec2::ONE, Vec2::ONE, 1., WHITE);
    d.rect(Rect::new(0., 0., -1., 4.), WHITE);
    d.circle(Vec2::NAN, 4., WHITE);
    d.sprite(Sprite::new(TextureId(1), Rect::UNIT).with_rotation(f32::NAN));
    d.text("X", Vec2::ZERO, f32::NAN, WHITE);
    d.polyline(&[Vec2::ONE, Vec2::ONE], true, 1., WHITE);
    d.ellipse(Vec2::ZERO, Vec2::new(f32::NAN, 1.), WHITE);
    assert!(d.is_empty());
    d.rect(Rect::UNIT, WHITE);
    d.triangle(Vec2::X, Vec2::Y, Vec2::NAN, WHITE);
    assert_eq!(d.vertices().len(), 4);
    assert_stream(&d);
}

#[test]
fn gradient_and_rounded_boundaries() {
    let mut d = DrawList::new();
    let bounds = Rect::new(20., 10., 60., 30.);
    d.gradient_rect(bounds, vec4(1., 0., 0., 1.), vec4(0., 0., 1., 0.5));
    assert_eq!(d.vertices()[0].color, [255, 0, 0, 255]);
    assert_eq!(d.vertices()[2].color, [0, 0, 255, 128]);
    d.clear();
    d.rounded_rect(bounds, 200., WHITE);
    let mut clamped = DrawList::new();
    clamped.rounded_rect(bounds, 15., WHITE);
    assert_eq!(d.vertices(), clamped.vertices());
    assert!(d.vertices().iter().any(|v| v.color[3] == 0));
    assert!(d.vertices().iter().all(|v| {
        let delta = (v.position - bounds.center()).abs();
        delta.cmple(bounds.size() * 0.5 + 0.501).all()
    }));
    d.rect_outline(bounds, 3., WHITE);
    d.circle_outline(Vec2::ZERO, 10., 2., WHITE);
    d.ellipse(Vec2::ZERO, vec2(9., 6.), WHITE);
    assert_stream(&d);
}

#[test]
fn antialiasing_preserves_straight_rgb_and_subpixel_coverage() {
    let mut d = DrawList::new();
    d.set_transform(Affine2::from_scale(vec2(3., 0.5)));
    d.line(Vec2::ZERO, vec2(10., 0.), 1., vec4(1., 0., 0., 1.));
    let v = d.vertices();
    assert!(v.iter().all(|v| v.color[..3] == [255, 0, 0]));
    assert!(v.iter().any(|v| v.color[3] == 0));
    assert_eq!(v.iter().map(|v| v.color[3]).max(), Some(128));
    assert!(v.iter().all(|v| v.position.y.abs() <= 1.));
    assert_stream(&d);
}

#[test]
fn long_polylines_split_without_seams() {
    let points: Vec<_> = (0..25000).map(|i| vec2(i as f32, (i % 4) as f32)).collect();
    let mut d = DrawList::new();
    d.polyline(&points, false, 1.5, WHITE);
    assert!(d.chunks().len() > 1);
    for chunks in d.chunks().windows(2) {
        let end = chunks[0].vertices.end;
        assert_eq!(&d.vertices()[end - 4..end], &d.vertices()[end..end + 4]);
    }
    assert_stream(&d);
}

#[test]
fn concave_fill_is_winding_independent_and_rejects_intersections() {
    let mut points = [
        Vec2::ZERO,
        vec2(4., 0.),
        vec2(4., 4.),
        vec2(2., 2.),
        vec2(0., 4.),
        Vec2::ZERO,
    ];
    let mut d = DrawList::new();
    for _ in 0..2 {
        d.clear();
        d.polygon(&points, WHITE).unwrap();
        assert_eq!(d.stats().triangles, 3);
        let area: f32 = d
            .indices()
            .chunks_exact(3)
            .map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| d.vertices()[i as usize].position);
                (b - a).perp_dot(c - a).abs() * 0.5
            })
            .sum();
        assert_eq!(area, 12.);
        points.reverse();
    }
    let before = d.stats();
    assert!(
        d.polygon(&[Vec2::ZERO, Vec2::ONE, Vec2::Y, Vec2::X], WHITE)
            .is_err()
    );
    assert!(
        d.polygon(&[Vec2::ZERO, Vec2::X, Vec2::X * 2.], WHITE)
            .is_err()
    );
    assert!(d.polygon(&[], WHITE).is_err());
    assert!(matches!(
        d.polygon(&[Vec2::ONE; 2049], WHITE),
        Err(DrawError::TooManyPoints)
    ));
    assert_eq!(before, d.stats());
}

#[test]
fn curves_refine_with_tolerance_and_close_once() {
    let mut path = Path::new(Vec2::ZERO);
    path.quadratic_to(vec2(5., -10.), vec2(10., 0.))
        .cubic_to(vec2(17., 0.), vec2(17., 10.), vec2(10., 10.))
        .line_to(vec2(0., 10.))
        .close();
    assert!(path.is_closed() && path.points().len() > 5);
    let mut coarse = Path::new(Vec2::ZERO);
    coarse
        .set_tolerance(50.)
        .quadratic_to(vec2(5., -10.), vec2(10., 0.));
    assert_eq!(coarse.points().len(), 2);
    let mut d = DrawList::new();
    d.fill_path(&path, WHITE).unwrap();
    assert_eq!(d.stats().triangles, path.points().len() - 2);
    d.stroke_path(&path, 1., WHITE);
    assert_stream(&d);
}

#[test]
fn ascii_pixels_layout_fallback_and_shared_white_texel() {
    let atlas = builtin_image();
    atlas.validate().unwrap();
    let mut d = DrawList::new();
    d.rect(Rect::UNIT, WHITE);
    let uv = d.vertices()[0].uv;
    let pixel = |u: Vec2| {
        atlas.pixel(
            (u.x * atlas.width as f32) as u32,
            (u.y * atlas.height as f32) as u32,
        )
    };
    assert_eq!(pixel(uv), Some([255; 4]));
    let mut sample = String::new();
    for b in b'!'..=b'~' {
        sample.push(b as char);
    }
    d.text(&sample, Vec2::ZERO, 1., WHITE);
    assert_eq!(d.stats().draw_calls, 1);
    for glyph in d.vertices()[4..].chunks_exact(4) {
        let uv = glyph[0].uv;
        assert!((0..7).any(|y| {
            (0..5).any(|x| pixel(uv + vec2(x as f32 / 128., y as f32 / 64.)) == Some([255; 4]))
        }));
    }
    d.clear();
    assert_eq!(measure_text("", 2.), Vec2::ZERO);
    let size = d.text("?\r\n\u{2603}\t", Vec2::ZERO, 2., WHITE);
    assert_eq!(size, vec2(60., 32.));
    assert_eq!(d.vertices()[0].uv, d.vertices()[4].uv);
    close(d.vertices()[4].position, vec2(0., 16.));
    assert_stream(&d);
}

#[test]
fn custom_font_advances_bearings_and_invalid_glyphs() {
    let atlas = Atlas::new(TextureId(3), 64, 32);
    let mut font = BitmapFont::new(atlas, 10., 3.).unwrap();
    let glyph = Glyph {
        source: Rect::new(8., 4., 6., 8.),
        offset: vec2(-1., 2.),
        advance: 7.,
    };
    font.insert('A', glyph).unwrap();
    assert!(
        font.insert(
            'A',
            Glyph {
                advance: -1.,
                ..glyph
            }
        )
        .is_err()
    );
    assert!(
        font.insert(
            'B',
            Glyph {
                source: Rect::new(63., 31., 5., 6.),
                ..glyph
            }
        )
        .is_err()
    );
    assert_eq!(font.measure("A B", 2.), vec2(26., 20.));
    font.insert('?', glyph).unwrap();
    let mut d = DrawList::new();
    let text = "A B";
    let size = d.text_with(&font, text, vec2(4., 8.), 2., WHITE);
    assert_eq!(size, font.measure(text, 2.));
    assert_eq!(size, vec2(34., 20.));
    close(d.vertices()[0].position, vec2(2., 12.));
    close(d.vertices()[0].uv, vec2(0.125, 0.125));
    close(d.vertices()[4].position, vec2(22., 12.));
    assert_eq!(d.batches()[0].texture, TextureId(3));
    assert_stream(&d);
}

#[test]
fn geometry_mesh_and_index_limit_fallback() {
    let vertices = [Vec3::ZERO, Vec3::X, Vec3::Y].map(|p| Vertex::new(p, Vec3::Z, p.truncate()));
    let mut mesh = Mesh::new(vertices.to_vec(), vec![0, 1, 2]);
    let mut d = DrawList::new();
    d.mesh(&mesh, Some(TextureId(42))).unwrap();
    assert_eq!(d.vertices()[1].uv, Vec2::X);
    mesh.indices[0] = 5;
    assert!(d.mesh(&mesh, None).is_err());
    assert_eq!(d.vertices().len(), 3);
    mesh.indices = [0, 1, 2].repeat(65536);
    d.mesh(&mesh, None).unwrap();
    assert_eq!(d.stats().triangles, 65537);
    assert_stream(&d);
}
