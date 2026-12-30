# Kestrel input

Queue hardware or synthetic events, call `advance(dt)` once per simulation tick,
then read physical controls, actions, text and gestures. The default build uses
only `glam` and has no clock, OS polling, window or graphics dependency.

```rust
use kestrel_input::{Binding, Event, GamepadButton, Input, Key, Recording};

let mut input = Input::new();
input.bind("jump", Key::Space).bind("jump", (0, GamepadButton::South));
input.bind("move", Binding::digital_axis(Key::A, Key::D));
input.bind("save", Binding::chord([Key::LeftControl, Key::S]));
let mut log = Recording::default();

input.push(Event::press(Key::Space));
input.push(Event::release(Key::Space));
input.advance(1.0 / 60.0);
log.capture(&input);
assert!(input.action("jump").pressed && input.action("jump").released);
assert!(input.consume("jump", 0.1)); // accept one press up to 100 ms old
assert!(!input.consume("jump", 0.1));

let restored = Recording::from_bytes(&log.to_bytes()?)?;
let mut playback = Input::new();
playback.bind("jump", Key::Space);
for frame in restored.frames() {
    playback.replay(frame);
    assert!(playback.action("jump").pressed);
}
# Ok::<(), kestrel_input::ReplayError>(())
```

## Tick semantics

- Events apply in queue order at the end of the elapsed interval. Both edges
  survive a short tap. Repeated downs never create new presses. Text, edges,
  wheel, gestures and deltas last one tick. Focus loss releases buttons, clears
  buffered actions and cancels touches. While blurred only focus and controller
  disconnect events are processed.
- Bindings combine by maximum magnitude, breaking ties by registration order.
  `Binding::Axis` uses a scalar dead zone. For diagonal movement use
  `GamepadState::left_stick` or `right_stick` with a radial `DeadZone`.
  Stick Y increases down, triggers range from zero to one. Inject gamepads
  atomically with `Event::Gamepad` or send individual button and axis events.
- `push_context` overlays bindings by action name. `Context::modal()` masks all
  lower actions. `pop_context` restores them. Capture `pressed_buttons()` to
  `rebind` at runtime. Changes take effect next tick, reevaluate held inputs
  and discard buffered presses for changed mappings. Each action retains its last
  32 unconsumed presses. A zero-second window accepts only this tick.
- Touch coordinates are top-left pixels. Tap, double tap, long press, swipe,
  pan and two-finger pinch/rotation use simulation time. The second tap emits
  both tap and double tap. Multi-touch suppresses single-contact completion
  gestures. Pan and pinch are incremental per input event. Use `GestureKind`
  bindings for momentary actions and `gestures()` for geometric details.
- Capture every tick, including empty ones. The versioned little-endian log
  preserves raw events, IDs, order and exact time steps. Replay replaces live
  pending input. Reproduce the same initial state, settings, binding edits and
  consume calls for identical action behavior. There are no timestamps within
  a tick. Floating-point gesture geometry can vary slightly across targets.

## Optional miniquad host

Enable feature `miniquad` and forward the corresponding `EventHandler` callbacks
to `Input` with the same names and arguments. Supported callbacks include
`key_down_event`, `key_up_event`, `char_event`, `mouse_motion_event`,
`mouse_button_down_event`, `mouse_button_up_event`, `mouse_wheel_event`,
`raw_mouse_motion`, `touch_event`, `window_minimized_event` and
`window_restored_event`. Forward touch explicitly to override miniquad's
default mouse emulation. Wheel and raw motion use backend units.

Call `input.poll_gamepads()` immediately before `input.advance(dt)` for live
play. Windows uses XInput slots 0–3. On WebGL, load the supplied `gamepads.js`
after miniquad's `gl.js` and before calling `load(...)`. Browser polling uses
standard-mapped pads only, subject to browser permissions and user interaction.
Other platforms can inject controller events directly. Polling cannot detect
changes between samples.
