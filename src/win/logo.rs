//! The LGKeys mark: a TV with radio waves on both sides, drawn at any size.
//! Shapes sit on a 32 by 32 grid.
pub(super) type Rgb = [u8; 3];

pub(super) const LIGHT: [Rgb; 2] = [[0xf1, 0xf1, 0xef], [0xb9, 0xbc, 0xc0]];
pub(super) const DARK: [Rgb; 2] = [[0x14, 0x15, 0x16], [0x5d, 0x61, 0x65]];

fn block(x: f32, y: f32, [left, top, width, height]: [f32; 4], radius: f32) -> f32 {
    let dx = (x - left - width / 2.).abs() - width / 2. + radius;
    let dy = (y - top - height / 2.).abs() - height / 2. + radius;
    dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius
}

// The left wave. The right one is its mirror image.
fn wave(x: f32, y: f32) -> f32 {
    const RADIUS: f32 = 13.;
    const HALF_HEIGHT: f32 = 6.5;
    const LEFT: f32 = 3.5;
    let reach = (RADIUS * RADIUS - HALF_HEIGHT * HALF_HEIGHT).sqrt();
    let dx = x - (LEFT + reach);
    let dy = (y - 14.5).abs();
    let line = if dx < 0. && dy * reach <= -dx * HALF_HEIGHT {
        (dx.hypot(dy) - RADIUS).abs()
    } else {
        (x - LEFT).hypot(dy - HALF_HEIGHT)
    };
    line - 1.3
}

/// The mark on a dark rounded square, for the taskbar.
pub(super) fn tile(size: u32) -> Vec<u8> {
    let inner = size * 27 / 32 / 2 * 2;
    let edge = (size - inner) / 2;
    let scale = size as f32 / 32.;
    let mark = draw(inner, LIGHT);
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for row in 0..size {
        for column in 0..size {
            let x = (column as f32 + 0.5) / scale;
            let y = (row as f32 + 0.5) / scale;
            let alpha = (0.5 - block(x, y, [0., 0., 32., 32.], 5.) * scale).clamp(0., 1.);
            let (mut color, inside) = ([14, 15, 16], edge..edge + inner);
            if inside.contains(&row) && inside.contains(&column) {
                let at = (((row - edge) * inner + column - edge) * 4) as usize;
                let cover = u32::from(mark[at + 3]);
                for (base, &top) in color.iter_mut().zip(&mark[at..at + 3]) {
                    *base =
                        ((u32::from(*base) * (255 - cover) + u32::from(top) * cover) / 255) as u8;
                }
            }
            pixels.extend(color);
            pixels.push((alpha * 255.).round() as u8);
        }
    }
    pixels
}

/// Straight (not premultiplied) RGBA pixels, row by row.
pub(super) fn draw(size: u32, [tv, waves]: [Rgb; 2]) -> Vec<u8> {
    let scale = size as f32 / 32.;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for row in 0..size {
        for column in 0..size {
            let x = (column as f32 + 0.5) / scale;
            let y = (row as f32 + 0.5) / scale;
            let screen = block(x, y, [7., 8., 18., 13.], 1.5);
            let stand = block(x, y, [11., 23., 10., 2.5], 0.);
            let body = screen.min(stand);
            let sides = wave(16. - (x - 16.).abs(), y);
            let (distance, color) = if body < sides {
                (body, tv)
            } else {
                (sides, waves)
            };
            let alpha = (0.5 - distance * scale).clamp(0., 1.);
            pixels.extend(color);
            pixels.push((alpha * 255.).round() as u8);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_symmetrical_with_clear_corners() {
        for size in [16, 20, 24, 32, 48] {
            let pixels = draw(size, LIGHT);
            assert_eq!(pixels.len() as u32, size * size * 4);
            let at = |x: u32, y: u32| &pixels[((y * size + x) * 4) as usize..][..4];
            assert_eq!(at(0, 0)[3], 0);
            assert_eq!(at(size / 2, size * 14 / 32), [0xf1, 0xf1, 0xef, 255]);
            for y in 0..size {
                for x in 0..size / 2 {
                    let gap = at(x, y)[3].abs_diff(at(size - 1 - x, y)[3]);
                    assert!(gap <= 1, "{size}: {x},{y}");
                }
            }
        }
    }
}
