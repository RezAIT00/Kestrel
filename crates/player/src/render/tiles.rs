use super::*;
use kestrel::{draw2d::Filter, math::IVec2, project::Board};
use kestrel_tiles::WorldRect;

impl Painter {
    pub(super) fn draw_tiles(
        &mut self,
        g: &mut Graphics,
        view: View,
        board: &Board,
        time: f32,
    ) -> Result<(), String> {
        let texture = match self.tiles {
            Some(id) => id,
            None => {
                let image = gallery::tile_atlas();
                let id = g
                    .upload_sprite(&image, Filter::Nearest)
                    .map_err(|e| e.to_string())?;
                self.tiles = Some(id);
                id
            }
        };
        let cam = view.camera2d();
        let world = WorldRect::new(
            view.plane(Vec2::ZERO, 0.).ok_or("invalid camera")?,
            view.plane(view.size, 0.).ok_or("invalid camera")?,
        );
        let l = &mut g.background;
        for placement in board.map.visible_tiles(world) {
            let kind = placement.tile.id;
            let c = placement.cell;
            let column = if kind <= 1 {
                (c.x * 13 + c.y * 7 + c.x * c.y * 3).rem_euclid(16) as u32
            } else {
                let mut mask = 0;
                for (i, offset) in [IVec2::NEG_Y, IVec2::X, IVec2::Y, IVec2::NEG_X]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(neighbor) = board.map.layers[0].get(c + offset) {
                        let other = neighbor.id;
                        if other == kind
                            || (kind == 6 && other == 5)
                            || (kind == 2 && (other == 4 || other == 5))
                        {
                            mask |= 1 << i;
                        }
                    }
                }
                mask
            };
            let min = cam.world_to_screen(placement.bounds.min, view.size).round();
            let max = cam.world_to_screen(placement.bounds.max, view.size).round();
            if !max.cmpgt(min).all() {
                continue;
            }
            let uv = Rect::new(column as f32 / 16., kind as f32 / 10., 1. / 16., 1. / 10.);
            l.sprite(Sprite::new(texture, Rect::from_min_size(min, max - min)).with_uv(uv));
        }
        // A few moving glints keep bodies of water alive as the camera pans.
        if board.size * cam.zoom > 14. {
            for p in board.map.visible_tiles(world).filter(|p| p.tile.id == 6) {
                let index = (p.cell.x * 577 + p.cell.y * 81) as f32;
                let t = time * 1.85 + index;
                if t.sin() < 0.45 {
                    continue;
                }
                let at = board.map.grid.tile_center(p.cell)
                    + vec2(0.16 * t.cos(), 0.106 * index.sin()) * board.size;
                let center = cam.world_to_screen(at, view.size);
                let r = board.size * cam.zoom * 0.13 * (t.sin() - 0.45);
                let color = vec4(0.87, 1., 0.86, 0.82);
                l.line(center - Vec2::X * r, center + Vec2::X * r, 1.5, color);
                l.line(center - Vec2::Y * r, center + Vec2::Y * r, 1.5, color);
            }
        }
        Ok(())
    }
}
