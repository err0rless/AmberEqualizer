//! Name and logos of the app. The build script uses them too, for the program file.

use serde::{Deserialize, Serialize};

/// Name of the app wherever Windows shows it.
pub const NAME: &str = "AmberEQ";

/// The pictures in a sheet, one below the other. `scripts/render-logos.sh` makes them.
const SIZES: [usize; 10] = [16, 20, 24, 28, 32, 40, 48, 64, 96, 256];

/// The user can choose between these. The program file contains them in this order and
/// shows the first one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Logo {
    #[default]
    Gem,
    Split,
    Ranges,
    Ripples,
}

impl Logo {
    pub const ALL: [Self; 4] = [Self::Gem, Self::Split, Self::Ranges, Self::Ripples];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gem => "깎은 보석",
            Self::Split => "나뉜 유리",
            Self::Ranges => "세 음역",
            Self::Ripples => "번지는 소리",
        }
    }

    fn sheet(self) -> &'static [u8] {
        match self {
            Self::Gem => include_bytes!("../assets/logo/gem.png"),
            Self::Split => include_bytes!("../assets/logo/split.png"),
            Self::Ranges => include_bytes!("../assets/logo/ranges.png"),
            Self::Ripples => include_bytes!("../assets/logo/ripples.png"),
        }
    }

    /// Rows of RGBA pixels.
    pub fn paint(self, size: usize) -> Vec<u8> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(self.sheet()))
            .read_info()
            .expect("the sheet is a picture");
        let row = reader.info().width as usize * 4;
        let mut sheet = vec![0; reader.output_buffer_size().expect("it is small")];
        reader.next_frame(&mut sheet).expect("the sheet is whole");
        let larger = SIZES.iter().position(|&known| known >= size);
        let index = larger.unwrap_or(SIZES.len() - 1);
        let top: usize = SIZES[..index].iter().sum();
        let known = SIZES[index];
        let rows = sheet.chunks_exact(row).skip(top).take(known);
        let picture: Vec<u8> = rows.flat_map(|row| &row[..known * 4]).copied().collect();
        if known == size {
            picture
        } else {
            resize(&picture, known, size)
        }
    }
}

/// Every new pixel is the mean of the area that it covers.
fn resize(rgba: &[u8], from: usize, to: usize) -> Vec<u8> {
    let scale = from as f32 / to as f32;
    // The pixels below a new one, and how much of each.
    let covered = |i: usize| {
        let (start, end) = (i as f32 * scale, (i + 1) as f32 * scale);
        (start as usize..(end.ceil() as usize).min(from))
            .map(move |j| (j, end.min(j as f32 + 1.0) - start.max(j as f32)))
    };
    let mut resized = Vec::with_capacity(to * to * 4);
    for y in 0..to {
        for x in 0..to {
            let (mut color, mut alpha, mut area) = ([0.0; 3], 0.0, 0.0);
            for (row, height) in covered(y) {
                for (column, width) in covered(x) {
                    let pixel = &rgba[(row * from + column) * 4..][..4];
                    let share = width * height;
                    let opaque = share * f32::from(pixel[3]);
                    // What cannot be seen has no colour.
                    for (sum, value) in color.iter_mut().zip(pixel) {
                        *sum += opaque * f32::from(*value);
                    }
                    alpha += opaque;
                    area += share;
                }
            }
            resized.extend(color.map(|sum| (sum / alpha.max(1e-6)).round() as u8));
            resized.push((alpha / area).round() as u8);
        }
    }
    resized
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_logo_has_every_size() {
        for logo in Logo::ALL {
            for size in SIZES.into_iter().chain([18, 60, 112, 300]) {
                let rgba = logo.paint(size);
                assert_eq!(rgba.len(), size * size * 4);
                let pixel = |x: usize, y: usize| &rgba[(y * size + x) * 4..][..4];
                assert!(
                    pixel(0, 0)[3] < 40,
                    "{logo:?} {size}: the corner is not free"
                );
                // A row or a sheet that is off by one would leave a side empty.
                let is_seen = |x: usize| (0..size).any(|y| pixel(x, y)[3] > 100);
                let left = (0..size).find(|&x| is_seen(x)).unwrap();
                let right = (0..size).rfind(|&x| is_seen(x)).unwrap();
                let margins = [left, size - 1 - right];
                assert!(
                    margins.iter().all(|margin| *margin <= size / 8),
                    "{logo:?} {size}: {margins:?}"
                );
            }
        }
    }

    #[test]
    fn the_mean_keeps_colours_at_an_edge() {
        let half = [[200, 100, 50, 255], [0, 0, 0, 0]].concat().repeat(2);
        assert_eq!(resize(&half, 2, 1), [200, 100, 50, 128]);
        assert_eq!(resize(&half, 2, 2), half);
    }
}
