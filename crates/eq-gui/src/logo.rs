//! The logo. The build script paints it too, for the icon of the program file.

/// Name of the app wherever Windows shows it.
pub const NAME: &str = "rust-eq";
/// Vertical extent of the bars, relative to the size.
const BARS: [(f32, f32); 3] = [(0.35, 0.85), (0.1, 0.9), (0.25, 0.65)];

/// The accent of the theme, which the build script cannot read.
const BAR: [u8; 3] = [0xe0, 0x8a, 0x4c];
const GROUND: [u8; 3] = [0x26, 0x26, 0x26];

/// The bars on a rounded square, as rows of RGBA pixels.
pub fn paint(size: usize) -> Vec<u8> {
    /// Points per pixel and direction, for smooth edges.
    const FINE: usize = 4;
    let color_at = |x: f32, y: f32| {
        let radius = 0.22;
        let dx = (radius - x).max(x - (1.0 - radius)).max(0.0);
        let dy = (radius - y).max(y - (1.0 - radius)).max(0.0);
        if dx.hypot(dy) > radius {
            return None;
        }
        let on_bar = BARS.iter().enumerate().any(|(i, (top, bottom))| {
            let center = 0.27 + 0.23 * i as f32;
            (x - center).abs() <= 0.0625 && (*top..=*bottom).contains(&y)
        });
        Some(if on_bar { BAR } else { GROUND })
    };
    let at = |pixel: usize, part: usize| {
        (pixel as f32 + (part as f32 + 0.5) / FINE as f32) / size as f32
    };
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let parts = (0..FINE * FINE).filter_map(|i| color_at(at(x, i % FINE), at(y, i / FINE)));
            let (mut sum, mut count) = ([0; 3], 0);
            for color in parts {
                for (sum, part) in sum.iter_mut().zip(color) {
                    *sum += part as usize;
                }
                count += 1;
            }
            rgba.extend(sum.map(|sum| (sum / count.max(1)) as u8));
            rgba.push((count * 255 / (FINE * FINE)) as u8);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;

    #[test]
    fn the_logo_has_the_accent_of_the_theme() {
        let [r, g, b, _] = theme::ACCENT.to_array();
        assert_eq!(BAR, [r, g, b]);
    }
}
