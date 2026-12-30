//! How dynamic bands get to the plugin: each has a parameter for every value.

use eq_core::{Band, FilterKind, MAX_BANDS};

/// First letters of the names of the parameters of a band. Its number follows.
const FIELDS: [char; 5] = ['S', 'F', 'G', 'Q', 'T'];
/// Number of parameters.
pub const COUNT: usize = FIELDS.len() * MAX_BANDS;

/// Kinds with a gain, by the value of their parameter.
const SHAPES: [FilterKind; 3] = [
    FilterKind::Peak,
    FilterKind::LowShelf,
    FilterKind::HighShelf,
];

/// Names and values for the dynamic ones of the given bands, separated by spaces.
/// It is empty without any.
pub fn parameters(bands: &[Band]) -> String {
    let dynamic = bands.iter().filter(|b| b.is_dynamic());
    let mut parts = Vec::new();
    for (i, band) in dynamic.take(MAX_BANDS).enumerate() {
        let shape = SHAPES.iter().position(|kind| *kind == band.kind);
        let (Some(shape), Some(threshold)) = (shape, band.threshold_db) else {
            continue;
        };
        let values = [shape as f32, band.freq, band.gain_db, band.q, threshold];
        parts.extend(
            FIELDS
                .iter()
                .zip(values)
                .map(|(field, value)| format!("{field}{i} {value:.3}")),
        );
    }
    parts.join(" ")
}

/// Name of the parameter at `index`.
pub fn name(index: usize) -> Option<String> {
    let field = FIELDS[index % FIELDS.len()];
    (index < COUNT).then(|| format!("{field}{}", index / FIELDS.len()))
}

/// Sets the parameter at `index`.
pub fn set(bands: &mut Vec<Band>, index: usize, value: f32) {
    let number = index / FIELDS.len();
    if number >= MAX_BANDS || !value.is_finite() {
        return;
    }
    if bands.len() <= number {
        let unused = Band::peak(1000.0, 0.0, 1.0).with_threshold(0.0);
        bands.resize(number + 1, unused);
    }
    let band = &mut bands[number];
    match FIELDS[index % FIELDS.len()] {
        'S' => band.kind = SHAPES.get(value as usize).copied().unwrap_or(band.kind),
        'F' => band.freq = value,
        'G' => band.gain_db = value,
        'Q' => band.q = value,
        _ => band.threshold_db = Some(value),
    }
    *band = band.sanitized();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_survive_the_way_to_the_plugin() {
        let bands = [
            Band::new(FilterKind::LowShelf, 110.0, -8.0, 0.71).with_threshold(-34.5),
            Band::peak(500.0, 3.0, 1.0),
            Band::new(FilterKind::HighShelf, 9000.0, 4.5, 0.71).with_threshold(-20.0),
        ];
        let text = parameters(&bands);
        let words: Vec<&str> = text.split(' ').collect();
        let mut received = Vec::new();
        for index in 0..COUNT {
            let name = name(index).unwrap();
            // The host has room for 8 bytes.
            assert!(name.len() < 8);
            if let Some(pair) = words.chunks(2).find(|pair| pair[0] == name) {
                set(&mut received, index, pair[1].parse().unwrap());
            }
        }
        assert_eq!(received, [bands[0], bands[2]]);
        assert_eq!(parameters(&bands[1..2]), "");
        assert_eq!(name(COUNT), None);
        set(&mut received, COUNT, 1.0);
        set(&mut received, 2, f32::NAN);
        assert_eq!(received, [bands[0], bands[2]]);
    }
}
