use super::*;
mod labels;
mod palette;
mod terrain;
mod tiles;
use crate::content::Resources;
use kestrel::{
    draw3d::{AlphaMode, DirectionalLight, Fog, PointLight, ShadowSettings},
    geometry::{Aabb, Bvh},
    project::{Color, Object, Shape, Simulation},
};
use kestrel_gallery as gallery;
use std::collections::HashMap;

pub(super) fn chapter_top(sim: &Simulation) -> f32 {
    let counter = if sim.total > 0 && sim.objective.show_counter {
        68.0_f32
    } else {
        18.
    };
    sim.labels
        .iter()
        .filter(|(id, label)| {
            label.anchor == kestrel::project::Anchor::TopLeft
                && sim.object(*id).is_some_and(|o| o.visible)
        })
        .fold(counter, |bottom, (_, label)| {
            let height = kestrel::draw2d::measure_text(&label.render(sim), label.size).y;
            bottom.max(37. + label.offset.y + height)
        })
}

struct Shared {
    id: MeshId,
    bvh: Bvh,
}
#[derive(Default)]
pub struct Painter {
    land: Option<terrain::Resident>,
    tiles: Option<kestrel::draw2d::TextureId>,
    palette_ready: bool,
    shapes: HashMap<Shape, Shared>,
    pub imports: Resources,
    sprite_order: Vec<(i16, u32)>,
    pub unlit: bool,
    pub bypass_post: bool,
    pub bounds: bool,
}

impl Painter {
    pub fn pick(&self, sim: &Simulation, view: View, p: Vec2) -> Option<u32> {
        if view.flat {
            let mut hit = None;
            for o in sim.objects().filter(|o| o.visible) {
                if let Some(style) = o.sprite {
                    let xy = view.affine(o.model).inverse().transform_point2(p);
                    let inside = match style.shape {
                        kestrel::project::Glyph::Rect
                        | kestrel::project::Glyph::Deck
                        | kestrel::project::Glyph::Bulkhead
                        | kestrel::project::Glyph::Cargo
                        | kestrel::project::Glyph::Field => xy.abs().max_element() <= 0.5,
                        _ => xy.length_squared() < 0.288,
                    };
                    if inside {
                        hit = hit.max(Some((style.layer, o.id)));
                    }
                }
            }
            hit.map(|(_, id)| id).or_else(|| {
                let board = sim.board.as_ref().filter(|m| m.visible)?;
                let cell = board.cell(view.plane(p, 0.)?)?;
                board.map.layers[0].get(cell).map(|_| board.id)
            })
        } else {
            let camera = view.camera3d();
            let ray = camera.screen_ray(p, view.size)?;
            let mut best = f32::INFINITY;
            let mut hit = None;
            if let Some(t) = sim.terrain.as_ref().filter(|t| t.visible)
                && let Some(h) = t
                    .field
                    .raycast(ray.origin - t.translation, ray.direction, 10000.)
            {
                best = h.distance;
                hit = Some(t.id);
            }
            for o in sim.objects().filter(|o| o.visible) {
                if let Some(d) = self.imports.pick(o, ray, best) {
                    best = d;
                    hit = Some(o.id);
                    continue;
                }
                let Some(style) = o.mesh else {
                    continue;
                };
                if style.shape == Shape::Sea {
                    continue;
                }
                if let Some(shared) = self.shapes.get(&style.shape)
                    && let Some(h) = shared.bvh.cast(ray.transformed(o.model.inverse()), best)
                {
                    best = h.distance;
                    hit = Some(o.id);
                }
            }
            hit
        }
    }

    pub fn local_bounds(&self, o: &Object) -> Option<Aabb> {
        if let Some(bounds) = self.land.as_ref().and_then(|land| land.bounds(o.id)) {
            return Some(bounds);
        }
        if let Some(bounds) = self.imports.bounds(o.id) {
            return Some(bounds);
        }
        if let Some(mesh) = o.mesh
            && let Some(b) = self.shapes.get(&mesh.shape)
        {
            return b.bvh.bounds();
        }
        o.sprite.map(|_| Aabb {
            min: vec3(-0.5, -0.5, 0.),
            max: vec3(0.5, 0.5, 0.),
        })
    }

    fn ensure_shape(&mut self, g: &mut Graphics, shape: Shape) -> Result<(), String> {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.shapes.entry(shape) {
            let mesh = gallery::mesh(shape);
            let bvh = Bvh::build(&mesh).map_err(|e| e.to_string())?;
            let id = g.upload_mesh(&mesh).map_err(|e| e.to_string())?;
            slot.insert(Shared { id, bvh });
        }
        Ok(())
    }
    fn prepare(&mut self, g: &mut Graphics, sim: &Simulation) -> Result<(), String> {
        for object in sim.objects().filter(|o| o.visible) {
            if object.asset.is_some() {
                continue;
            }
            if let Some(m) = object.mesh {
                self.ensure_shape(g, m.shape)?;
            }
        }
        self.imports.sync(g, sim)
    }
}

impl App {
    fn model_for(&self, o: &Object, alpha: f32) -> Mat4 {
        if let Some(drag) = &self.drag
            && let Some(model) = drag.models.get(&o.id)
        {
            return *model;
        }
        if self.mode == Mode::Play {
            o.interpolated(alpha)
        } else {
            o.model
        }
    }

    pub fn paint_frame(&mut self, e: &Engine, g: &mut Graphics) -> Result<(), String> {
        let sim = &self.project.simulation;
        let env = sim.environment;
        g.post = kestrel::PostProcess {
            bloom: env.bloom,
            threshold: env.threshold,
            exposure: env.exposure,
            saturation: env.saturation,
            contrast: env.contrast,
            vignette: env.vignette,
            fringe: env.fringe,
            pixel_size: env.pixel_size,
        };
        if self.painter.bypass_post {
            g.post = kestrel::PostProcess::default();
        }
        self.painter.prepare(g, sim)?;
        if cfg!(target_arch = "wasm32") && self.editor && !self.painter.palette_ready {
            self.painter.palette_ready = true;
            self.painter.palette(g)?;
        }
        let mut view = self.view;
        if let Some(w) = &mut view.walk
            && self.mode == Mode::Play
            && let Some(player) = sim.player()
        {
            w.eye += player.interpolated(e.frame.alpha).w_axis.truncate() - player.center();
        }
        let size = view.size;
        let time = self.cursor.map_or(sim.tick as f32, |f| f as f32) * kestrel::project::DT;
        let alpha = e.frame.alpha;
        g.clear = env.sky.rgba(1.);
        gallery::backdrop(&mut g.background, env, size, time);
        if env.is_2d() && env.mountains {
            gallery::mountains(&mut g.background, size, view.target.truncate(), time);
        }
        if let Some(board) = &sim.board
            && board.visible
        {
            self.painter.draw_tiles(g, view, board, time)?;
        }
        g.camera = view.camera3d();
        g.lights.sun = DirectionalLight {
            direction: env.sun_direction.normalize(),
            color: env.sun.0,
            intensity: env.strength,
        };
        g.lights.ambient = env.ambient.0.powf(1.65);
        g.lights.fog = (env.fog > 0.).then_some(Fog {
            color: env.horizon.0,
            density: env.fog,
        });
        g.lights.shadows = (!view.flat && view.shadows).then_some(ShadowSettings {
            center: view.walk.map_or(view.target, |w| w.eye + w.forward * 5.),
            radius: view
                .walk
                .map_or((view.distance * 0.55).clamp(5., 64.), |_| 17.),
            resolution: 1024,
            bias: 0.00049,
        });
        g.lights.points.clear();
        if view.grid && view.walk.is_none() {
            let overlay = !view.flat && self.editor && self.mode == Mode::Edit;
            draw_grid(
                if overlay {
                    &mut g.canvas
                } else {
                    &mut g.background
                },
                view,
            );
        }
        self.painter.sprite_order.clear();
        let terrain = self
            .sculpt
            .as_ref()
            .and_then(|s| s.draft.as_ref())
            .or(sim.terrain.as_ref());
        let origin = terrain
            .and_then(|t| sim.object(t.id))
            .map_or(Mat4::IDENTITY, |o| self.model_for(o, alpha));
        self.painter.landscape(g, terrain, origin)?;
        let hidden = if view.walk.is_some_and(|w| w.first_person) {
            sim.player().map(|p| p.id)
        } else {
            None
        };
        for o in sim.objects().filter(|o| o.visible) {
            let m = self.model_for(o, alpha);
            if let Some(l) = o.light {
                g.lights.points.push(PointLight {
                    position: m.w_axis.truncate(),
                    color: l.color.0,
                    intensity: l.intensity,
                    range: l.range,
                });
            }
            if Some(o.id) == hidden {
                continue;
            }
            if view.flat {
                if let Some(s) = o.sprite {
                    self.painter.sprite_order.push((s.layer, o.id));
                }
            } else if o.asset.is_some() {
                self.painter
                    .imports
                    .draw_model(g, o, m, time, self.painter.unlit)?;
            } else if let Some(s) = o.mesh {
                let mesh = self.painter.shapes[&s.shape].id;
                if let Some(mut material) = self.painter.imports.material(o.id) {
                    material.base_color *= o.tint.extend(1.);
                    material.unlit |= self.painter.unlit;
                    g.scene.draw(mesh, m, material);
                    continue;
                }
                let unlit = self.painter.unlit || s.unlit;
                let mat = Material {
                    base_color: (s.color.0 * o.tint).extend(s.opacity),
                    metallic: s.metallic,
                    roughness: s.roughness,
                    emissive: s.color.0 * s.glow,
                    alpha_mode: if s.opacity < 1. {
                        AlphaMode::Blend
                    } else {
                        AlphaMode::Opaque
                    },
                    cast_shadows: s.cast,
                    receive_shadows: s.receive,
                    unlit,
                    ..Default::default()
                };
                g.scene.draw(mesh, m, mat);
            }
        }
        self.effects.render(g, view)?;
        self.painter.sprite_order.sort_unstable();
        for &(_, id) in &self.painter.sprite_order {
            let o = sim.object(id).unwrap();
            let mut style = o.sprite.unwrap();
            style.color.0 *= o.tint;
            let model = view.affine(self.model_for(o, alpha));
            if let Some(texture) = self.painter.imports.sprite(id) {
                g.world2d.push_transform(model);
                let uv = match (o.sheet, self.project.media().get(&id)) {
                    (Some(s), Some(kestrel::project::AssetInfo::Image { width, height })) => {
                        let [x, y, w, h] = s.uv(time, *width, *height);
                        Rect::new(x, y, w, h)
                    }
                    _ => Rect::UNIT,
                };
                g.world2d.sprite(
                    Sprite::new(texture, Rect::new(-0.5, -0.5, 1., 1.))
                        .with_uv(uv)
                        .with_tint(style.color.rgba(style.opacity)),
                );
                g.world2d.pop_transform();
            } else {
                gallery::sprite(&mut g.world2d, style, model, time, id);
            }
        }
        if let Some(s) = &self.sculpt {
            s.overlay(&mut g.canvas, view, terrain);
        } else if self.brush.is_some() {
            self.brush_overlay(&mut g.canvas);
        } else if self.mode != Mode::Play && self.editor && !self.scrubbing && view.gizmos {
            if self.painter.bounds {
                for o in sim.objects().filter(|o| o.visible) {
                    if let Some(bounds) = self.painter.local_bounds(o) {
                        outline(
                            &mut g.canvas,
                            view,
                            self.model_for(o, alpha),
                            bounds,
                            vec4(0.7, 0.92, 1., 0.4),
                        );
                    }
                }
            }
            if let Some(o) = self
                .selection
                .and_then(|id| sim.object(id))
                .filter(|o| o.visible)
            {
                let model = self.model_for(o, alpha);
                if let Some(b) = self.painter.local_bounds(o) {
                    outline(&mut g.canvas, view, model, b, vec4(1., 0.79, 0.26, 0.85));
                }
                self.gizmo(&mut g.canvas, model.w_axis.truncate());
            }
        }
        for p in &self.sparks {
            kestrel::effects::sprites(&mut g.world2d, p, None);
        }
        if self.hud {
            labels::draw(&mut g.canvas, view, sim);
            if self.player_overlay() {
                self.paint_hud(&mut g.canvas);
                if let Some(pad) = self.pad() {
                    pad.draw(&mut g.canvas, &e.input);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.editor && self.mode == Mode::Edit && self.hud {
            let scale = if size.x < 920. { 1.5 } else { 2. };
            let header = if size.x < 700. {
                "EDIT  CTRL S SAVE  SPACE PLAY"
            } else {
                "EDIT   1-4 TOOLS   F FOCUS   CTRL S SAVE   SPACE PLAY   ESC QUIT"
            };
            let dirty = self.document.dirty(&self.project);
            g.canvas.rounded_rect(
                Rect::new(
                    12.,
                    12.,
                    (header.len() as f32 * 6. + 16.) * scale + 17.,
                    20. + 8. * scale,
                ),
                9.,
                vec4(0.032, 0.063, 0.112, 0.87),
            );
            g.canvas.text(header, vec2(24., 22.), scale, Vec4::ONE);
            if dirty {
                g.canvas.text(
                    "*",
                    vec2(28. + header.len() as f32 * 6. * scale, 22.),
                    scale,
                    Color::rgb(0xffbf67).rgba(1.),
                );
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(info) = self.document.status() {
            g.canvas.text(
                info,
                vec2(22., size.y - 40.),
                2.,
                Color::rgb(0xb5fcd0).rgba(1.),
            );
        }
        if let Some(last) = self
            .notifications
            .last()
            .filter(|_| !self.editor || !cfg!(target_arch = "wasm32"))
        {
            g.canvas.text(
                last,
                vec2(22., size.y - 72.),
                1.5,
                Color::rgb(0xffc57a).rgba(1.),
            );
        }
        Ok(())
    }

    fn paint_hud(&self, l: &mut DrawList) {
        let sim = &self.project.simulation;
        let size = self.view.size;
        let ink = vec4(0.032, 0.063, 0.112, 0.84);
        let gold = vec4(1., 0.78, 0.28, 1.);
        let scale = if size.x < 620. { 1.5 } else { 2. };
        if sim.environment.radar && !sim.ended() {
            radar(l, self.view, sim);
        }
        if sim.walk.is_some() && !sim.ended() && self.mode == Mode::Play {
            let point = size * 0.5;
            l.circle(point, 3.15, ink);
            l.circle(point, 1.75, Vec4::ONE);
        }
        if sim.total > 0 && sim.objective.show_counter {
            let width =
                (format!("{} / {}", sim.collected, sim.total).len() as f32 * scale * 6.) + 54.;
            l.rounded_rect(Rect::new(18., 18., width, 41.), 12., ink);
            let p = vec2(39., 38.);
            l.triangle(p - Vec2::Y * 11., p - Vec2::X * 7., p + Vec2::X * 7., gold);
            l.triangle(
                p + Vec2::Y * 11.,
                p - Vec2::X * 7.,
                p + Vec2::X * 7.,
                vec4(1., 0.57, 0.13, 1.),
            );
            l.text(
                &format!("{} / {}", sim.collected, sim.total),
                vec2(57., 39. - scale * 4.),
                scale,
                Vec4::ONE,
            );
        }
        if let Some(c) = &self.campaign {
            let free = !sim.has_goal();
            let y = chapter_top(sim);
            let label = if free {
                if c.has_next() {
                    "NEXT  >".to_string()
                } else {
                    "RESTART".to_string()
                }
            } else {
                format!("LEVEL {} / {}", c.index() + 1, c.game().len())
            };
            let w = if free {
                134.
            } else {
                label.len() as f32 * 9. + 24.
            };
            let h = if free { 41. } else { 28. };
            l.rounded_rect(Rect::new(18., y, w, h), 9., ink);
            centered(l, &label, vec2(18. + w * 0.5, y + h * 0.5), 1.5, gold);
        }
        let msg = if sim.complete() {
            Some(sim.objective.win.as_str())
        } else if sim.failed() {
            Some(sim.objective.lose.as_str())
        } else if self.mode == Mode::Pause {
            Some("PAUSED")
        } else {
            None
        };
        if let Some(message) = msg.filter(|_| !self.scrubbing) {
            let w = (size.x - 30.).clamp(160., 396.);
            let c = size * 0.5;
            if let Some(chapters) = self.campaign.as_ref().filter(|_| sim.complete()) {
                let points = chapters
                    .checkpoint()
                    .best
                    .iter()
                    .flatten()
                    .map(|s| u64::from(s.score))
                    .sum::<u64>();
                let seconds =
                    sim.end_tick().unwrap_or(sim.tick) as f64 / kestrel::project::HZ as f64;
                let result = format!("TOTAL {points}    {seconds:.2} S");
                l.rounded_rect(Rect::new(c.x - w * 0.5, c.y - 91., w, 32.), 10., ink);
                centered(
                    l,
                    &result,
                    c - Vec2::Y * 75.,
                    1.5_f32.min((w - 15.) / (6. * result.len() as f32)),
                    Vec4::ONE,
                );
            }
            l.rounded_rect(Rect::new(c.x - w * 0.5, c.y - 53., w, 106.), 18., ink);
            centered(
                l,
                message,
                c - Vec2::Y * 14.,
                ((w - 24.) / (message.len() as f32 * 6.)).min(if w >= 360. { 3. } else { 2. }),
                if sim.failed() {
                    Color::rgb(0xff927d).rgba(1.)
                } else {
                    gold
                },
            );
            centered(
                l,
                if let Some(c) = self.campaign.as_ref().filter(|_| sim.complete()) {
                    if c.has_next() {
                        "ENTER OR TAP FOR NEXT LEVEL"
                    } else {
                        "ENTER OR TAP TO START OVER"
                    }
                } else if sim.ended() {
                    "R OR TAP TO REPLAY"
                } else {
                    "SPACE OR TAP TO RESUME"
                },
                c + Vec2::Y * 21.,
                1.5_f32.min((w - 20.) / (27. * 6.)),
                Vec4::ONE,
            );
        }
        if sim.objective.show_hints && (sim.tick < 420 || self.mode == Mode::Pause) {
            let text = if sim.walk.is_some() {
                if self.pad().is_some() {
                    "SWIPE TO LOOK"
                } else if size.x > 830. {
                    "WASD  MOVE   CLICK / DRAG  LOOK   SPACE  JUMP   SHIFT  USE   P  AUTO   ENTER  PAUSE"
                } else if size.x > 480. {
                    "WASD  MOVE   DRAG  LOOK   SPACE  JUMP   P  AUTO"
                } else {
                    "DRAG TO LOOK"
                }
            } else if self.pad().is_some() {
                if sim.platform.is_some() {
                    "STEER AND JUMP"
                } else {
                    "STEER OR TAP TO MOVE"
                }
            } else if sim.platform.is_some() {
                if size.x > 620. {
                    "A D  RUN     W / SHIFT  JUMP     P  AUTO     R  RESET"
                } else {
                    "TAP ABOVE TO JUMP"
                }
            } else if sim.player().is_some() {
                if size.x > 660. {
                    "WASD  MOVE    SHIFT  BOOST    P  AUTO    M  SOUND    R  RESET"
                } else {
                    "TAP TO MOVE    M  SOUND"
                }
            } else {
                "SPACE  PAUSE     R  RESET"
            };
            let w = text.len() as f32 * 9. + 31.;
            let c = vec2(size.x * 0.5, size.y - 31.);
            l.rounded_rect(Rect::new(c.x - w * 0.5, c.y - 16., w, 32.), 10., ink);
            centered(l, text, c, 1.5, Vec4::ONE);
        }
        if let Some(point) = self.pointer_target {
            let pos = sim.environment.lift(point);
            if let Some(p) = self.view.screen(pos) {
                l.circle_outline(p, 10., 2., gold);
            }
        }
    }
}
fn radar(l: &mut DrawList, view: View, sim: &Simulation) {
    let (Some(controller), Some(player)) = (sim.controller(), sim.player()) else {
        return;
    };
    if view.size.x < 262. || view.size.y < 182. || sim.total == 0 {
        return;
    }
    let radius = (view.size.min_element() * 0.087).clamp(37., 60.);
    let c = vec2(view.size.x - radius - 18., radius + 18.);
    let rim = vec4(0.73, 0.91, 1., 0.25);
    let bg = vec4(0.032, 0.063, 0.112, 0.82);
    l.circle(c, radius, bg);
    l.circle_outline(c, radius - 1., 1., rim);
    l.circle_outline(c, radius * 0.55, 1., rim * 0.85);
    for i in 0..16 {
        let d = Vec2::from_angle(i as f32 * std::f32::consts::TAU / 16.);
        l.line(
            c + d * (radius - 6.),
            c + d * (radius - 2.),
            if i % 4 == 0 { 2. } else { 1. },
            rim,
        );
    }
    let bounds = controller.bounds;
    let span = (bounds.z - bounds.x).max(bounds.w - bounds.y).max(0.01) * 0.68;
    let rot = kestrel::math::Mat2::from_angle(if view.flat {
        0.
    } else {
        sim.walk.map_or(view.yaw, |w| -w.yaw.to_radians())
    });
    let project = |delta: Vec2| c + (rot * delta / span).clamp_length_max(1.) * (radius - 9.);
    let at = sim.environment.planar(player.center());
    for obstacle in sim.blockers().iter().take(256) {
        let point = obstacle.center;
        let r = obstacle.extent().max_element();
        if at.distance(point) < span {
            l.circle(
                project(point - at),
                (r / span * (radius - 9.)).clamp(1.5, radius * 0.28),
                rim,
            );
        }
    }
    for item in sim.pickups().take(128) {
        let p = project(sim.environment.planar(item.center()) - at);
        let a = vec2(3.5, 0.);
        let b = vec2(0., 5.);
        l.triangle(p - a, p - b, p + a, vec4(1., 0.91, 0.51, 1.));
        l.triangle(p - a, p + b, p + a, vec4(1., 0.57, 0.1, 1.));
    }
    l.circle(c, 5.3, bg);
    l.circle(c, 3.4, vec4(0.48, 1., 0.86, 1.));
}

fn centered(l: &mut DrawList, s: &str, c: Vec2, scale: f32, color: Vec4) {
    let sz = kestrel::draw2d::measure_text(s, scale);
    l.text(s, (c - sz * 0.5).round(), scale, color);
}

fn draw_grid(l: &mut DrawList, view: View) {
    let color = vec4(0.7, 0.93, 1., 0.16);
    if view.flat {
        let cam = view.camera2d();
        let step = cam.zoom * 10_f32.powf((28. / cam.zoom).log10().ceil());
        let center = cam.world_to_screen(Vec2::ZERO, view.size);
        for axis in 0..2 {
            let count = (view.size[axis] / step).ceil() as i32;
            for i in 0..count {
                let mut a = Vec2::ZERO;
                a[axis] = center[axis].rem_euclid(step) + i as f32 * step;
                let mut b = a;
                b[1 - axis] = view.size[1 - axis];
                l.line(a, b, 1., color);
            }
        }
    } else {
        let unit = 10_f32.powf((view.distance * 0.023).log10().ceil());
        let center = (view.target / unit).round() * unit * vec3(1., 0., 1.);
        for i in -30..=30 {
            let d = i as f32 * unit;
            for (a, b) in [(Vec3::X, Vec3::Z), (Vec3::Z, Vec3::X)] {
                for j in -6..6 {
                    let start = center + a * d + b * (j as f32 * unit * 5.);
                    let end = start + b * (unit * 5.);
                    if let (Some(p), Some(q)) = (view.screen(start), view.screen(end)) {
                        l.line(p, q, 1., color);
                    }
                }
            }
        }
    }
}
fn outline(l: &mut DrawList, view: View, m: Mat4, bounds: Aabb, color: Vec4) {
    let points: [Option<Vec2>; 8] = std::array::from_fn(|i| {
        let mut p = bounds.min;
        for axis in 0..3 {
            if i & (1 << axis) != 0 {
                p[axis] = bounds.max[axis];
            }
        }
        view.screen(m.transform_point3(p))
    });
    for (i, &p) in points.iter().enumerate() {
        if view.flat && i >= 4 {
            continue;
        }
        for axis in 0..if view.flat { 2 } else { 3 } {
            if i & (1 << axis) == 0
                && let (Some(a), Some(b)) = (p, points[i | (1 << axis)])
            {
                l.line(a, b, 1.3, color);
            }
        }
    }
}
