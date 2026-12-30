//! Run with `cargo run -p kestrel-ui --example settings`.
use glam::{Vec2, vec2};
use kestrel_ui::{Action, Anchor, Event, Key, Length, Scroll, Ui, UiError, Widget};

fn main() -> Result<(), UiError> {
    let mut ui = Ui::new(vec2(480.0, 240.0));
    let panel = ui.add(
        ui.root(),
        Widget::column()
            .named("Settings")
            .size(Length::Percent(90.0), Length::Percent(90.0))
            .anchor(Anchor::Center, Vec2::ZERO)
            .max_size(vec2(360.0, 340.0))
            .panel()
            .padding(16.0)
            .gap(8.0)
            .scroll(Scroll::Vertical),
    )?;
    ui.add(panel, Widget::label("Call sign"))?;
    let player = ui.add(panel, Widget::text_input("Call sign", ""))?;
    ui.add(panel, Widget::label("Music level"))?;
    let gain = ui.add(
        panel,
        Widget::slider("Music level", 0.0..=100.0, 70.0).step(5.0),
    )?;
    let row = ui.add(panel, Widget::row().gap(6.0))?;
    let save = ui.add(row, Widget::button("Apply").width(Length::Fill(1.0)))?;
    ui.add(row, Widget::button("Cancel").width(Length::Fill(1.0)))?;

    // In a host, forward committed text, key-down events and pointer events.
    for event in [
        Event::key(Key::Tab),
        Event::Text("Zoë".into()),
        Event::key(Key::Tab),
        Event::key(Key::Right),
        Event::key(Key::Tab),
        Event::key(Key::Enter),
    ] {
        assert!(ui.handle(event));
    }
    let apply = ui
        .drain_actions()
        .any(|action| action == Action::Clicked(save));
    if apply {
        println!(
            "Saving {} at {}%",
            ui.text(player).unwrap(),
            ui.value(gain).unwrap()
        );
    }
    assert!(apply);
    assert_eq!(ui.value(gain), Some(75.0));
    assert_eq!(ui.visible_rect(save), ui.rect(save));

    for node in ui.semantics().filter(|node| node.focusable) {
        println!("{:?} {} focused={}", node.role, node.name, node.focused);
    }
    Ok(())
}
