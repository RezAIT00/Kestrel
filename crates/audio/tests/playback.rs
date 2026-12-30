use glam::{Quat, Vec2, Vec3};
use kestrel_audio::{
    AudioError, Effect, Loop, Mixer, Output, OutputError, PlayOptions, Sfx, Sound, Spatial,
};

fn render(mixer: &mut Mixer, frames: usize) -> Vec<[f32; 2]> {
    let mut buffer = vec![[f32::NAN; 2]; frames];
    mixer.mix(buffer.as_flattened_mut());
    assert!(
        buffer
            .as_flattened()
            .iter()
            .all(|s| (-1.0..=1.0).contains(s))
    );
    buffer
}

fn mono(mixer: &mut Mixer, samples: &[f32]) {
    let output = render(mixer, samples.len());
    assert_eq!(output, samples.iter().map(|&x| [x; 2]).collect::<Vec<_>>());
}

#[test]
fn stereo_sum_clips_at_master_and_clears_odd_sample() {
    let mut mixer = Mixer::default();
    let sound = Sound::from_stereo(48000, &[[0.6, -0.7], [0.25, 0.125]]).unwrap();
    let first = mixer.play(&sound);
    let second = mixer.play(&sound);
    drop(sound);
    let mut odd = [f32::NAN; 3];
    mixer.mix(&mut odd);
    assert_eq!(odd, [1.0, -1.0, 0.0]);
    assert_eq!(mixer.voice(first).unwrap().position(), 1.0);
    assert!(mixer.stop(first));
    assert!(!mixer.stop(first));
    assert_eq!(render(&mut mixer, 2), [[0.25, 0.125], [0.0; 2]]);
    assert!(mixer.voice(second).is_none());
    assert_eq!(mixer.active_voices(), 0);
}

#[test]
fn one_shot_interpolates_and_holds_last_sample() {
    let mut mixer = Mixer::new(8).unwrap();
    let sound = Sound::from_mono(4, &[0.0, 1.0, -0.5]).unwrap();
    mixer.play(&sound);
    mono(&mut mixer, &[0.0, 0.5, 1.0, 0.25, -0.5, -0.5, 0.0]);
    assert_eq!(mixer.active_voices(), 0);
}

#[test]
fn rate_conversion_ends_on_exact_frame_in_both_directions() {
    for (src, dst) in [(44100, 48000), (48000, 44100), (8000, 48000)] {
        let mut mixer = Mixer::new(dst).unwrap();
        let clip = Sound::from_mono(src, &vec![1.0; src as usize]).unwrap();
        mixer.play(&clip);
        assert!(
            render(&mut mixer, dst as usize)
                .iter()
                .all(|&frame| frame == [1.0; 2])
        );
        assert_eq!(mixer.active_voices(), 0);
    }
}

#[test]
fn intro_wraps_fractionally_and_large_steps_skip_multiple_loops() {
    let mut mixer = Mixer::new(8).unwrap();
    let clip = Sound::from_mono(8, &[0.0, 0.5, 1.0, -1.0]).unwrap();
    let opts = PlayOptions {
        pitch: 0.5,
        looping: Loop::Region { start: 1, end: 3 },
        ..Default::default()
    };
    let id = mixer.play_with(&clip, opts).unwrap();
    mono(&mut mixer, &[0.0, 0.25, 0.5, 0.75, 1.0, 0.75, 0.5]);
    mixer.voice_mut(id).unwrap().set_pitch(5.5).unwrap();
    mono(&mut mixer, &[0.75, 0.5, 0.75, 1.0]);
    let voice = mixer.voice_mut(id).unwrap();
    voice.set_pitch(1.0).unwrap();
    voice.set_loop(Loop::Once).unwrap();
    voice.seek(3).unwrap();
    mono(&mut mixer, &[-1.0, 0.0]);
}

#[test]
fn pause_freezes_fades_and_fade_out_retires_loop() {
    let mut mixer = Mixer::new(4).unwrap();
    let sound = Sound::from_mono(4, &[1.0]).unwrap();
    let id = mixer
        .play_with(
            &sound,
            PlayOptions {
                fade_in: 1.0,
                looping: Loop::Full,
                ..Default::default()
            },
        )
        .unwrap();
    mono(&mut mixer, &[0.0, 0.25]);
    mixer.voice_mut(id).unwrap().set_paused(true);
    mono(&mut mixer, &[0.0; 6]);
    let voice = mixer.voice_mut(id).unwrap();
    assert!(voice.is_paused());
    assert_eq!(voice.volume(), 0.5);
    voice.set_paused(false);
    mono(&mut mixer, &[0.5, 0.75, 1.0, 1.0]);
    mixer.voice_mut(id).unwrap().fade_out(0.5).unwrap();
    mono(&mut mixer, &[1.0, 0.5, 0.0]);
    assert!(mixer.voice(id).is_none());
}

#[test]
fn bus_mute_keeps_time_and_mix_has_headroom_before_master() {
    let mut mixer = Mixer::new(4).unwrap();
    let clip = Sound::from_mono(4, &[1.0; 10]).unwrap();
    let bus = mixer.add_bus();
    let opts = PlayOptions {
        bus,
        volume: 2.0,
        ..Default::default()
    };
    let id = mixer.play_with(&clip, opts).unwrap();
    mixer.master_mut().set_volume(0.25).unwrap();
    mixer.bus_mut(bus).unwrap().fade_to(0.0, 1.0).unwrap();
    mono(&mut mixer, &[0.5]);
    mixer.bus_mut(bus).unwrap().set_muted(true);
    mono(&mut mixer, &[0.0, 0.0]);
    assert_eq!(mixer.voice(id).unwrap().position(), 3.0);
    mixer.bus_mut(bus).unwrap().set_muted(false);
    mono(&mut mixer, &[0.125, 0.0]);
    mixer.stop_all();
    assert_eq!(mixer.active_voices(), 0);
}

#[test]
fn ping_pong_and_feedback_continue_after_voice_ends() {
    let mut mixer = Mixer::new(4).unwrap();
    let clip = Sound::from_stereo(4, &[[1.0, 0.0]]).unwrap();
    mixer
        .master_mut()
        .push_effect(Effect::Delay {
            seconds: 0.5,
            feedback: 0.5,
            wet: 0.5,
            ping_pong: true,
        })
        .unwrap();
    mixer.play(&clip);
    assert_eq!(render(&mut mixer, 1), [[1.0, 0.0]]);
    assert_eq!(mixer.active_voices(), 0);
    assert_eq!(
        render(&mut mixer, 4),
        [[0.0; 2], [0.0, 0.5], [0.0; 2], [0.25, 0.0]]
    );
    mixer.master_mut().clear_effects();
    mono(&mut mixer, &[0.0; 4]);
}

#[test]
fn complementary_filters_reconstruct_input_and_high_pass_rejects_dc() {
    let mut low = Mixer::default();
    let mut high = Mixer::default();
    let step = Sound::from_stereo(48000, &[[1.0, 0.0]; 256]).unwrap();
    low.play(&step);
    high.play(&step);
    low.master_mut()
        .push_effect(Effect::LowPass { hz: 2000.0 })
        .unwrap();
    high.master_mut()
        .push_effect(Effect::HighPass { hz: 2000.0 })
        .unwrap();
    let low = render(&mut low, 256);
    let high = render(&mut high, 256);
    assert!(low[0][0] > 0.0 && low[0][0] < 0.5);
    assert!(high[255][0].abs() < 1e-5);
    for (l, h) in low.iter().zip(high) {
        assert!((l[0] + h[0] - 1.0).abs() < 1e-6);
        assert_eq!([l[1], h[1]], [0.0; 2]);
    }
}

#[test]
fn extreme_feedback_chains_cannot_poison_pcm_or_leak_through_zero_gain() {
    let mut mixer = Mixer::new(8).unwrap();
    let sound = Sound::from_mono(8, &[1.0]).unwrap();
    let id = mixer.play(&sound);
    mixer.voice_mut(id).unwrap().set_loop(Loop::Full).unwrap();
    for _ in 0..24 {
        mixer
            .master_mut()
            .push_effect(Effect::Delay {
                seconds: 0.125,
                feedback: 0.99,
                wet: 1.0,
                ping_pong: false,
            })
            .unwrap();
    }
    mixer.master_mut().set_volume(0.0).unwrap();
    mono(&mut mixer, &[0.0; 4096]);
}

#[test]
fn rotating_listeners_and_moving_point_sources_update_on_next_mix() {
    let mut mixer = Mixer::default();
    let clip = Sound::from_stereo(48000, &[[1.0, 0.0]; 8]).unwrap();
    let id = mixer.play(&clip);
    let point = Spatial::Point2 {
        position: Vec2::new(6.0, 3.0),
        near: 2.0,
        far: 6.0,
    };
    mixer.voice_mut(id).unwrap().set_spatial(point).unwrap();
    mixer.set_listener_2d(Vec2::new(2.0, 3.0), 0.0).unwrap();
    assert_eq!(render(&mut mixer, 1), [[0.0, 0.25]]);
    mixer
        .set_listener_2d(Vec2::new(2.0, 3.0), std::f32::consts::PI)
        .unwrap();
    assert_eq!(render(&mut mixer, 1), [[0.25, 0.0]]);
    let point = Spatial::Point3 {
        position: Vec3::NEG_Z,
        near: 1.0,
        far: 5.0,
    };
    mixer.voice_mut(id).unwrap().set_spatial(point).unwrap();
    mono(&mut mixer, &[0.5]);
    let turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    mixer.set_listener_3d(Vec3::ZERO, turn).unwrap();
    let [left, right] = render(&mut mixer, 1)[0];
    assert!(left < 0.001 && right == 0.5);
    mixer
        .set_listener_3d(Vec3::new(0.0, 5.0, -1.0), turn)
        .unwrap();
    mono(&mut mixer, &[0.0]);
    mixer.set_listener_3d(Vec3::NEG_Z, turn).unwrap();
    mono(&mut mixer, &[0.5]);
}

#[test]
fn render_is_independent_of_buffer_partition() {
    let make = || {
        let mut mixer = Mixer::default();
        let sound = Sfx::impact().render(44100).unwrap();
        let bus = mixer.add_bus();
        mixer
            .bus_mut(bus)
            .unwrap()
            .push_effect(Effect::LowPass { hz: 950.0 })
            .unwrap();
        mixer
            .master_mut()
            .push_effect(Effect::Delay {
                seconds: 0.003,
                feedback: -0.4,
                wet: 0.2,
                ping_pong: true,
            })
            .unwrap();
        mixer
            .play_with(
                &sound,
                PlayOptions {
                    bus,
                    pitch: 1.2,
                    fade_in: 0.012,
                    looping: Loop::Region { start: 5, end: 480 },
                    ..Default::default()
                },
            )
            .unwrap();
        mixer
    };
    let expected = render(&mut make(), 4096);
    let mut actual = vec![[0.0; 2]; 4096];
    let mut mixer = make();
    for block in actual.chunks_mut(137) {
        mixer.mix(block.as_flattened_mut());
    }
    assert_eq!(expected, actual);
}

#[test]
fn invalid_configuration_is_rejected_without_mutation() {
    assert!(matches!(Mixer::new(0), Err(AudioError::InvalidSampleRate)));
    assert!(matches!(Output::open(0), Err(OutputError::InvalidRate)));
    let mut mixer = Mixer::default();
    let clip = Sound::from_mono(48000, &[1.0; 3]).unwrap();
    let invalid = [
        PlayOptions {
            pitch: f32::NAN,
            ..Default::default()
        },
        PlayOptions {
            pan: 1.5,
            ..Default::default()
        },
        PlayOptions {
            looping: Loop::Region { start: 0, end: 4 },
            ..Default::default()
        },
        PlayOptions {
            bus: Mixer::default().add_bus(),
            ..Default::default()
        },
        PlayOptions {
            volume: -1.0,
            ..Default::default()
        },
        PlayOptions {
            fade_in: f32::INFINITY,
            ..Default::default()
        },
        PlayOptions {
            spatial: Spatial::Point2 {
                position: Vec2::X,
                near: 2.0,
                far: 2.0,
            },
            ..Default::default()
        },
    ];
    for options in invalid {
        assert!(mixer.play_with(&clip, options).is_err());
    }
    assert_eq!(mixer.active_voices(), 0);
    assert!(
        mixer
            .set_listener_3d(Vec3::ZERO, Quat::from_xyzw(0.0, 0.0, 0.0, 0.0))
            .is_err()
    );
    let bus = mixer.master_mut();
    assert!(bus.push_effect(Effect::HighPass { hz: f32::NAN }).is_err());
    assert!(
        bus.push_effect(Effect::Delay {
            seconds: 0.5,
            feedback: 1.0,
            wet: 0.5,
            ping_pong: false,
        })
        .is_err()
    );
    let id = mixer.play(&clip);
    let voice = mixer.voice_mut(id).unwrap();
    assert!(voice.seek(3).is_err());
    assert!(voice.fade_out(-1.0).is_err());
    assert!(voice.set_loop(Loop::Region { start: 1, end: 1 }).is_err());
    mono(&mut mixer, &[1.0, 1.0, 1.0, 0.0]);
}

#[test]
fn procedural_effects_have_seeded_noise_and_silent_boundaries() {
    for preset in [Sfx::click(), Sfx::impact(), Sfx::laser()] {
        let a = preset.render(48000).unwrap();
        let b = preset.render(48000).unwrap();
        assert_eq!(a.frames(), b.frames());
        assert_eq!(a.frames()[0], [0.0; 2]);
        assert_eq!(a.frames().last().unwrap(), &[0.0; 2]);
        assert!(a.frames().iter().any(|s| s[0].abs() > 0.01));
        let changed = Sfx {
            seed: preset.seed + 1,
            ..preset
        }
        .render(48000)
        .unwrap();
        assert_ne!(a.frames()[1], changed.frames()[1]);
    }
    assert!(
        Sfx {
            duration: 6.0,
            ..Sfx::click()
        }
        .render(48000)
        .is_err()
    );
    assert!(Sfx::laser().render(40).is_err());
}
