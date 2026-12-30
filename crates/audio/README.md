# kestrel-audio

Stereo game audio in Rust. `Mixer` has no device, timer, thread or platform callback. Each call to `mix` advances its output clock by the number of complete frames requested.

## Headless use

```rust
use glam::Vec3;
use kestrel_audio::{AudioError, Effect, Mixer, PlayOptions, Sfx, Spatial};

fn impact() -> Result<Vec<f32>, AudioError> {
    let mut mixer = Mixer::default(); // 48 kHz
    let fx = mixer.add_bus();
    mixer.bus_mut(fx).unwrap().push_effect(Effect::LowPass { hz: 8_000.0 })?;

    let hit = Sfx::impact().render(mixer.sample_rate())?;
    let id = mixer.play_with(&hit, PlayOptions {
        bus: fx,
        pitch: 0.85,
        spatial: Spatial::Point3 {
            position: Vec3::new(2.0, 0.0, -4.0),
            near: 1.0,
            far: 20.0,
        },
        ..Default::default()
    })?;
    mixer.voice_mut(id).unwrap().fade_out(0.2)?;
    let mut stereo = vec![0.0; 2 * 12_000];
    mixer.mix(&mut stereo);
    Ok(stereo)
}
```

- Use `Sound::from_wav(bytes)`, `Sound::from_mono`, `Sound::from_stereo` or render a short `Sfx` once. `mixer.play(&clip)` starts an independent one-shot. Voices share immutable PCM. WAV accepts one RIFF/WAVE data chunk, mono or stereo, integer PCM 8/16/24/32 or float 32/64, including extensible headers. Clips are decoded into RAM at 8 bytes per frame. No streaming or compressed audio.
- `mix` overwrites interleaved left/right `f32` samples in −1..=1. It uses 256-frame scratch buffers and makes no allocations. A finished voice can free its clip. Voice count is application-controlled. Handles and bus indices belong to one mixer. Voice lookup is linear.
- `Loop::Full` repeats a clip. `Loop::Region { start, end }` plays the intro once and wraps at the exclusive end in source frames. Pitch changes duration. Linear interpolation handles fractional rates and loop seams, with possible aliasing at high pitch.
- Voice gain precedes bus inserts. Each bus applies its inserts in order, then its gain and mute. All buses and direct voices feed the master, which applies its own inserts and gain before hard clipping. Filters and feedback delays retain their tails. Muting advances time. Pausing a voice freezes its playhead and fade. Fades use the starting gain on the first frame and reach the target after the rounded duration in output frames.
- Use `set_listener_2d` with pixels and clockwise radians, or `set_listener_3d` with meters and a local-to-world quaternion (+Y up, −Z forward). Point sources mix to mono, fade linearly from near to far and pan by projection onto listener right. The near radius softens pan at the center. Front and rear at the same angle sound alike. There is no HRTF, Doppler or occlusion model.

## Real output

Keep the output alongside the mixer for the life of the game. After processing game events, pump it on every update. Calling `mix` separately consumes additional frames.

```rust
use kestrel_audio::{Mixer, Output, OutputError};

fn start() -> Result<(Mixer, Output), OutputError> {
    let mixer = Mixer::default();
    let output = Output::open(mixer.sample_rate())?;
    Ok((mixer, output))
}

fn update(mixer: &mut Mixer, output: &mut Output) -> Result<(), OutputError> {
    output.pump(mixer)?;
    Ok(())
}
```

Both backends queue about 40–50 ms in blocks of roughly 12.5 ms. Pump at 30 Hz or faster. Stalls longer than the queue can produce gaps. Changes affect newly mixed blocks. Opening accepts 8–96 kHz subject to device support. Drop the output to stop it. On failure, the game can continue headlessly.

**Windows** uses the default WinMM waveOut device, with four reusable 16-bit stereo buffers. No callback thread or extra runtime library is needed. Other native targets can pass a host buffer to `mix` and receive `OutputError::Unsupported` from `open`.

**Browser** builds target `wasm32-unknown-unknown`. If using `Output`, copy `js/kestrel_audio.js` beside miniquad's `gl.js` or embed the `WEB_PLUGIN` string. Use classic scripts in this order.

```html
<script src="gl.js"></script>
<script src="kestrel_audio.js"></script>
<script>load("game.wasm")</script>
```

The miniquad plugin installs four `env` imports and copies each block from wasm memory into a scheduled Web Audio buffer. A suspended context resumes on a pointer, key or touch gesture. While suspended or full, `pump` returns zero without advancing the mixer.

## Silent checks

From the workspace root, `cargo test -p kestrel-audio` runs headlessly. On Windows, `cargo run -p kestrel-audio --example silent_output` also opens the device and submits zeros. To run the wasm bridge against a mock Web Audio context in Node, use

```sh
cargo build -p kestrel-audio --target wasm32-unknown-unknown --example silent_output
node crates/audio/tests/web.mjs target/wasm32-unknown-unknown/debug/examples/silent_output.wasm
```

An optional second argument to the Node script is the path to miniquad 0.4.11's `gl.js` to test its registration and initialization hooks too.
