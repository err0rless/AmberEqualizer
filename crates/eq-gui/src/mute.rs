//! The mark for a muted microphone.

const RED: [f32; 3] = [232.0, 64.0, 56.0];

/// The mark alone, which Windows puts on the button in the taskbar. Square, with RGBA
/// pixels. The place for it is two thirds as wide as the logo, so the dot leaves most
/// of it free.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn badge(size: usize) -> Vec<u8> {
    let middle = size as f32 / 2.0;
    let radius = size as f32 * 0.3;
    let pixels = (0..size * size).flat_map(|i| {
        let (x, y) = ((i % size) as f32 + 0.5, (i / size) as f32 + 0.5);
        let distance = (x - middle).hypot(y - middle);
        let alpha = (radius - distance + 0.5).clamp(0.0, 1.0);
        let [r, g, b] = RED.map(|value| value as u8);
        [r, g, b, (255.0 * alpha).round() as u8]
    });
    pixels.collect()
}

/// Puts a red dot on a square icon of RGBA pixels.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn mark(rgba: &mut [u8], size: usize) {
    let radius = size as f32 * 0.27;
    let center = size as f32 - radius;
    for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % size) as f32 + 0.5, (i / size) as f32 + 0.5);
        let distance = (x - center).hypot(y - center);
        // A free ring lets it stand out from the logo.
        let ring = (radius + size as f32 * 0.07 - distance + 0.5).clamp(0.0, 1.0);
        let dot = (radius - distance + 0.5).clamp(0.0, 1.0);
        let below = f32::from(pixel[3]) * (1.0 - ring);
        let alpha = below.max(255.0 * dot);
        for (value, red) in pixel.iter_mut().zip(RED) {
            *value = (f32::from(*value) * (1.0 - dot) + red * dot).round() as u8;
        }
        pixel[3] = alpha.round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logo::Logo;

    #[test]
    fn the_badge_is_a_small_dot() {
        for size in [16, 24, 32] {
            let badge = badge(size);
            let at = |x: usize, y: usize| &badge[(y * size + x) * 4..][..4];
            assert_eq!(at(size / 2, size / 2), [232, 64, 56, 255]);
            assert_eq!(at(size / 2, size / 4)[3], 255);
            let edges = [(size / 2, 1), (1, size / 2), (size / 5, size / 5)];
            assert_eq!(edges.map(|(x, y)| at(x, y)[3]), [0; 3]);
        }
    }

    #[test]
    fn the_mark_is_seen_at_every_size() {
        for logo in Logo::ALL {
            for size in [16, 20, 24, 32] {
                let plain = logo.paint(size);
                let mut marked = plain.clone();
                mark(&mut marked, size);
                let at = |x: usize, y: usize| (y * size + x) * 4;
                let dot = at(size * 3 / 4, size * 3 / 4);
                assert_eq!(marked[dot..dot + 4], [232, 64, 56, 255]);
                // The rest stays recognizable.
                let far = at(size / 3, size / 3);
                assert_eq!(marked[far..far + 4], plain[far..far + 4]);
            }
        }
    }
}
