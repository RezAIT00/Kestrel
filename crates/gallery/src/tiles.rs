//! Original pixel-art terrain. Sixteen columns encode north/east/south/west
//! joins, or seeded decoration variants for non-connecting cells.
use super::Image;

const SIZE: u32 = 40;
const GRASS: u32 = 0x82b867;
const EARTH: u32 = 0x649457;

pub fn tile_atlas() -> Image {
    Image::from_fn(16 * SIZE, 10 * SIZE, |x, y| {
        let col = x / SIZE;
        let row = y / SIZE;
        let rgb = terrain(row, col, (x % SIZE) as i32, (y % SIZE) as i32);
        [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]
    })
    .expect("constant atlas dimensions")
}
fn noise(x: i32, y: i32, seed: u32) -> u32 {
    let n = (x as u32)
        .wrapping_mul(7919)
        .wrapping_add((y as u32).wrapping_mul(11597))
        .wrapping_add(seed.wrapping_mul(16987));
    let n = n.wrapping_mul(214013).wrapping_add(2531011);
    (n ^ (n >> 11)).wrapping_mul(17) >> 9
}
fn grass(x: i32, y: i32, seed: u32) -> u32 {
    let tuft = noise(x / 8, y / 8, seed);
    let u = x % 8;
    let v = y % 8;
    if tuft.is_multiple_of(8) {
        if matches!(
            (u, v),
            (1, 3) | (2, 4) | (2, 5) | (4, 4) | (4, 3) | (5, 2) | (6, 4) | (5, 5)
        ) {
            return EARTH;
        }
        if matches!((u, v), (2, 2) | (3, 4) | (4, 2) | (5, 4)) {
            return 0xbada6e;
        }
    }
    if noise(x, y, seed).is_multiple_of(71) {
        return 0x9ac85e;
    }
    if noise(x / 3, y / 3, seed).is_multiple_of(17) {
        0x79b362
    } else {
        GRASS
    }
}
fn terrain(row: u32, m: u32, x: i32, y: i32) -> u32 {
    let edges = [y, 39 - x, 39 - y, x];
    let mut distance = 40;
    let mut edge = 0;
    for (i, d) in edges.into_iter().enumerate() {
        if m & (1 << i) == 0 && d < distance {
            distance = d;
            edge = i;
        }
    }
    let base = grass(x, y, m);
    let n = noise(x, y, m);
    match row {
        0 => base,
        1 => {
            for (i, (cx, cy)) in [(10, 12), (21, 9), (16, 25), (30, 23), (27, 33)]
                .into_iter()
                .enumerate()
            {
                let dx = (x - cx).abs();
                let dy = (y - cy).abs();
                if dx < 2 && dy < 2 {
                    return 0xffc744;
                }
                if dx + dy <= 5 && dx * dy <= 4 {
                    return [0xffffc8, 0xf98c6b, 0xffebb4][(i + m as usize) % 3];
                }
                if dx + dy <= 6 || ((x - cx).abs() < 2 && y > cy && y < cy + 8) {
                    return 0x458557;
                }
            }
            base
        }
        2 | 3 => {
            let d = distance + (noise((x + 2) / 4, (y + 3) / 4, m) % 4) as i32;
            if d < 4 {
                return base;
            }
            if d < 5 {
                return 0xacac60;
            }
            if d < 7 {
                return 0xe3bb6b;
            }
            let patch = noise(x / 4, y / 3, m);
            if n.is_multiple_of(71) {
                return 0xb78954;
            }
            if patch.is_multiple_of(14) {
                return 0xffda8e;
            }
            if row == 3 { 0xffdb88 } else { 0xeec074 }
        }
        4 => {
            let dx = (x - 19).abs();
            let dy = (y - 19).abs();
            let corner = (dx + dy) > 34;
            if corner {
                return base;
            }
            if y >= 36 {
                return 0x567766;
            }
            if !(2..38).contains(&x) || y == 35 {
                return 0x839077;
            }
            if y < 4 || x < 4 {
                return 0xffedaf;
            }
            if x >= 35 || y >= 32 {
                return 0xb2ac81;
            }
            if (8..=30).contains(&x)
                && (8..=28).contains(&y)
                && (x == 8 || x == 30 || y == 8 || y == 28)
            {
                return 0xbeb788;
            }
            if (x - 19).abs() + (y - 18).abs() < 5 {
                return 0xefdaa3;
            }
            if noise(x / 3, y / 2, m).is_multiple_of(23) {
                return 0xdcc891;
            }
            0xd7c38d
        }
        5 => {
            if y >= 37 {
                return 0x40565a;
            }
            if !(4..33).contains(&y) {
                return if y == 1 || y == 33 {
                    0xf8b963
                } else {
                    0x844330
                };
            }
            let u = x % 10;
            if u == 0 {
                return 0x773a2d;
            }
            if u == 1 {
                return 0xffca71;
            }
            if u == 9 {
                return 0xa85235;
            }
            if (u == 4 || u == 5) && matches!(y, 6 | 7 | 29 | 30) {
                return 0x633e36;
            }
            if noise(x, y / 7, 3).is_multiple_of(11) {
                return 0xc67542;
            }
            [0xe59552, 0xd38546, 0xe19554, 0xeaa357][x as usize / 10]
        }
        6 | 9 => {
            let liquid = row == 6;
            let shore = distance + (noise(x / 5, y / 5, 11) % 3) as i32;
            if shore < 2 {
                return if liquid { 0x6d8650 } else { 0x7c4131 };
            }
            if shore < 5 {
                return if liquid { 0xb8e497 } else { 0xffac41 };
            }
            if shore < 7 {
                return if liquid { 0x69d6b5 } else { 0xf98235 };
            }
            let ripple = (y + (x / 9) % 2) % 13;
            if ripple == 2
                && (3..9).contains(&(x % 13))
                && noise(x / 13, y / 13, 3).is_multiple_of(3)
            {
                return if liquid { 0x7ee6c8 } else { 0xffec74 };
            }
            if !liquid {
                return if y < 9 || n.is_multiple_of(37) {
                    0xec5631
                } else {
                    0xc84231
                };
            }
            if shore < 12 {
                0x3ab5aa
            } else if noise(x / 10, y / 4, 2).is_multiple_of(8) {
                0x3db8ad
            } else {
                0x31a8ac
            }
        }
        7 => {
            if distance <= 1 {
                return 0x354953;
            }
            let shift = if y < 20 { 0 } else { 19 };
            let u = (x + shift) % 40;
            let v = y % 20;
            if u == 0 || v == 19 {
                0x41545c
            } else if v > 15 || distance <= 4 && edge == 2 {
                0x536677
            } else if u < 3 || v < 3 {
                0xb2c0a8
            } else if noise(x / 3, y / 4, m).is_multiple_of(8) {
                0x738788
            } else {
                0x889c96
            }
        }
        8 => {
            let sx = x - 19;
            let sy = y - 22;
            let outer = sx * sx + sy * sy;
            if outer > 412 && distance < 5 {
                return 0x2f654d;
            }
            if distance < 2 && edge == 2 {
                return 0x214e45;
            }
            let mut color = 0x275b48;
            for (i, (cx, cy, r)) in [
                (10, 22, 12),
                (28, 24, 12),
                (18, 27, 11),
                (30, 11, 10),
                (9, 10, 11),
                (19, 13, 12),
            ]
            .into_iter()
            .enumerate()
            {
                let dx = x - cx;
                let dy = y - cy;
                let d = dx * dx + dy * dy + (noise(x / 3, y / 3, i as u32) % 19) as i32;
                let d2 = (dx + 2).pow(2) + (dy + 3).pow(2);
                if d < r * r {
                    color = if dy > r - 5 {
                        0x215940
                    } else if d2 < 36 {
                        if i >= 4 { 0x72ae51 } else { 0x549746 }
                    } else if d2 < 73 {
                        0x478f50
                    } else if dy < 0 {
                        0x398452
                    } else {
                        0x317048
                    };
                    if d2 < 40 && n.is_multiple_of(7) {
                        color = 0x9bca5b;
                    }
                }
            }
            color
        }
        _ => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atlas_dimensions_and_variants() {
        let a = tile_atlas();
        assert_eq!((a.width, a.height), (640, 400));
        a.validate().unwrap();
        assert_ne!(
            &a.rgba[..4],
            &a.rgba[640 * 40 * 6 * 4..640 * 40 * 6 * 4 + 4]
        );
    }
}
