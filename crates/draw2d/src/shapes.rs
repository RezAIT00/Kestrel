use crate::{
    DrawList, Rect, TextureId,
    font::WHITE_UV,
    list::{MAX_INDICES, MAX_VERTICES, rgba},
};
use glam::{Vec2, Vec4, vec2};
use std::{
    borrow::Cow,
    f32::consts::{FRAC_PI_2, TAU},
};

fn visible(c: Vec4) -> bool {
    c.is_finite() && c.w > 0.
}

fn transparent(mut c: [u8; 4]) -> [u8; 4] {
    c[3] = 0;
    c
}

impl DrawList {
    pub fn rect(&mut self, rect: Rect, color: Vec4) {
        if rect.is_empty() || !visible(color) {
            return;
        }
        self.quad(
            TextureId::BUILTIN,
            rect.corners(),
            [WHITE_UV; 4],
            [rgba(color); 4],
        );
    }

    /// Vertical, linear gradient in local space.
    pub fn gradient_rect(&mut self, rect: Rect, top: Vec4, bottom: Vec4) {
        self.gradient_quad(rect, [top, top, bottom, bottom]);
    }

    /// Piecewise-linear interpolation. Corner order is TL, TR, BR, BL.
    pub fn gradient_quad(&mut self, rect: Rect, colors: [Vec4; 4]) {
        if rect.is_empty() || !colors.iter().all(|c| c.is_finite()) {
            return;
        }
        self.quad(
            TextureId::BUILTIN,
            rect.corners(),
            [WHITE_UV; 4],
            colors.map(rgba),
        );
    }

    pub fn triangle(&mut self, a: Vec2, b: Vec2, c: Vec2, color: Vec4) {
        if !visible(color) {
            return;
        }
        let t = self.transform;
        let packed = rgba(color);
        self.emit(TextureId::BUILTIN, 3, 3, |out| {
            for p in [a, b, c] {
                out.solid(t.transform_point2(p), packed);
            }
            out.tri(0, 1, 2);
        });
    }

    /// Centered stroke, expanding equally inside and outside.
    pub fn rect_outline(&mut self, rect: Rect, width: f32, color: Vec4) {
        if rect.is_empty() {
            return;
        }
        if width >= rect.size().min_element() {
            self.rect(
                Rect::from_min_size(rect.min() - width * 0.5, rect.size() + width),
                color,
            );
        } else {
            self.polyline(&rect.corners(), true, width, color);
        }
    }

    pub fn circle(&mut self, center: Vec2, radius: f32, color: Vec4) {
        self.ellipse(center, Vec2::splat(radius), color);
    }

    pub fn ellipse(&mut self, center: Vec2, radii: Vec2, color: Vec4) {
        if !visible(color) || !radii.is_finite() || radii.min_element() <= 0. {
            return;
        }
        let count = 4 * self.quarter_segments(radii.max_element());
        // A single sin/cos per ellipse keeps particle rendering inexpensive.
        let step = Vec2::from_angle(TAU / count as f32);
        let mut unit = Vec2::X;
        let packed = rgba(color);
        self.smooth_fill(
            center,
            count,
            |_| {
                let p = center + unit * radii;
                let normal = vec2(unit.x * radii.y, unit.y * radii.x);
                unit = step.rotate(unit);
                (p, normal, packed)
            },
            packed,
        );
    }

    pub fn circle_outline(&mut self, center: Vec2, radius: f32, width: f32, color: Vec4) {
        if !radius.is_finite() || radius <= 0. || !visible(color) {
            return;
        }
        if width >= radius * 2. {
            self.circle(center, radius + width * 0.5, color);
            return;
        }
        let count = 4 * self.quarter_segments(radius);
        let mut points = [Vec2::ZERO; 256];
        for (i, p) in points[..count].iter_mut().enumerate() {
            *p = center + Vec2::from_angle(TAU * i as f32 / count as f32) * radius;
        }
        self.polyline(&points[..count], true, width, color);
    }

    /// Corner radii clamp to half the shortest side.
    pub fn rounded_rect(&mut self, rect: Rect, radius: f32, color: Vec4) {
        if visible(color) {
            self.rounded_gradient(rect, radius, color, color);
        }
    }

    pub fn rounded_gradient(&mut self, rect: Rect, radius: f32, top: Vec4, bottom: Vec4) {
        if rect.is_empty() || !radius.is_finite() || !top.is_finite() || !bottom.is_finite() {
            return;
        }
        if radius <= 0. {
            self.gradient_rect(rect, top, bottom);
            return;
        }
        let r = radius.min(rect.size().min_element() * 0.5);
        let corners = Rect::from_min_size(rect.min() + r, rect.size() - 2. * r).corners();
        let steps = self.quarter_segments(r);
        self.smooth_fill(
            rect.center(),
            4 * (steps + 1),
            |i| {
                let corner = i / (steps + 1);
                let phase = (i % (steps + 1)) as f32 / steps as f32;
                let normal = Vec2::from_angle((corner as f32 - 2. + phase) * FRAC_PI_2);
                let p = corners[corner] + normal * r;
                (p, normal, rgba(top.lerp(bottom, (p.y - rect.y) / rect.h)))
            },
            rgba(top.lerp(bottom, 0.5)),
        );
    }

    // Roughly a quarter-pixel sagitta per segment, capped for giant shapes.
    fn quarter_segments(&self, radius: f32) -> usize {
        let m = self.transform.matrix2;
        let scale = m.x_axis.length().max(m.y_axis.length());
        ((1.12 * (radius * scale).sqrt()).ceil() as usize).clamp(3, 64)
    }

    // Convex center fan plus a one-screen-pixel coverage strip. Transform
    // tangents first so the normal stays perpendicular under nonuniform scale.
    fn smooth_fill(
        &mut self,
        center: Vec2,
        count: usize,
        mut edge: impl FnMut(usize) -> (Vec2, Vec2, [u8; 4]),
        color: [u8; 4],
    ) {
        let t = self.transform;
        let center = t.transform_point2(center);
        let sign = t.matrix2.determinant().signum();
        self.emit(TextureId::BUILTIN, 1 + 2 * count, 9 * count, |out| {
            out.solid(center, color);
            for i in 0..count {
                let (p, normal, packed) = edge(i);
                let p = t.transform_point2(p);
                let n = t
                    .transform_vector2(normal.perp())
                    .perp()
                    .normalize_or_zero()
                    * (-sign);
                let inset = (p - center).dot(n).clamp(0., 0.5);
                out.solid(p - n * inset, packed);
                out.solid(p + n * 0.5, transparent(packed));
                let a = i * 2 + 1;
                let b = (i + 1) % count * 2 + 1;
                out.tri(0, a, b);
                out.quad(a, a + 1, b + 1, b);
            }
        });
    }

    /// Anti-aliased butt-capped line. Width is in local space, the fringe in
    /// framebuffer pixels. Fractional screen widths attenuate peak coverage.
    pub fn line(&mut self, a: Vec2, b: Vec2, width: f32, color: Vec4) {
        if !visible(color) || width <= 0. || !width.is_finite() {
            return;
        }
        let t = self.transform;
        let local = b - a;
        let delta = t.transform_vector2(local);
        let length = delta.length();
        if !length.is_finite() || length <= 0. {
            return;
        }
        let thickness = width * t.matrix2.determinant().abs() * (local.length() / length);
        if !thickness.is_finite() || thickness <= 0. {
            return;
        }
        let dir = delta / length;
        let center = t.transform_point2(a) + delta * 0.5;
        let extent = (vec2(length, thickness) - 1.).max(Vec2::ZERO) * 0.5;
        let mut packed = rgba(color);
        packed[3] = (packed[3] as f32 * length.min(1.) * thickness.min(1.)).round() as u8;
        // One core quad and a ring of four fading trapezoids. A subpixel
        // stroke collapses the core along the corresponding dimension.
        self.emit(TextureId::BUILTIN, 8, 30, |out| {
            for (half, c) in [(extent, packed), (extent + 1., transparent(packed))] {
                let x = dir * half.x;
                let y = dir.perp() * half.y;
                for p in [
                    center - x - y,
                    center + x - y,
                    center + x + y,
                    center - x + y,
                ] {
                    out.solid(p, c);
                }
            }
            out.quad(0, 1, 2, 3);
            for i in 0..4 {
                let next = (i + 1) % 4;
                out.quad(i, next, next + 4, i + 4);
            }
        });
    }

    /// Continuous miter joins, capped at four times the half-width. Repeated
    /// points are ignored. Closed paths implicitly connect the last point to
    /// the first. Long strokes split only at complete cross-sections.
    pub fn polyline(&mut self, points: &[Vec2], closed: bool, width: f32, color: Vec4) {
        if !visible(color) || width <= 0. || !width.is_finite() || points.len() < 2 {
            return;
        }
        let t = self.transform;
        let det = t.matrix2.determinant().abs();
        if !det.is_finite() || det == 0. || !points.iter().all(|p| p.is_finite()) {
            return;
        }
        let mut points = Cow::Borrowed(points);
        if points.windows(2).any(|p| p[0] == p[1]) {
            points.to_mut().dedup();
        }
        let mut p = points.as_ref();
        if closed && p.first() == p.last() {
            p = &p[..p.len() - 1];
        }
        let n = p.len();
        if n < 2 {
            return;
        }
        if n == 2 {
            self.line(p[0], p[1], width, color);
            return;
        }
        let packed = rgba(color);
        let fade = transparent(packed);
        let segment = |a: usize, b: usize| {
            let d = p[b] - p[a];
            let v = t.transform_vector2(d);
            let length = v.length();
            let dir = v.normalize_or_zero();
            // Distance between two transformed parallel edges.
            let thickness = width * det * (d.length() / length);
            (dir, thickness, length)
        };
        let rows = if closed { n + 1 } else { n + 2 };
        let max_pairs = (MAX_INDICES / 18).min(MAX_VERTICES / 4 - 1);
        let mut start = 0;
        while start + 1 < rows {
            let end = (start + max_pairs).min(rows - 1);
            self.emit(
                TextureId::BUILTIN,
                (end - start + 1) * 4,
                (end - start) * 18,
                |out| {
                    for row in start..=end {
                        let index = if closed {
                            row % n
                        } else {
                            row.saturating_sub(1).min(n - 1)
                        };
                        let mut center = t.transform_point2(p[index]);
                        let mut peak = packed;
                        let (normal, thickness) = if !closed && (index == 0 || index == n - 1) {
                            let first = index == 0;
                            let (dir, w, len) = if first {
                                segment(0, 1)
                            } else {
                                segment(n - 2, n - 1)
                            };
                            let cap = row == 0 || row == rows - 1;
                            let inward = if first { dir } else { -dir };
                            center += inward * if cap { -0.5 } else { 0.5 * len.min(1.) };
                            if cap {
                                peak = fade;
                            }
                            (dir.perp(), w)
                        } else {
                            let (d0, w0, _) = segment((index + n - 1) % n, index);
                            let (d1, w1, _) = segment(index, (index + 1) % n);
                            let bisector = (d0 + d1).normalize_or_zero();
                            let miter = if bisector == Vec2::ZERO {
                                d1
                            } else {
                                bisector / bisector.dot(d1).max(0.25)
                            };
                            (miter.perp(), (w0 + w1) * 0.5)
                        };
                        let inner = ((thickness - 1.) * 0.5).max(0.);
                        let outer = inner + 1.;
                        if thickness < 1. {
                            peak[3] = (peak[3] as f32 * thickness).round() as u8;
                        }
                        out.solid(center - normal * outer, fade);
                        out.solid(center - normal * inner, peak);
                        out.solid(center + normal * inner, peak);
                        out.solid(center + normal * outer, fade);
                        if row > start {
                            let offset = (row - start - 1) * 4;
                            for j in offset..offset + 3 {
                                out.quad(j, j + 1, j + 5, j + 4);
                            }
                        }
                    }
                },
            );
            start = end;
        }
    }
}
