use glam::{Vec2, vec2};
use kestrel_ui::*;

fn actions(ui: &mut Ui) -> Vec<Action> {
    ui.drain_actions().collect()
}

#[test]
fn topmost_button_captures_and_releases_only_on_same_target() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(200.0));
    let lower = ui.add(ui.root(), Widget::button("Lower").size(100.0, 100.0))?;
    let upper = ui.add(ui.root(), Widget::button("Upper").size(70.0, 70.0))?;
    ui.add(ui.root(), Widget::label("HUD").fill())?;
    let p = vec2(10.0, 10.0);
    let q = vec2(80.0, 10.0);
    assert!(ui.handle(Event::PointerDown(p)));
    assert_eq!(ui.captured(), Some(upper));
    assert!(ui.handle(Event::PointerMove(q)));
    assert_eq!(ui.hovered(), Some(lower));
    assert_eq!(ui.captured(), Some(upper));
    assert!(ui.handle(Event::PointerUp(q)));
    assert_eq!(ui.captured(), None);
    assert!(actions(&mut ui).is_empty());
    ui.handle(Event::PointerDown(p));
    ui.handle(Event::PointerMove(Vec2::splat(-100.0)));
    ui.handle(Event::PointerUp(p));
    assert_eq!(actions(&mut ui), [Action::Clicked(upper)]);
    assert!(!ui.handle(Event::PointerUp(p)));
    ui.set_enabled(upper, false)?;
    assert!(ui.handle(Event::PointerDown(p)));
    assert_eq!(ui.captured(), None);
    assert_eq!(ui.focused(), None);
    assert!(actions(&mut ui).is_empty());
    ui.set_visible(upper, false)?;
    assert_eq!(ui.hovered(), Some(lower));
    Ok(())
}

#[test]
fn removed_handles_never_control_replacements_or_keep_capture() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(200.0));
    let root = ui.root();
    let panel = ui.add(root, Widget::column())?;
    let play = ui.add(panel, Widget::button("Play"))?;
    let p = vec2(2.0, 2.0);
    ui.handle(Event::PointerDown(p));
    assert_eq!(ui.focused(), Some(play));
    ui.set_enabled(panel, false)?;
    assert_eq!(ui.focused(), None);
    assert_eq!(ui.captured(), None);
    assert_eq!(ui.focus(play), Err(UiError::NotFocusable));
    ui.set_enabled(panel, true)?;
    ui.handle(Event::PointerDown(p));
    ui.remove(panel)?;
    assert_eq!(ui.captured(), None);
    assert_eq!(ui.focused(), None);
    let next = ui.add(root, Widget::button("Restart"))?;
    assert_ne!(play, next);
    assert_eq!(ui.set_text(play, "Old"), Err(UiError::InvalidId));
    assert_eq!(ui.focus(panel), Err(UiError::InvalidId));
    assert_eq!(ui.text(next), Some("Restart"));
    assert_eq!(ui.rect(play), None);
    assert!(!ui.handle(Event::PointerUp(p)));
    assert!(actions(&mut ui).is_empty());
    Ok(())
}

#[test]
fn tab_wraps_skips_inactive_widgets_and_respects_focus_loss() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(200.0));
    assert!(!ui.handle(Event::key(Key::Tab)));
    let panel = ui.add(ui.root(), Widget::column())?;
    let a = ui.add(panel, Widget::button("OK"))?;
    ui.add(panel, Widget::button("Locked").enabled(false))?;
    ui.add(panel, Widget::button("Hidden").visible(false))?;
    ui.add(panel, Widget::label("Player"))?;
    let b = ui.add(panel, Widget::text_input("Player", ""))?;
    let prev = || Event::KeyDown {
        key: Key::Tab,
        modifiers: Modifiers {
            shift: true,
            shortcut: false,
        },
    };
    ui.handle(prev());
    assert_eq!(ui.focused(), Some(b));
    ui.handle(prev());
    assert_eq!(ui.focused(), Some(a));
    assert!(ui.handle(Event::key(Key::Space)));
    assert!(ui.handle(Event::key(Key::Enter)));
    assert_eq!(actions(&mut ui), [Action::Clicked(a), Action::Clicked(a)]);
    ui.handle(Event::key(Key::Tab));
    assert_eq!(ui.focused(), Some(b));
    ui.handle(Event::key(Key::Tab));
    assert_eq!(ui.focused(), Some(a));
    assert!(ui.handle(Event::key(Key::Escape)));
    assert_eq!(ui.focused(), None);
    ui.handle(Event::PointerDown(Vec2::ONE));
    assert!(ui.handle(Event::Blur));
    assert_eq!(
        (ui.focused(), ui.captured(), ui.hovered()),
        (None, None, None)
    );
    assert!(!ui.handle(Event::key(Key::Enter)));
    assert!(!ui.handle(Event::Text("ignored".into())));
    assert!(actions(&mut ui).is_empty());
    Ok(())
}

#[test]
fn pointer_cancel_invalid_release_and_hiding_abort_clicks() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(200.0));
    let id = ui.add(ui.root(), Widget::button("Save"))?;
    for event in [
        Event::PointerCancel,
        Event::PointerUp(Vec2::NAN),
        Event::key(Key::Escape),
    ] {
        ui.handle(Event::PointerDown(Vec2::ONE));
        assert!(ui.handle(event));
        assert_eq!(ui.captured(), None);
        ui.handle(Event::PointerUp(Vec2::ONE));
    }
    ui.handle(Event::PointerDown(Vec2::ONE));
    ui.set_visible(id, false)?;
    ui.set_visible(id, true)?;
    ui.handle(Event::PointerUp(Vec2::ONE));
    assert!(actions(&mut ui).is_empty());
    assert_eq!(ui.focused(), None);
    Ok(())
}

#[test]
fn slider_drag_clamps_outside_the_view_and_suppresses_noops() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(200.0));
    let id = ui.add(
        ui.root(),
        Widget::slider("Gain", -5.0..=5.0, -10.0)
            .width(116.0)
            .step(1.0),
    )?;
    assert_eq!(ui.value(id), Some(-5.0));
    ui.handle(Event::PointerDown(vec2(58.0, 10.0)));
    ui.handle(Event::PointerMove(vec2(60.0, 10.0)));
    ui.handle(Event::PointerMove(Vec2::splat(5000.0)));
    ui.handle(Event::PointerUp(Vec2::splat(-1000.0)));
    assert_eq!(
        actions(&mut ui),
        [
            Action::SliderChanged(id, 0.0),
            Action::SliderChanged(id, 5.0),
            Action::SliderChanged(id, -5.0)
        ]
    );
    assert_eq!(ui.value(id), Some(-5.0));
    assert_eq!(ui.captured(), None);
    assert_eq!(ui.focused(), Some(id));
    for key in [Key::Home, Key::Right, Key::End, Key::Up, Key::Down] {
        assert!(ui.handle(Event::key(key)));
    }
    assert_eq!(
        actions(&mut ui),
        [
            Action::SliderChanged(id, -4.0),
            Action::SliderChanged(id, 5.0),
            Action::SliderChanged(id, 4.0)
        ]
    );
    ui.set_value(id, 0.2)?;
    assert_eq!(ui.value(id), Some(0.0));
    assert!(actions(&mut ui).is_empty());
    Ok(())
}

#[test]
fn slider_steps_across_partial_and_inexact_last_interval() -> Result<(), UiError> {
    for (step, expected) in [(0.3, 0.9), (0.01, 0.99), (2.0, 0.0), (0.1, 0.9)] {
        let mut ui = Ui::new(Vec2::splat(200.0));
        let id = ui.add(ui.root(), Widget::slider("Mix", 0.0..=1.0, 1.0).step(step))?;
        ui.focus(id)?;
        ui.handle(Event::key(Key::Left));
        let actual = ui.value(id).unwrap();
        assert!(
            (actual - expected).abs() < 1e-6,
            "step {step} gave {actual}"
        );
        ui.handle(Event::key(Key::Right));
        assert_eq!(ui.value(id), Some(1.0));
    }
    Ok(())
}

#[test]
fn bad_ranges_and_nonfinite_events_cannot_poison_draw_geometry() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(300.0));
    let root = ui.root();
    for widget in [
        Widget::slider("bad", 0.0..=0.0, 1.0),
        Widget::slider("bad", 1.0..=f32::INFINITY, 1.0),
        Widget::slider("bad", 1.0..=2.0, f32::NAN),
        Widget::slider("bad", 1.0..=2.0, 1.0).step(0.0),
    ] {
        assert_eq!(ui.add(root, widget), Err(UiError::InvalidRange));
    }
    let id = ui.add(root, Widget::slider("Wide", f32::MIN..=f32::MAX, 0.0))?;
    assert_eq!(ui.set_value(id, f32::NAN), Err(UiError::InvalidValue));
    assert!(!ui.handle(Event::PointerDown(Vec2::NAN)));
    assert!(!ui.handle(Event::Scroll {
        position: Vec2::ONE,
        delta: Vec2::INFINITY
    }));
    ui.focus(id)?;
    ui.handle(Event::key(Key::Right));
    assert!(ui.value(id).unwrap().is_finite());
    ui.set_text_measure(|_, _| f32::NAN);
    ui.add(root, Widget::button("Bad metrics"))?;
    for cmd in ui.draw_commands() {
        match cmd {
            DrawCommand::Rect { rect, .. } => assert!(rect.min.is_finite() && rect.max.is_finite()),
            DrawCommand::Text { position, .. } => assert!(position.is_finite()),
        }
    }
    Ok(())
}

#[test]
fn semantics_expose_names_values_parent_links_and_actions() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(300.0));
    let group = ui.add(ui.root(), Widget::column().named("Settings"))?;
    let label = ui.add(group, Widget::label("Options"))?;
    let button = ui.add(group, Widget::button("X").named("Close"))?;
    let slider = ui.add(group, Widget::slider("Gain", 0.0..=10.0, 4.0).step(2.0))?;
    let input = ui.add(group, Widget::text_input("Call sign", "Nova"))?;
    ui.add(group, Widget::button("secret").visible(false))?;
    ui.access(button, AccessAction::Activate)?;
    ui.access(slider, AccessAction::Increment)?;
    ui.access(slider, AccessAction::SetValue(99.0))?;
    ui.access(input, AccessAction::SetText("Łódź".into()))?;
    ui.access(input, AccessAction::Focus)?;
    assert_eq!(
        actions(&mut ui),
        [
            Action::Clicked(button),
            Action::SliderChanged(slider, 6.0),
            Action::SliderChanged(slider, 10.0),
            Action::TextChanged(input)
        ]
    );
    let nodes = ui.semantics().collect::<Vec<_>>();
    assert_eq!(nodes.len(), 6);
    assert_eq!(nodes[1].name, "Settings");
    assert_eq!(nodes[2].id, label);
    assert_eq!(nodes[3].parent, Some(group));
    assert_eq!((nodes[3].role, nodes[3].name), (Role::Button, "Close"));
    assert_eq!(nodes[4].range.unwrap().value, 10.0);
    assert!(nodes[5].focused);
    assert_eq!(nodes[5].text, Some("Łódź"));
    assert_eq!(nodes[5].name, "Call sign");
    assert_eq!(nodes[5].caret, Some("Łódź".len()));
    ui.set_enabled(group, false)?;
    assert!(
        !ui.semantics()
            .skip(1)
            .any(|s| s.enabled || s.focused || s.focusable)
    );
    assert_eq!(
        ui.access(button, AccessAction::Activate),
        Err(UiError::NotFocusable)
    );
    assert!(actions(&mut ui).is_empty());
    Ok(())
}
