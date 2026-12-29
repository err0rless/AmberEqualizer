//! Equalizer APO / AutoEq "ParametricEQ.txt" text format.

use std::fmt::Write;

use crate::{Band, FilterKind, MAX_BANDS, Profile};

/// Result of [`parse`].
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub profile: Profile,
    /// Active lines that could not be represented.
    pub skipped: usize,
}

/// Renders a profile. Disabled bands are kept as `OFF` lines.
pub fn export(profile: &Profile) -> String {
    let mut out = format!("Preamp: {:.2} dB\n", profile.effective_preamp_db());
    for (i, band) in profile.bands.iter().enumerate() {
        let state = if band.enabled { "ON" } else { "OFF" };
        let kind = match band.kind {
            FilterKind::Peak => "PK",
            FilterKind::LowShelf => "LSC",
            FilterKind::HighShelf => "HSC",
            FilterKind::LowPass => "LPQ",
            FilterKind::HighPass => "HPQ",
            FilterKind::Notch => "NO",
        };
        let _ = write!(
            out,
            "Filter {}: {state} {kind} Fc {:.2} Hz",
            i + 1,
            band.freq
        );
        if band.kind.has_gain() {
            let _ = write!(out, " Gain {:.2} dB", band.gain_db);
        }
        let _ = writeln!(out, " Q {:.3}", band.q);
    }
    out
}

/// Reads a profile. Returns `None` when the text contains no usable filter.
pub fn parse(text: &str) -> Option<Import> {
    let text = &join_digits(text.trim_start_matches('\u{feff}'));
    let comma_decimals = uses_comma_decimals(text);
    let mut bands = Vec::new();
    let mut preamp = None;
    let mut skipped = 0;

    for line in text.lines().map(str::trim) {
        if let Some(value) = strip_prefix_ignore_case(line, "preamp:") {
            match value
                .split_whitespace()
                .next()
                .and_then(|v| number(v, comma_decimals))
            {
                Some(db) => preamp = Some(preamp.unwrap_or(0.0) + db),
                None => skipped += 1,
            }
        } else if let Some(body) = filter_body(line) {
            match parse_filter(body, comma_decimals) {
                Parsed::Band(band) if bands.len() < MAX_BANDS => bands.push(band),
                Parsed::Empty => {}
                _ => skipped += 1,
            }
        } else if ["graphiceq:", "include:", "convolution:", "channel:"]
            .iter()
            .any(|p| strip_prefix_ignore_case(line, p).is_some())
        {
            skipped += 1;
        }
    }
    if bands.is_empty() {
        return None;
    }
    Some(Import {
        profile: Profile {
            preamp_db: preamp.unwrap_or(0.0),
            auto_preamp: preamp.is_none(),
            leveling: 0.0,
            bands,
        }
        .sanitized(),
        skipped,
    })
}

enum Parsed {
    Band(Band),
    Empty,
    Unsupported,
}

fn strip_prefix_ignore_case<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let head = line.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &line[prefix.len()..])
}

/// The part after `Filter:` or `Filter 12:`.
fn filter_body(line: &str) -> Option<&str> {
    let rest = strip_prefix_ignore_case(line.trim(), "filter")?;
    let (index, body) = rest.split_once(':')?;
    index
        .trim()
        .chars()
        .all(|c| c.is_ascii_digit())
        .then_some(body)
}

/// Removes no-break spaces inside numbers, as in "1 000".
fn join_digits(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let inside = matches!(c, '\u{a0}' | '\u{202f}')
            && out.ends_with(|c: char| c.is_ascii_digit())
            && rest.peek().is_some_and(char::is_ascii_digit);
        if !inside {
            out.push(c);
        }
    }
    out
}

/// Room EQ Wizard writes "8.000,5" or "8,000.5", depending on the locale.
fn uses_comma_decimals(text: &str) -> bool {
    let numbers = || {
        text.lines()
            .filter_map(filter_body)
            .flat_map(str::split_whitespace)
            .filter(|t| t.contains(|c: char| c.is_ascii_digit()))
    };
    // The last separator of a number with both is the decimal one.
    if let Some(both) = numbers().find(|t| t.contains(',') && t.contains('.')) {
        return both.rfind(',') > both.rfind('.');
    }
    // "1,234" alone may be either, the other numbers decide.
    let thousands = |t: &str| t.split(',').skip(1).all(|group| group.len() == 3);
    let mut commas = numbers().filter(|t| t.contains(',')).peekable();
    commas.peek().is_some() && !(commas.all(thousands) && numbers().any(|t| t.contains('.')))
}

fn number(text: &str, comma_decimals: bool) -> Option<f32> {
    let value: f32 = if comma_decimals {
        text.replace('.', "").replace(',', ".").parse().ok()?
    } else {
        text.replace(',', "").parse().ok()?
    };
    value.is_finite().then_some(value)
}

fn parse_filter(body: &str, comma_decimals: bool) -> Parsed {
    let tokens: Vec<&str> = body.split_whitespace().collect();
    let [state, kind, rest @ ..] = tokens.as_slice() else {
        return Parsed::Empty;
    };
    if kind.eq_ignore_ascii_case("none") {
        return Parsed::Empty;
    }
    let value = |key: &str| {
        let at = rest.iter().position(|t| t.eq_ignore_ascii_case(key))?;
        number(rest.get(at + 1)?, comma_decimals)
    };
    let Some(mut freq) = value("Fc") else {
        return Parsed::Unsupported;
    };
    let gain = value("Gain").unwrap_or(0.0);
    let name = kind.to_ascii_uppercase();
    let (kind, default_q) = match name.as_str() {
        "PK" | "PEQ" | "MODAL" => (FilterKind::Peak, Band::DEFAULT_Q),
        "LSC" | "LS" => (FilterKind::LowShelf, Band::SHELF_Q),
        "HSC" | "HS" => (FilterKind::HighShelf, Band::SHELF_Q),
        "LP" | "LPQ" => (FilterKind::LowPass, Band::SHELF_Q),
        "HP" | "HPQ" => (FilterKind::HighPass, Band::SHELF_Q),
        "NO" => (FilterKind::Notch, 30.0),
        _ => return Parsed::Unsupported,
    };
    // "LS 6dB" and "LS 12dB" are fixed slope variants we cannot express exactly.
    if rest
        .first()
        .is_some_and(|t| t.to_ascii_lowercase().ends_with("db"))
    {
        return Parsed::Unsupported;
    }
    if matches!(name.as_str(), "LS" | "HS") {
        // These specify the corner instead of the centre, with slope 0.9.
        let shift = 10f32.powf(gain.abs() / 80.0 / 0.9);
        freq = if name == "LS" {
            freq * shift
        } else {
            freq / shift
        };
    }
    let mut band = Band::new(kind, freq, gain, value("Q").unwrap_or(default_q));
    band.enabled = state.eq_ignore_ascii_case("on");
    Parsed::Band(band)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_import_round_trip() {
        let mut profile = Profile {
            preamp_db: -5.5,
            auto_preamp: false,
            leveling: 0.0,
            bands: FilterKind::ALL
                .into_iter()
                .map(|k| {
                    let gain = if k.has_gain() { 3.25 } else { 0.0 };
                    Band::new(k, 1234.5, gain, 0.9)
                })
                .collect(),
        };
        profile.bands[2].enabled = false;
        let import = parse(&export(&profile)).unwrap();
        assert_eq!(import.skipped, 0);
        assert_eq!(import.profile, profile);
    }

    #[test]
    fn reads_autoeq_files() {
        let import = parse(
            "Preamp: -6.1 dB\r\n\
             Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.70\r\n\
             Filter 2: ON PK Fc 3512 Hz Gain -2.4 dB Q 3.10\r\n",
        )
        .unwrap();
        assert_eq!(import.profile.preamp_db, -6.1);
        assert!(!import.profile.auto_preamp);
        assert_eq!(
            import.profile.bands,
            [
                Band::new(FilterKind::LowShelf, 105.0, 5.5, 0.7),
                Band::peak(3512.0, -2.4, 3.1),
            ]
        );
    }

    #[test]
    fn reads_rew_files_with_comma_decimals() {
        let import = parse(
            "Filter  1: ON  PK       Fc    50,0 Hz  Gain -10,0 dB  Q  2,50\n\
             Filter  3: ON  LP       Fc   8.000 Hz\n\
             Filter  9: ON  LS 12dB  Fc   2.000 Hz  Gain  -5,0 dB\n\
             Filter 15: ON  None\n",
        )
        .unwrap();
        assert_eq!(import.profile.bands[0], Band::peak(50.0, -10.0, 2.5));
        assert_eq!(import.profile.bands[1].freq, 8000.0);
        assert_eq!(import.profile.bands.len(), 2);
        assert_eq!(import.skipped, 1);
        assert!(import.profile.auto_preamp);
    }

    #[test]
    fn rejects_unrelated_text() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("한글 텍스트\nPreamp: -3 dB"), None);
        assert_eq!(parse("GraphicEQ: 25 0; 40 0.6"), None);
    }

    #[test]
    fn separators_in_numbers_are_recognised() {
        let first = |text: &str| parse(text).unwrap().profile.bands[0];
        let expected = Band::peak(1234.5, -3.0, 2.0);
        for text in [
            "Filter 1: ON PK Fc 1,234.5 Hz Gain -3.0 dB Q 2.0",
            "Filter 1: ON PK Fc 1.234,5 Hz Gain -3,0 dB Q 2,0",
            "Filter 1: ON PK Fc 1\u{a0}234,5 Hz Gain -3,0 dB Q 2,0",
        ] {
            assert_eq!(first(text), expected, "{text}");
        }
        let text = "Filter 1: ON PK Fc 1,234 Hz Gain -3.0 dB Q 2.0";
        assert_eq!(first(text).freq, 1234.0);
        let text = "\u{feff}Preamp: -4 dB\nFilter 1: ON PK Fc 100 Hz Gain 4 dB Q 1";
        assert_eq!(parse(text).unwrap().profile.preamp_db, -4.0);
    }
}
