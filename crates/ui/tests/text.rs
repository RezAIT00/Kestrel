use glam::{Vec2, vec2};
use kestrel_ui::*;
use unicode_segmentation::UnicodeSegmentation;

fn modified(key: Key, shift: bool, shortcut: bool) -> Event {
    Event::KeyDown {
        key,
        modifiers: Modifiers { shift, shortcut },
    }
}

fn editor(text: &str) -> Result<(Ui, Id), UiError> {
    let mut ui = Ui::new(vec2(500.0, 100.0));
    let input = ui.add(ui.root(), Widget::text_input("Player", text))?;
    ui.focus(input)?;
    Ok((ui, input))
}

#[test]
fn delete_and_backspace_erase_whole_extended_graphemes() -> Result<(), UiError> {
    let (mut ui, id) = editor("e\u{301}飛🇨🇦👩🏿‍🚀")?;
    for expected in ["e\u{301}飛🇨🇦", "e\u{301}飛", "e\u{301}", ""] {
        assert!(ui.handle(Event::key(Key::Backspace)));
        assert_eq!(ui.text(id), Some(expected));
        assert_eq!(ui.selection(id), Some(expected.len()..expected.len()));
    }
    ui.handle(Event::key(Key::Backspace));
    assert_eq!(ui.drain_actions().count(), 4);
    ui.set_text(id, "👨‍👩‍👧‍👦a")?;
    ui.handle(Event::key(Key::Home));
    ui.handle(Event::key(Key::Delete));
    assert_eq!(ui.text(id), Some("a"));
    assert_eq!(ui.selection(id), Some(0..0));
    Ok(())
}

#[test]
fn insertion_that_merges_neighbors_resegments_both_sides() -> Result<(), UiError> {
    let (mut ui, id) = editor("👩🚀")?;
    ui.handle(Event::key(Key::Left));
    ui.handle(Event::Text("\u{200d}".into()));
    assert_eq!(ui.text(id), Some("👩‍🚀"));
    let end = "👩‍🚀".len();
    assert_eq!(ui.selection(id), Some(end..end));
    ui.handle(Event::key(Key::Backspace));
    assert_eq!(ui.text(id), Some(""));
    for s in ["a", "\u{301}", "b"] {
        ui.handle(Event::Text(s.into()));
    }
    ui.handle(Event::key(Key::Left));
    ui.handle(Event::key(Key::Backspace));
    assert_eq!(ui.text(id), Some("b"));
    Ok(())
}

#[test]
fn shift_selection_clipboard_paste_and_submit_keep_action_order() -> Result<(), UiError> {
    let (mut ui, id) = editor("First 東京")?;
    ui.handle(modified(Key::Left, true, false));
    ui.handle(modified(Key::Left, true, false));
    assert_eq!(ui.selection(id), Some(6..12));
    ui.handle(modified(Key::C, false, true));
    ui.handle(modified(Key::X, false, true));
    assert_eq!(ui.text(id), Some("First "));
    ui.handle(Event::Text("💡\n\tLamp\r\u{2028}".into()));
    assert_eq!(ui.text(id), Some("First 💡Lamp"));
    ui.handle(modified(Key::A, false, true));
    ui.handle(Event::Text("\r\n".into()));
    assert_eq!(ui.selection(id), Some(0.."First 💡Lamp".len()));
    ui.handle(Event::Text("猫".into()));
    assert!(ui.handle(Event::key(Key::Enter)));
    assert_eq!(ui.text(id), Some("猫"));
    assert_eq!(
        ui.drain_actions().collect::<Vec<_>>(),
        [
            Action::Copy("東京".into()),
            Action::Copy("東京".into()),
            Action::TextChanged(id),
            Action::TextChanged(id),
            Action::TextChanged(id),
            Action::Submitted(id)
        ]
    );
    Ok(())
}

#[test]
fn word_navigation_and_selection_collapse_use_utf8_boundaries() -> Result<(), UiError> {
    let (mut ui, id) = editor("élan café zinc")?;
    ui.handle(modified(Key::Left, false, true));
    assert_eq!(ui.selection(id), Some(12..12));
    ui.handle(modified(Key::Left, true, true));
    assert_eq!(ui.selection(id), Some(6..12));
    ui.handle(Event::key(Key::Right));
    assert_eq!(ui.selection(id), Some(12..12));
    ui.handle(modified(Key::Backspace, false, true));
    assert_eq!(ui.text(id), Some("élan zinc"));
    ui.handle(Event::key(Key::Home));
    ui.handle(modified(Key::Delete, false, true));
    assert_eq!(ui.text(id), Some("zinc"));
    assert_eq!(ui.selection(id), Some(0..0));
    Ok(())
}

#[test]
fn measured_pointer_drag_selects_clusters_and_clips_highlight() -> Result<(), UiError> {
    let (mut ui, id) = editor("i猫e\u{301}W")?;
    ui.set_text_measure(|s, _| {
        s.graphemes(true)
            .map(|g| match g {
                "i" => 3.0,
                "猫" => 20.0,
                _ => 8.0,
            })
            .sum()
    });
    let inset = ui.theme().inset;
    let p = vec2(inset + 3.0, 10.0);
    ui.handle(Event::PointerDown(p));
    assert_eq!(ui.selection(id), Some(1..1));
    ui.handle(Event::PointerMove(vec2(inset + 31.0, 60.0)));
    assert_eq!(ui.selection(id), Some(1..7));
    let selection = ui.theme().selection;
    assert!(ui.draw_commands().iter().any(|cmd| matches!(cmd,
        DrawCommand::Rect { color, rect, clip }
            if *color == selection && rect.size().x == 28.0 && clip.contains(rect.min))));
    ui.handle(Event::PointerUp(vec2(900.0, 60.0)));
    assert_eq!(ui.selection(id), Some(1..8));
    ui.handle(Event::Text("x".into()));
    assert_eq!(ui.text(id), Some("ix"));
    Ok(())
}

#[test]
fn narrow_editor_tracks_the_caret_and_resets_after_resize() -> Result<(), UiError> {
    let mut ui = Ui::new(vec2(52.0, 100.0));
    ui.set_text_measure(|s, _| s.len() as f32 * 10.0);
    let id = ui.add(
        ui.root(),
        Widget::text_input("Short", "abcdefgh").width(Length::Fill(1.0)),
    )?;
    ui.focus(id)?;
    let text_x = |ui: &mut Ui| {
        ui.draw_commands()
            .iter()
            .find_map(|cmd| match cmd {
                DrawCommand::Text { position, clip, .. } => Some((position.x, clip.min.x)),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(text_x(&mut ui), (-37.0, 8.0));
    assert!(ui.draw_commands().iter().any(|cmd| matches!(cmd,
        DrawCommand::Rect { rect, clip, .. } if rect.min.x == 43.0 && rect.max.x == clip.max.x)));
    ui.handle(Event::key(Key::Home));
    assert_eq!(text_x(&mut ui), (8.0, 8.0));
    ui.handle(Event::key(Key::End));
    ui.resize(Vec2::splat(300.0));
    assert_eq!(text_x(&mut ui), (8.0, 8.0));
    Ok(())
}

#[test]
fn mixed_navigation_never_splits_a_cluster() -> Result<(), UiError> {
    let (mut ui, id) = editor("")?;
    let chunks = [
        "🇮", "🇳", "\u{0301}", "カ", "a", "👩", "\u{200D}", "🚀", "🏽", " ",
    ];
    let keys = [
        Key::Home,
        Key::Left,
        Key::Right,
        Key::End,
        Key::Backspace,
        Key::Delete,
    ];
    let mut rng = 32_u32;
    for _ in 0..1000 {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let pick = (rng >> 16) as usize;
        let event = if pick.is_multiple_of(3) {
            Event::Text(chunks[pick % chunks.len()].into())
        } else {
            modified(keys[(pick / 3) % keys.len()], rng & 1 != 0, rng & 2 != 0)
        };
        ui.handle(event);
        let s = ui.text(id).unwrap();
        let selection = ui.selection(id).unwrap();
        for i in [selection.start, selection.end] {
            assert!(i == s.len() || s.grapheme_indices(true).any(|(b, _)| b == i));
        }
    }
    Ok(())
}
