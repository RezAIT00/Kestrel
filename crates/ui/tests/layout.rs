use glam::{Vec2, Vec4, vec2};
use kestrel_ui::*;
use std::{cell::Cell, rc::Rc};

#[test]
fn weighted_row_reserves_minima_and_redistributes_after_a_cap() -> Result<(), UiError> {
    let mut ui = Ui::new(vec2(360.0, 70.0));
    let row = ui.add(ui.root(), Widget::row().fill().gap(10.0).padding(10.0))?;
    let fixed = ui.add(row, Widget::label("HP").width(20.0))?;
    let a = ui.add(
        row,
        Widget::stack()
            .width(Length::Fill(1.0))
            .min_size(vec2(30.0, 0.0))
            .max_size(vec2(90.0, 100.0)),
    )?;
    let b = ui.add(row, Widget::stack().width(Length::Fill(2.0)))?;
    assert_eq!(
        ui.rect(fixed),
        Some(Rect::new(vec2(10.0, 10.0), vec2(20.0, 50.0)))
    );
    assert_eq!(
        ui.rect(a),
        Some(Rect::new(vec2(40.0, 10.0), vec2(90.0, 50.0)))
    );
    assert_eq!(
        ui.rect(b),
        Some(Rect::new(vec2(140.0, 10.0), vec2(210.0, 50.0)))
    );
    ui.resize(vec2(210.0, 40.0));
    assert_eq!(ui.rect(a).unwrap().size(), vec2(70.0, 20.0));
    assert_eq!(ui.rect(b).unwrap().size(), vec2(80.0, 20.0));
    ui.resize(vec2(50.0, 10.0));
    assert_eq!(ui.rect(a).unwrap().size(), vec2(30.0, 0.0));
    assert_eq!(ui.rect(b).unwrap().size(), Vec2::ZERO);
    assert!(ui.draw_commands().is_empty());
    Ok(())
}

#[test]
fn anchors_percentages_and_cross_alignment_follow_viewport() -> Result<(), UiError> {
    let mut ui = Ui::new(vec2(800.0, 600.0));
    let panel = ui.add(
        ui.root(),
        Widget::column()
            .size(Length::Percent(25.0), 100.0)
            .anchor(Anchor::BottomRight, vec2(-10.0, -20.0))
            .align(Align::Center)
            .justify(Justify::SpaceBetween)
            .padding(10.0),
    )?;
    let title = ui.add(panel, Widget::label("FPS").size(60.0, 20.0))?;
    let last = ui.add(panel, Widget::button("Exit").size(Length::Fill(1.0), 30.0))?;
    assert_eq!(ui.rect(panel).unwrap().min, vec2(590.0, 480.0));
    assert_eq!(ui.rect(title).unwrap().min, vec2(660.0, 490.0));
    assert_eq!(
        ui.rect(last).unwrap(),
        Rect::new(vec2(600.0, 540.0), vec2(180.0, 30.0))
    );
    ui.resize(vec2(400.0, 300.0));
    assert_eq!(ui.rect(title).unwrap().min, vec2(310.0, 190.0));
    assert_eq!(ui.rect(last).unwrap().size(), vec2(80.0, 30.0));
    Ok(())
}

#[test]
fn auto_sizing_ignores_hidden_subtrees_and_reuses_space() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(500.0));
    ui.set_text_measure(|s, _| s.len() as f32 * 6.0);
    let col = ui.add(ui.root(), Widget::column().padding(5.0).gap(3.0))?;
    let group = ui.add(col, Widget::stack())?;
    let label = ui.add(group, Widget::label("line one\r\nline two").font_size(10.0))?;
    let button = ui.add(col, Widget::button("OK"))?;
    assert_eq!(ui.rect(col).unwrap().size(), vec2(58.0, 65.0));
    assert_eq!(ui.rect(button).unwrap().size(), vec2(48.0, 32.0));
    let lines = ui
        .draw_commands()
        .iter()
        .filter_map(|c| match c {
            DrawCommand::Text { text, position, .. } => Some((text.as_ref(), position.y)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(lines, [("line one", 5.0), ("line two", 15.0), ("OK", 36.0)]);
    ui.set_visible(group, false)?;
    assert_eq!(ui.rect(col).unwrap().size(), vec2(38.0, 42.0));
    assert_eq!(ui.rect(label), None);
    assert_eq!(ui.hit_test(vec2(6.0, 6.0)), Some(button));
    ui.set_visible(group, true)?;
    ui.set_text(label, "a much longer label")?;
    assert_eq!(ui.rect(col).unwrap().size(), vec2(124.0, 55.0));
    ui.remove(group)?;
    assert_eq!(ui.rect(col).unwrap().size(), vec2(38.0, 42.0));
    Ok(())
}

#[test]
fn nested_clipping_is_shared_by_paint_hit_testing_and_semantics() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(100.0));
    let outer = ui.add(
        ui.root(),
        Widget::stack().size(60.0, 60.0).padding(5.0).clip(),
    )?;
    let inner = ui.add(
        outer,
        Widget::stack()
            .size(50.0, 50.0)
            .anchor(Anchor::TopLeft, vec2(10.0, -10.0))
            .clip(),
    )?;
    let button = ui.add(inner, Widget::button("wide").size(100.0, 100.0))?;
    let expected = Rect::new(vec2(15.0, 5.0), vec2(40.0, 40.0));
    assert_eq!(ui.visible_rect(button), Some(expected));
    assert_eq!(ui.hit_test(expected.min), Some(button));
    for p in [vec2(20.0, 4.0), vec2(55.0, 10.0), vec2(15.0, 45.0)] {
        assert_eq!(ui.hit_test(p), None);
    }
    assert!(!ui.draw_commands().is_empty());
    assert!(ui.draw_commands().iter().all(|c| c.clip() == expected));
    assert_eq!(
        ui.semantics().last().unwrap().visible_bounds,
        Some(expected)
    );
    ui.resize(Vec2::ZERO);
    assert!(ui.draw_commands().is_empty());
    assert_eq!(ui.visible_rect(button), None);
    Ok(())
}

#[test]
fn scroll_chains_remainder_and_focus_reveals_nested_content() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(200.0));
    let outer = ui.add(
        ui.root(),
        Widget::column().size(100.0, 50.0).scroll(Scroll::Vertical),
    )?;
    let inner = ui.add(
        outer,
        Widget::column().height(80.0).scroll(Scroll::Vertical),
    )?;
    let first = ui.add(inner, Widget::button("First").height(60.0))?;
    let last = ui.add(inner, Widget::button("Last").height(40.0))?;
    assert_eq!(ui.max_scroll(inner), Some(vec2(0.0, 20.0)));
    assert_eq!(ui.max_scroll(outer), Some(vec2(0.0, 30.0)));
    assert_eq!(ui.visible_rect(last), None);
    let point = vec2(20.0, 35.0);
    let wheel = || Event::Scroll {
        position: point,
        delta: vec2(0.0, 35.0),
    };
    assert_eq!(ui.hit_test(point), Some(first));
    assert!(ui.handle(wheel()));
    assert_eq!(ui.scroll_offset(inner).unwrap().y, 20.0);
    assert_eq!(ui.scroll_offset(outer).unwrap().y, 15.0);
    assert_eq!(ui.hovered(), Some(last));
    assert!(ui.handle(wheel()));
    assert!(!ui.handle(wheel()));
    ui.focus(first)?;
    assert_eq!(ui.scroll_offset(inner), Some(Vec2::ZERO));
    assert_eq!(ui.scroll_offset(outer), Some(Vec2::ZERO));
    assert!(ui.handle(Event::key(Key::Tab)));
    assert_eq!(ui.focused(), Some(last));
    assert_eq!(ui.visible_rect(last), ui.rect(last));
    ui.remove(last)?;
    assert_eq!(ui.scroll_offset(inner), Some(Vec2::ZERO));
    Ok(())
}

#[test]
fn horizontal_scroll_bounds_clamp_after_resize() -> Result<(), UiError> {
    let mut ui = Ui::new(vec2(100.0, 50.0));
    let row = ui.add(
        ui.root(),
        Widget::row().fill().scroll(Scroll::Horizontal).padding(5.0),
    )?;
    let button = ui.add(row, Widget::button("Run").size(150.0, 150.0))?;
    assert_eq!(ui.scroll_to(row, Vec2::splat(500.0))?, vec2(60.0, 0.0));
    assert_eq!(ui.rect(button).unwrap().min, vec2(-55.0, 5.0));
    assert_eq!(ui.visible_rect(button).unwrap().size(), vec2(90.0, 40.0));
    ui.resize(Vec2::splat(200.0));
    assert_eq!(ui.scroll_offset(row), Some(Vec2::ZERO));
    assert_eq!(ui.rect(button).unwrap().min, Vec2::splat(5.0));
    assert_eq!(ui.scroll_to(row, Vec2::NAN), Err(UiError::InvalidValue));
    Ok(())
}

#[test]
fn no_remeasurement_on_stable_frames_or_slider_updates() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(300.0));
    let reads = Rc::new(Cell::new(0));
    let calls = reads.clone();
    ui.set_text_measure(move |s, _| {
        calls.set(calls.get() + 1);
        s.len() as f32 * 7.0
    });
    let p = ui.add(ui.root(), Widget::column())?;
    let label = ui.add(p, Widget::label("Lives"))?;
    let slider = ui.add(p, Widget::slider("Volume", 0.0..=1.0, 0.5))?;
    let original = ui.draw_commands().to_vec();
    let n = reads.get();
    assert!(n > 0);
    assert_eq!(ui.draw_commands(), original);
    ui.set_value(slider, 0.7)?;
    assert_ne!(ui.draw_commands(), original);
    assert_eq!(reads.get(), n);
    ui.set_text(label, "Lives")?;
    ui.draw_commands();
    assert_eq!(reads.get(), n);
    ui.set_theme(Theme {
        text: Vec4::X + Vec4::W,
        ..Theme::default()
    })?;
    assert!(ui.draw_commands().iter().any(|cmd| matches!(cmd,
        DrawCommand::Text { color, .. } if *color == Vec4::X + Vec4::W)));
    Ok(())
}

#[test]
fn invalid_configuration_is_rejected_without_mutation() -> Result<(), UiError> {
    let mut ui = Ui::new(vec2(f32::NAN, -1.0));
    assert_eq!(ui.viewport(), Vec2::ZERO);
    let root = ui.root();
    for widget in [
        Widget::column().width(Length::Fill(0.0)),
        Widget::stack().width(Length::Percent(101.0)),
        Widget::row().min_size(Vec2::ONE).max_size(Vec2::ZERO),
        Widget::button("x").font_size(f32::INFINITY),
        Widget::label("x").foreground(Vec4::NAN),
        Widget::row().gap(-0.01),
    ] {
        assert_eq!(ui.add(root, widget), Err(UiError::InvalidStyle));
    }
    let id = ui.add(root, Widget::label("title"))?;
    let original = ui.style(id).unwrap();
    assert_eq!(
        ui.set_style(
            id,
            Style {
                width: Length::Px(f32::NAN),
                ..original
            }
        ),
        Err(UiError::InvalidStyle)
    );
    assert_eq!(ui.style(id), Some(original));
    assert_eq!(
        ui.set_theme(Theme {
            disabled_alpha: 2.0,
            ..Theme::default()
        }),
        Err(UiError::InvalidStyle)
    );
    assert_eq!(*ui.theme(), Theme::default());
    assert_eq!(ui.add(id, Widget::stack()), Err(UiError::NotContainer));
    assert_eq!(ui.remove(root), Err(UiError::Root));
    assert_eq!(ui.semantics().len(), 2);
    Ok(())
}

#[test]
fn caption_cache_handles_scrolling_hidden_style_and_font_changes() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(400.0));
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    ui.set_text_measure(move |s, font| {
        count.set(count.get() + 1);
        s.len() as f32 * font
    });
    let panel = ui.add(
        ui.root(),
        Widget::column().height(32.0).scroll(Scroll::Vertical),
    )?;
    let heading = ui.add(panel, Widget::label("one\ntwo"))?;
    let button = ui.add(panel, Widget::button("OK"))?;
    ui.draw_commands();
    assert_eq!(calls.get(), 3);
    ui.focus(button)?;
    ui.handle(Event::PointerMove(Vec2::ONE));
    ui.draw_commands();
    ui.resize(Vec2::splat(360.0));
    ui.draw_commands();
    assert_eq!(calls.get(), 3);
    ui.set_text(button, "Done")?;
    assert_eq!(ui.rect(panel).unwrap().size().x, 80.0);
    assert_eq!(calls.get(), 4);
    ui.set_visible(heading, false)?;
    ui.set_theme(Theme {
        font_size: 10.0,
        ..Theme::default()
    })?;
    assert_eq!(ui.rect(panel).unwrap().size().x, 56.0);
    ui.set_visible(heading, true)?;
    assert_eq!(ui.rect(heading).unwrap().size().y, 20.0);
    assert_eq!(calls.get(), 7);
    let mut style = ui.style(button).unwrap();
    style.font_size = Some(30.0);
    ui.set_style(button, style)?;
    assert_eq!(ui.rect(panel).unwrap().size().x, 136.0);
    assert_eq!(calls.get(), 8);
    ui.set_text_measure(|_, _| 5.0);
    assert_eq!(ui.rect(panel).unwrap().size().x, 21.0);
    Ok(())
}

#[test]
fn tab_skips_permanently_clipped_controls_but_can_scroll_to_them() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(120.0));
    let panel = ui.add(ui.root(), Widget::column().size(100.0, 32.0).clip())?;
    let first = ui.add(panel, Widget::button("First"))?;
    let second = ui.add(panel, Widget::button("Second"))?;
    assert_eq!(ui.focus(second), Err(UiError::NotFocusable));
    assert!(!ui.semantics().last().unwrap().focusable);
    ui.focus(first)?;
    ui.handle(Event::key(Key::Tab));
    assert_eq!(ui.focused(), Some(first));
    let mut style = ui.style(panel).unwrap();
    style.scroll = Scroll::Vertical;
    ui.set_style(panel, style)?;
    assert!(ui.semantics().last().unwrap().focusable);
    ui.handle(Event::key(Key::Tab));
    assert_eq!(ui.focused(), Some(second));
    assert_eq!(ui.visible_rect(second), ui.rect(second));
    style.scroll = Scroll::None;
    ui.set_style(panel, style)?;
    assert!(!ui.handle(Event::key(Key::Enter)));
    assert_eq!(ui.focused(), None);
    Ok(())
}

#[test]
fn bounded_depth_supports_layout_paint_and_removal() -> Result<(), UiError> {
    let mut ui = Ui::new(Vec2::splat(100.0));
    let first = ui.add(ui.root(), Widget::stack().fill())?;
    let mut parent = first;
    for _ in 1..128 {
        parent = ui.add(parent, Widget::stack().fill().panel())?;
    }
    assert_eq!(ui.add(parent, Widget::stack()), Err(UiError::DepthLimit));
    assert_eq!(ui.draw_commands().len(), 127);
    ui.remove(first)?;
    assert!(ui.draw_commands().is_empty());
    Ok(())
}
