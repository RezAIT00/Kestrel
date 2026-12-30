use kestrel_audio::{AudioError, Sound};

fn fmt(tag: u16, channels: u16, bits: u16) -> Vec<u8> {
    let rate = 24000_u32;
    let align = channels * bits / 8;
    let mut bytes = Vec::new();
    bytes.extend(tag.to_le_bytes());
    bytes.extend(channels.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * u32::from(align)).to_le_bytes());
    bytes.extend(align.to_le_bytes());
    bytes.extend(bits.to_le_bytes());
    bytes
}

fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0WAVE".to_vec();
    for (name, data) in chunks {
        bytes.extend(*name);
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(*data);
        if data.len() % 2 != 0 {
            bytes.push(0);
        }
    }
    let len = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&len.to_le_bytes());
    bytes
}

fn wav(format: &[u8], data: &[u8]) -> Vec<u8> {
    riff(&[(b"fmt ", format), (b"data", data)])
}

#[test]
fn integer_formats_preserve_sign_and_channel_order() {
    for (bits, pcm) in [
        (8, vec![0, 192, 128, 64]),
        (16, vec![0, 128, 0, 64, 0, 0, 0, 192]),
        (24, vec![0, 0, 128, 0, 0, 64, 0, 0, 0, 0, 0, 192]),
        (
            32,
            vec![0, 0, 0, 128, 0, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0, 192],
        ),
    ] {
        let clip = Sound::from_wav(&wav(&fmt(1, 2, bits), &pcm)).unwrap();
        assert_eq!(clip.sample_rate(), 24000);
        assert_eq!(clip.duration(), 2.0 / 24000.0);
        assert_eq!(clip.frames(), &[[-1.0, 0.5], [0.0, -0.5]]);
    }
}

#[test]
fn decodes_floats_and_rejects_nonfinite_input() {
    let f32_wave = |v: f32| wav(&fmt(3, 1, 32), &v.to_le_bytes());
    assert_eq!(
        Sound::from_wav(&f32_wave(1.5)).unwrap().frames(),
        &[[1.0; 2]]
    );
    let double = wav(&fmt(3, 1, 64), &(-0.375_f64).to_le_bytes());
    assert_eq!(Sound::from_wav(&double).unwrap().frames(), &[[-0.375; 2]]);
    assert!(Sound::from_wav(&f32_wave(f32::NAN)).is_err());
    assert!(Sound::from_mono(48000, &[f32::INFINITY]).is_err());
    assert!(matches!(
        Sound::from_stereo(48000, &[]),
        Err(AudioError::EmptySound)
    ));
}

#[test]
fn supports_extensible_pcm_with_left_aligned_valid_bits() {
    let mut format = fmt(0xfffe, 1, 32);
    format.extend([22, 0, 24, 0, 4, 0, 0, 0]);
    format.extend([
        1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71,
    ]);
    let pcm = [0, 0, 0, 192];
    let clip = Sound::from_wav(&wav(&format, &pcm)).unwrap();
    assert_eq!(clip.frames(), &[[-0.5; 2]]);
    format[39] = 0xff;
    assert!(matches!(
        Sound::from_wav(&wav(&format, &pcm)),
        Err(AudioError::UnsupportedWav { .. })
    ));
    assert!(Sound::from_wav(&wav(&format[..39], &pcm)).is_err());
}

#[test]
fn honors_padding_declared_boundary_and_reordered_chunks() {
    let mut file = riff(&[
        (b"JUNK", &[0xaa]),
        (b"data", &[0, 128, 255]),
        (b"fmt ", &fmt(1, 1, 8)),
    ]);
    file.extend(b"trailing metadata");
    let clip = Sound::from_wav(&file).unwrap();
    assert_eq!(clip.frames(), &[[-1.0; 2], [0.0; 2], [127.0 / 128.0; 2]]);
    let mut no_pad = wav(&fmt(1, 1, 8), &[64]);
    no_pad.pop();
    no_pad[4] -= 1;
    assert_eq!(Sound::from_wav(&no_pad).unwrap().frames(), &[[-0.5; 2]]);
}

#[test]
fn incomplete_duplicate_and_unsupported_data_is_rejected() {
    let format = fmt(1, 1, 16);
    let valid = wav(&format, &[0, 0]);
    for end in 0..valid.len() {
        assert!(Sound::from_wav(&valid[..end]).is_err());
    }
    for offset in [4, 16, 40] {
        let mut bytes = valid.clone();
        bytes[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Sound::from_wav(&bytes).is_err());
    }
    let data = (b"data", &[0_u8, 0][..]);
    let spec = (b"fmt ", format.as_slice());
    for bad in [
        riff(&[spec, spec, data]),
        riff(&[spec, data, data]),
        riff(&[data]),
        riff(&[spec]),
        wav(&format, &[]),
        wav(&format, &[0]),
        wav(&fmt(1, 3, 16), &[0; 6]),
        wav(&fmt(2, 1, 8), &[0]),
        wav(&fmt(1, 1, 0), &[0]),
    ] {
        assert!(Sound::from_wav(&bad).is_err());
    }
    for offset in [0, 8, 24, 28, 32] {
        let mut bad = valid.clone();
        bad[offset] ^= 0xff;
        assert!(Sound::from_wav(&bad).is_err());
    }
}
