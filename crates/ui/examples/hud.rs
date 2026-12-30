//! Run with `cargo run -p kestrel-ui --example hud`.
use glam::{Vec2, vec2};
use kestrel_ui::{Action, Anchor, DrawCommand, Event, Length, Ui, UiError, Widget};

fn main() -> Result<(), UiError> {
    let mut ui = Ui::new(vec2(1280.0, 720.0));
    let stats = ui.add(
        ui.root(),
        Widget::column()
            .width(Length::Percent(40.0))
            .max_size(vec2(300.0, 120.0))
            .anchor(Anchor::TopLeft, Vec2::splat(16.0))
            .padding(10.0)
            .gap(6.0)
            .panel(),
    )?;
    let title = ui.add(stats, Widget::label("Scout"))?;
    let rail = ui.add(
        stats,
        Widget::stack().height(8.0).background(ui.theme().control),
    )?;
    let health = ui.add(rail, Widget::stack().fill().background(ui.theme().accent))?;
    let pause = ui.add(
        ui.root(),
        Widget::button("Pause").anchor(Anchor::TopRight, vec2(-16.0, 16.0)),
    )?;

    // A game can update the tree in place as health or resolution changes.
    for (window, hp) in [(vec2(1280.0, 720.0), 100.0), (vec2(640.0, 360.0), 62.0)] {
        ui.resize(window);
        ui.set_text(title, format!("Scout   {hp} HP"))?;
        let mut style = ui.style(health).unwrap();
        style.width = Length::Percent(hp);
        ui.set_style(health, style)?;
        // A backend would apply cmd.clip() before drawing each primitive.
        for cmd in ui.draw_commands() {
            match cmd {
                DrawCommand::Rect { rect, .. } => println!("Fill {rect:?}"),
                DrawCommand::Text { position, text, .. } => println!("{text} at {position}"),
            }
        }
    }

    let pos = ui.rect(pause).unwrap().min + Vec2::splat(5.0);
    ui.handle(Event::PointerDown(pos));
    ui.handle(Event::PointerUp(pos));
    assert_eq!(ui.drain_actions().next(), Some(Action::Clicked(pause)));
    Ok(())
}
