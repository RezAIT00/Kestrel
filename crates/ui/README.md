# kestrel-ui

Retained widgets for game HUDs and tools. The host sends events and consumes
clipped rectangles and text. The crate runs headlessly on native and WebAssembly
targets. It depends on `glam` and `unicode-segmentation`.

```rust
use glam::{Vec2, vec2};
use kestrel_ui::{Action, Anchor, Event, Key, Ui, UiError, Widget};

let mut ui = Ui::new(vec2(800.0, 600.0));
let menu = ui.add(ui.root(), Widget::column()
    .anchor(Anchor::Center, Vec2::ZERO)
    .panel().padding(12.0).gap(8.0).width(240.0))?;
ui.add(menu, Widget::label("Ready?"))?;
let play = ui.add(menu, Widget::button("Play"))?;

ui.handle(Event::key(Key::Tab));
ui.handle(Event::key(Key::Enter));
assert_eq!(ui.drain_actions().next(), Some(Action::Clicked(play)));
assert!(!ui.draw_commands().is_empty());
# Ok::<(), UiError>(())
```

Run `cargo run -p kestrel-ui --example hud` for an anchored health bar and
`cargo run -p kestrel-ui --example settings` for a keyboard-driven form.

## Host loop

- Keep one `Ui` and retain its `Id` handles. Use `resize` with the same top-left
  pixel space as pointer events. Each ID belongs to one tree. Removal invalidates
  a subtree's handles, including focus and capture.
- Forward one primary pointer, pixel scroll deltas (positive right/down) and
  key-down events. Send `Event::Text` for committed text or paste, `PointerCancel`
  on interrupted drags and `Blur` on focus loss. `handle` reports consumption.
  Drain actions each frame. Programmatic setters do not produce actions.
- Render `draw_commands()` in order with straight-alpha RGBA. Each command's
  absolute `clip` already includes ancestor clipping. Apply it as a scissor,
  converting the Y origin if needed. Text positions are top left and `size` is
  line height in pixels. Supply the renderer's advance with `set_text_measure`,
  including trailing spaces. The fallback assumes 0.75 em per grapheme.
- `semantics()` exposes the tree, names, bounds, range values, input selections
  and focus without copying strings. Connect platform requests to `access`.
  Slider and input names are accessible captions. Add a label for visible text.

## Layout and interaction

The viewport is a transparent stack. Stack children align matching anchor points
plus a signed offset. Last added draws on top. Transparent groups and plain
labels pass through pointer input. Buttons click on release over the same target.
Disabled controls shield controls behind them. Hidden subtrees leave layout.

Rows and columns reserve pixels, percentages of inner size, automatic sizes,
gaps and minima first. `Length::Fill(weight)` splits leftover space up to each
maximum. Automatic cross sizes stretch by default. Automatic parents use the
children's preferred sizes to break percentage dependencies. Oversized content
can overflow. Use `clip()` or give a bounded container `scroll(Scroll::Vertical)`,
`Horizontal` or `Both`. Scroll extent follows direct children toward the bottom
right. Scroll indicators are visual. Wheel deltas chain through nested views.
Tab and Shift+Tab cycle enabled controls in tree order and reveal them.

Inputs are single-line and support extended grapheme navigation, shift selection,
word movement, deletion, Home/End, select all, copy and cut. Set `Modifiers::shortcut`
for Control or Command. The host handles `Action::Copy` and supplies pasted text.
Selection and caret indices are UTF-8 bytes. Prefix measurement assumes left-to-right
advances. Font shaping, bidi layout, IME preedit, clipboard and native accessibility
bindings belong to the host. Labels honor explicit newlines without wrapping.

Unchanged frames reuse geometry and commands. Hit testing scans reverse paint
order. Text edits resegment the field, so use inputs for short values. Tree depth
is limited to 128 below the root and individual pixel lengths to 10⁹.
