use super::{Recipe, Theme};
use glam::{Vec2, vec2};
use kestrel_ecs::Rng;
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Layout {
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<String>,
    /// Coordinates from the top-left of the board, in cells.
    pub start: Vec2,
    pub goals: Vec<Vec2>,
    pub enemies: Vec<Vec2>,
}

impl Layout {
    pub fn half(&self) -> Vec2 {
        vec2(self.width as f32, self.height as f32) * 0.5
    }
    pub fn build(spec: Recipe, rng: &mut Rng) -> Self {
        let (cols, rows) = spec.size.rooms();
        let (w, h) = (3 * cols + 1, 3 * rows + 1);
        let mut tiles = vec![vec![b's'; w]; h];
        let pos = |i: usize| ((i % cols) * 3 + 2, (i / cols) * 3 + 2);
        let center = |i| {
            let (x, y) = pos(i);
            vec2(x as f32, y as f32)
        };
        let mut neighbors = Vec::new();
        for i in 0..cols * rows {
            let (x, y) = pos(i);
            for row in &mut tiles[y - 1..=y] {
                for cell in &mut row[x - 1..=x] {
                    *cell = if spec.theme == Theme::Forge {
                        b'p'
                    } else if rng.unit() < 0.14 {
                        b'f'
                    } else {
                        b'g'
                    };
                }
            }
            if i % cols + 1 < cols {
                neighbors.push((i, i + 1));
            }
            if i / cols + 1 < rows {
                neighbors.push((i, i + cols));
            }
        }
        // Randomized Kruskal joins every room. A few additional doors give
        // alternate approaches, including escape routes around patrols.
        rng.shuffle(&mut neighbors);
        let mut parent: Vec<_> = (0..cols * rows).collect();
        let representative = |mut i: usize, parents: &[usize]| {
            while i != parents[i] {
                i = parents[i];
            }
            i
        };
        for (a, b) in neighbors {
            let ra = representative(a, &parent);
            let rb = representative(b, &parent);
            if ra == rb && rng.unit() > 0.23 {
                continue;
            }
            parent[ra] = rb;
            let (x, y) = pos(a);
            let path = if spec.theme == Theme::Forge {
                b'b'
            } else {
                b'r'
            };
            if b == a + 1 {
                tiles[y - 1][x + 1] = path;
                tiles[y][x + 1] = path;
            } else {
                tiles[y + 1][x - 1] = path;
                tiles[y + 1][x] = path;
            }
        }
        for (y, row) in tiles.iter_mut().enumerate() {
            for (x, tile) in row.iter_mut().enumerate() {
                if *tile != b's' {
                    continue;
                }
                let border = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
                if spec.theme == Theme::Forge {
                    if border || rng.unit() < 0.45 {
                        *tile = b'l';
                    }
                } else if border {
                    *tile = b'w';
                } else if rng.unit() < 0.64 {
                    *tile = b't';
                }
            }
        }
        let mut rooms = (0..cols * rows).collect::<Vec<_>>();
        rng.shuffle(&mut rooms);
        let start = center(rooms.pop().unwrap());
        let mut goals = Vec::new();
        let mut enemies = Vec::new();
        // Sample several rooms for each pickup and spread them out. All
        // positions, including patrol origins, are distinct open cells.
        for _ in 0..spec.pickups {
            let count = rooms.len().min(4);
            let index = (0..count)
                .max_by(|&a, &b| {
                    let separation = |i: usize| {
                        let p = center(rooms[i]);
                        goals
                            .iter()
                            .copied()
                            .chain([start])
                            .map(|q| p.distance_squared(q))
                            .fold(f32::INFINITY, f32::min)
                    };
                    separation(a).total_cmp(&separation(b))
                })
                .unwrap();
            goals.push(center(rooms.swap_remove(index)));
        }
        for i in rooms.iter().take(usize::from(spec.enemies)) {
            enemies.push(center(*i));
        }
        Self {
            width: w,
            height: h,
            tiles: tiles
                .into_iter()
                .map(|row| String::from_utf8(row).unwrap())
                .collect(),
            start,
            goals,
            enemies,
        }
    }

    /// Greedily merge adjacent solid cells into rectangular wall runs.
    pub fn walls(&self) -> Vec<(Vec2, Vec2)> {
        let mut used = vec![false; self.width * self.height];
        let mut out = Vec::new();
        let solid =
            |x: usize, y: usize| matches!(self.tiles[y].as_bytes()[x], b'w' | b's' | b't' | b'l');
        for y in 0..self.height {
            for x in 0..self.width {
                if used[y * self.width + x] || !solid(x, y) {
                    continue;
                }
                let mut x2 = x + 1;
                while x2 < self.width && !used[y * self.width + x2] && solid(x2, y) {
                    x2 += 1;
                }
                let mut y2 = y + 1;
                while y2 < self.height
                    && (x..x2).all(|col| !used[y2 * self.width + col] && solid(col, y2))
                {
                    y2 += 1;
                }
                for row in y..y2 {
                    used[row * self.width + x..row * self.width + x2].fill(true);
                }
                let size = vec2((x2 - x) as f32, (y2 - y) as f32);
                out.push((vec2(x as f32, y as f32) + size * 0.5 - self.half(), size));
            }
        }
        out
    }
}
