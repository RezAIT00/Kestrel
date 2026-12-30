use kestrel_import::{ImportError, decode_image};

#[test]
fn png_is_top_down_straight_rgba() {
    let image = decode_image(include_bytes!("fixtures/art/check.png")).unwrap();
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(
        image.rgba,
        [255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 64, 1, 2, 3, 0]
    );
}

#[test]
fn expands_palette_transparency_and_grayscale() {
    assert_eq!(
        decode_image(include_bytes!("fixtures/palette.png"))
            .unwrap()
            .rgba,
        [40, 30, 20, 123, 10, 20, 30, 0]
    );
    assert_eq!(
        decode_image(include_bytes!("fixtures/gray.png"))
            .unwrap()
            .rgba,
        [0, 0, 0, 255, 128, 128, 128, 255, 255, 255, 255, 255]
    );
}

#[test]
fn progressive_and_grayscale_jpeg() {
    let blue = decode_image(include_bytes!("fixtures/blue.jpg")).unwrap();
    assert_eq!((blue.width, blue.height), (3, 2));
    for pixel in blue.rgba.chunks_exact(4) {
        for (&actual, expected) in pixel.iter().zip([32, 64, 128, 255]) {
            assert!(actual.abs_diff(expected) <= 2);
        }
    }
    let gray = decode_image(include_bytes!("fixtures/gray.jpg")).unwrap();
    assert_eq!(gray.rgba, [128, 128, 128, 255].repeat(6));
}

#[test]
fn rejects_oversize_truncation_and_corruption() {
    let data = include_bytes!("fixtures/art/check.png");
    let mut encoded = Vec::new();
    png::Encoder::new(&mut encoded, 16385, 1)
        .write_header()
        .unwrap()
        .finish()
        .ok();
    assert!(matches!(decode_image(&encoded), Err(ImportError::Limit(_))));
    for len in 0..data.len() {
        assert!(decode_image(&data[..len]).is_err(), "accepted {len} bytes");
    }
    let mut damaged = *data;
    damaged[45] ^= 1;
    assert!(decode_image(&damaged).is_err());
    let jpeg = include_bytes!("fixtures/blue.jpg");
    for len in [2, 40, jpeg.len() / 2, jpeg.len() - 2, jpeg.len() - 1] {
        assert!(
            decode_image(&jpeg[..len]).is_err(),
            "accepted {len} JPEG bytes"
        );
    }
    assert!(decode_image(b"GIF89a").is_err());
}
