use super::*;
use kestrel::{draw2d::measure_text, project::Anchor};

pub(super) fn draw(l: &mut DrawList, view: View, sim: &Simulation) {
    let size = view.size;
    let margin = Vec2::splat(20.);
    let present = |anchor| {
        sim.labels
            .iter()
            .any(|(id, l)| l.anchor == anchor && sim.object(*id).is_some_and(|o| o.visible))
    };
    let split_top = present(Anchor::TopLeft) && present(Anchor::TopRight);
    let split_bottom = present(Anchor::BottomLeft) && present(Anchor::BottomRight);
    for (id, label) in &sim.labels {
        let Some(object) = sim.object(*id).filter(|o| o.visible) else {
            continue;
        };
        let text = label.render(sim);
        let natural = measure_text(&text, label.size);
        let width = match label.anchor {
            Anchor::TopLeft | Anchor::TopRight if split_top => size.x * 0.5,
            Anchor::BottomLeft | Anchor::BottomRight if split_bottom => size.x * 0.5,
            _ => size.x,
        };
        let fit = ((width - 2. * margin.x) / natural.x.max(1.))
            .min((size.y - 2. * margin.y) / natural.y.max(1.))
            .clamp(0.05, 1.);
        let scale = label.size * fit;
        let extent = natural * fit;
        let center = size / 2.;
        let lo = margin + extent / 2.;
        let hi = size - lo;
        let at = match label.anchor {
            Anchor::World => {
                let Some(p) = view.screen(object.center()) else {
                    continue;
                };
                p
            }
            Anchor::TopLeft => lo,
            Anchor::TopRight => vec2(hi.x, lo.y),
            Anchor::Top => vec2(center.x, lo.y),
            Anchor::Center => center,
            Anchor::Bottom => vec2(center.x, hi.y),
            Anchor::BottomLeft => vec2(lo.x, hi.y),
            Anchor::BottomRight => hi,
        } + label.offset;
        let origin = (at - extent / 2.).round();
        if (origin + extent).cmplt(Vec2::splat(-16.)).any()
            || origin.cmpgt(size + Vec2::splat(16.)).any()
        {
            continue;
        }
        if label.panel {
            let bg = vec4(0.028, 0.047, 0.087, 0.88);
            l.rounded_rect(
                Rect::new(
                    origin.x - 11.,
                    origin.y - 8.,
                    extent.x + 22.,
                    extent.y + 15.,
                ),
                8.,
                bg,
            );
        }
        l.text(
            &text,
            origin,
            scale,
            (label.color.0 * object.tint).extend(1.),
        );
    }
}
