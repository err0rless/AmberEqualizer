//! Equalizer APO / AutoEq "ParametricEQ.txt" text format.

use std::fmt::Write;

use crate::{Band, FilterKind, MAX_BANDS, Profile};

/// Result of [`parse`].
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub profile: Profile,
    /// Active lines that could not be represented.
    pub skipped: usize,
    /// Bands with values beyond our range, which are cut off there, and the preamp
    /// if that is one.
    pub limited: usize,
}

/// Commands that change the sound in a way that a profile cannot.
const UNSUPPORTED: [&str; 13] = [
    "graphiceq:",
    "include:",
    "convolution:",
    "channel:",
    "copy:",
    "delay:",
    "vstplugin:",
    "loudnesscorrection:",
    "stage:",
    "eval:",
    "if:",
    "elseif:",
    "else:",
];
/// Follows the gain that results from it, which other programs use.
const AUTO_PREAMP: &str = "# Preamp: auto";
/// Starts a comment with what the format has no command for.
const LEVELING: &str = "# Leveling:";
/// Belongs to the filter in the line above.
const THRESHOLD: &str = "# Threshold:";

/// Renders a profile. Disabled bands are kept as `OFF` lines.
pub fn export(profile: &Profile) -> String {
    let mut out = format!("Preamp: {:.2} dB\n", profile.effective_preamp_db());
    if profile.auto_preamp {
        let _ = writeln!(out, "{AUTO_PREAMP}");
    }
    if profile.leveling > 0.0 {
        let _ = writeln!(out, "{LEVELING} {:.0} %", profile.leveling * 100.0);
    }
    for (i, band) in profile.bands.iter().enumerate() {
        out += &filter_line(i + 1, band);
        if let Some(threshold) = band.threshold_db {
            let _ = writeln!(out, "{THRESHOLD} {threshold:.1} dB");
        }
    }
    out
}

/// The line for one band, with the line break.
pub fn filter_line(number: usize, band: &Band) -> String {
    let state = if band.enabled { "ON" } else { "OFF" };
    let kind = match band.kind {
        FilterKind::Peak => "PK",
        FilterKind::LowShelf => "LSC",
        FilterKind::HighShelf => "HSC",
        FilterKind::LowPass => "LPQ",
        FilterKind::HighPass => "HPQ",
        FilterKind::Notch => "NO",
    };
    let mut out = format!("Filter {number}: {state} {kind} Fc {:.2} Hz", band.freq);
    if band.kind.has_gain() {
        let _ = write!(out, " Gain {:.2} dB", band.gain_db);
    }
    let _ = writeln!(out, " Q {:.3}", band.q);
    out
}

/// Reads a profile. Returns `None` when the text contains no usable filter.
pub fn parse(text: &str) -> Option<Import> {
    let text = &join_digits(text.trim_start_matches('\u{feff}'));
    let comma_decimals = uses_comma_decimals(text);
    let mut bands = Vec::new();
    let mut preamp = None;
    let mut auto_preamp = false;
    let mut leveling = 0.0;
    let (mut skipped, mut limited) = (0, 0);
    let mut after_band = false;

    for line in text.lines().map(str::trim) {
        if let Some(value) = strip_prefix_ignore_case(line, THRESHOLD) {
            let threshold = value.split_whitespace().next();
            if let Some(band) = bands.last_mut().filter(|_| after_band) {
                let band: &mut Band = band;
                band.threshold_db = threshold.and_then(|v| number(v, false));
            }
            after_band = false;
            continue;
        }
        after_band = false;
        if let Some(value) = strip_prefix_ignore_case(line, "preamp:") {
            match value
                .split_whitespace()
                .next()
                .map(without_unit)
                // Never large enough for thousands.
                .and_then(|v| number(v, v.contains(',')))
            {
                Some(db) => preamp = Some(preamp.unwrap_or(0.0) + db),
                None => skipped += 1,
            }
        } else if line.eq_ignore_ascii_case(AUTO_PREAMP) {
            auto_preamp = true;
        } else if let Some(body) = filter_body(line) {
            match parse_filter(body, comma_decimals) {
                Parsed::Band(band, is_limited) if bands.len() < MAX_BANDS => {
                    limited += is_limited as usize;
                    bands.push(band);
                    after_band = true;
                }
                Parsed::Empty => {}
                _ => skipped += 1,
            }
        } else if let Some(value) = strip_prefix_ignore_case(line, LEVELING) {
            let percent = value.split_whitespace().next();
            leveling = percent.and_then(|v| number(v, false)).unwrap_or(0.0) / 100.0;
        } else if is_unsupported(line) {
            skipped += 1;
        }
    }
    if bands.is_empty() {
        return None;
    }
    let preamp = preamp.filter(|_| !auto_preamp);
    let profile = Profile {
        preamp_db: preamp.unwrap_or(0.0),
        auto_preamp: preamp.is_none(),
        leveling,
        bands,
    }
    .sanitized();
    limited += preamp.is_some_and(|db| db != profile.preamp_db) as usize;
    Some(Import {
        profile,
        skipped,
        limited,
    })
}

enum Parsed {
    /// With whether values had to be changed to fit.
    Band(Band, bool),
    Empty,
    Unsupported,
}

fn strip_prefix_ignore_case<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let head = line.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &line[prefix.len()..])
}

fn is_unsupported(line: &str) -> bool {
    // Filters for all devices are what a profile is.
    let device = strip_prefix_ignore_case(line, "device:");
    device.is_some_and(|name| !name.trim().eq_ignore_ascii_case("all"))
        || UNSUPPORTED
            .iter()
            .any(|p| strip_prefix_ignore_case(line, p).is_some())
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

/// The number in "100Hz" or "-3dB".
fn without_unit(text: &str) -> &str {
    let split = text.len().checked_sub(2);
    match split.and_then(|at| text.split_at_checked(at)) {
        Some((number, unit)) if ["Hz", "dB"].iter().any(|u| unit.eq_ignore_ascii_case(u)) => number,
        _ => text,
    }
}

/// Room EQ Wizard writes "8.000,5" or "8,000.5", depending on the locale.
fn uses_comma_decimals(text: &str) -> bool {
    let numbers = || {
        text.lines()
            .filter_map(filter_body)
            .flat_map(str::split_whitespace)
            .map(without_unit)
            .filter(|t| t.contains(|c: char| c.is_ascii_digit()))
    };
    // The last separator of a number with both is the decimal one.
    if let Some(both) = numbers().find(|t| t.contains(',') && t.contains('.')) {
        return both.rfind(',') > both.rfind('.');
    }
    // "1,234" alone may be either, the other numbers decide.
    let thousands = |t: &str| {
        let mut groups = t.trim_start_matches(['+', '-']).split(',');
        let first = groups.next().unwrap_or_default();
        (1..=3).contains(&first.len()) && first != "0" && groups.all(|group| group.len() == 3)
    };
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
    let after = |key: &str| {
        let at = rest.iter().position(|t| t.eq_ignore_ascii_case(key))?;
        rest.get(at + 1)
    };
    let value = |key: &str| number(without_unit(after(key)?), comma_decimals);
    // Equalizer APO only knows Hz.
    if rest.iter().any(|t| t.eq_ignore_ascii_case("kHz")) {
        return Parsed::Unsupported;
    }
    let Some(mut freq) = value("Fc") else {
        return Parsed::Unsupported;
    };
    let gain = match (after("Gain"), value("Gain")) {
        (Some(_), None) => return Parsed::Unsupported,
        (_, gain) => gain.unwrap_or(0.0),
    };
    // "BW Oct 0.5"
    let bandwidth = rest
        .windows(3)
        .find(|t| t[0].eq_ignore_ascii_case("BW") && t[1].eq_ignore_ascii_case("Oct"))
        .and_then(|t| number(t[2], comma_decimals));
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
    let mut q = value("Q");
    if let (Some(octaves), false) = (bandwidth, kind.is_shelf()) {
        q = Some(0.5 / (std::f32::consts::LN_2 / 2.0 * octaves).sinh());
    }
    if kind.is_shelf() {
        let (centre, shelf_q) = shelf(&name, freq, gain, q, slope(rest, comma_decimals));
        (freq, q) = (centre, Some(shelf_q));
    }
    let q = q.unwrap_or(default_q);
    if !(q.is_finite() && q > 0.0 && freq.is_finite()) {
        return Parsed::Unsupported;
    }
    let mut band = Band::new(kind, freq, gain, q);
    band.enabled = state.eq_ignore_ascii_case("on");
    let is_limited = (kind.has_gain() && band.gain_db != gain) || band.q != q || band.freq != freq;
    Parsed::Band(band, is_limited)
}

/// Centre and Q of a shelf. The file gives the Q, a slope in dB per octave or neither.
fn shelf(name: &str, freq: f32, gain: f32, q: Option<f32>, slope: Option<f32>) -> (f32, f32) {
    let a = 10f32.powf(gain / 40.0);
    let spread = a + 1.0 / a;
    let is_given = slope.is_some() || q.is_some();
    let q = match (slope, q) {
        (None, Some(q)) => q,
        _ => {
            // Compared to the steepest slope without a bump. Without any information
            // Equalizer APO takes nine tenths.
            let slope = slope.map_or(0.9, |db| db / 12.0);
            (spread * (1.0 / slope - 1.0) + 2.0).sqrt().recip()
        }
    };
    // With these names a file specifies the corner instead of the centre.
    let flatness = (1.0 / (q * q) - 2.0) / spread + 1.0;
    let shift = 10f32.powf(gain.abs() / 80.0 * flatness);
    match name {
        "LS" if is_given => (freq * shift, q),
        "HS" if is_given => (freq / shift, q),
        _ => (freq, q),
    }
}

/// The slope in dB per octave that may follow the filter type: "6dB" or "6 dB".
fn slope(tokens: &[&str], comma_decimals: bool) -> Option<f32> {
    let unit = |t: &str| t.eq_ignore_ascii_case("db");
    let first = tokens.first()?;
    let digits = match tokens.get(1) {
        Some(second) if unit(second) => first,
        _ => first
            .split_at_checked(first.len().checked_sub(2)?)
            .and_then(|(digits, rest)| unit(rest).then_some(digits))?,
    };
    number(digits, comma_decimals)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

    use super::*;

    #[test]
    fn export_import_round_trip() {
        let mut profile = Profile {
            preamp_db: -5.5,
            auto_preamp: false,
            leveling: 0.35,
            bands: FilterKind::ALL
                .into_iter()
                .map(|k| {
                    let gain = if k.has_gain() { 3.25 } else { 0.0 };
                    Band::new(k, 1234.5, gain, 0.9)
                })
                .collect(),
        };
        profile.bands[2].enabled = false;
        profile.bands[1].threshold_db = Some(-27.5);
        let import = parse(&export(&profile)).unwrap();
        assert_eq!(import.skipped, 0);
        assert_eq!(import.profile, profile);
    }

    #[test]
    fn the_automatic_preamp_stays_automatic() {
        let profile = Profile {
            bands: vec![Band::peak(100.0, 12.0, 1.0), Band::peak(110.0, 15.0, 1.0)],
            ..Profile::flat()
        };
        assert!(profile.auto_preamp);
        let text = export(&profile);
        assert!(text.starts_with("Preamp: -2"), "{text}");
        let import = parse(&text).unwrap();
        assert_eq!((import.skipped, import.limited), (0, 0));
        assert_eq!(import.profile, profile);
    }

    #[test]
    fn tells_about_values_beyond_the_range() {
        let import = parse(
            "Filter 1: ON PK Fc 100 Hz Gain -19 dB Q 1\nFilter 2: ON PK Fc 200 Hz Gain 9 dB Q 1",
        )
        .unwrap();
        assert_eq!(import.limited, 1);
        assert_eq!(import.profile.bands[0].gain_db, -15.0);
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
        assert_eq!(import.profile.bands.len(), 3);
        assert_eq!(import.skipped, 0);
        assert!(import.profile.auto_preamp);
    }

    /// The expected values follow from the source code of Equalizer APO.
    #[test]
    fn bandwidths_and_slopes_become_the_same_filter() {
        let first = |filter: &str| {
            let import = parse(&format!("Filter 1: ON {filter}")).unwrap();
            assert_eq!(import.skipped, 0, "{filter}");
            import.profile.bands[0]
        };
        for (filter, freq, q) in [
            ("PK Fc 1000 Hz Gain -9 dB BW Oct 0.167", 1000.0, 8.634),
            ("PK Fc 1000 Hz Gain -9 dB BW Oct 1", 1000.0, SQRT_2),
            ("LSC 12 dB Fc 100 Hz Gain 5 dB", 100.0, FRAC_1_SQRT_2),
            ("LSC 6 dB Fc 100 Hz Gain 0 dB", 100.0, 0.5),
            ("LSC 6dB Fc 100 Hz Gain 0 dB", 100.0, 0.5),
            // The corner is where half of the gain is left.
            ("LS 12dB Fc 100 Hz Gain 8 dB", 125.89, FRAC_1_SQRT_2),
            ("HS 12dB Fc 1000 Hz Gain -8 dB", 794.33, FRAC_1_SQRT_2),
            ("LS Fc 100 Hz Gain 8 dB Q 0.7071", 125.89, FRAC_1_SQRT_2),
            // Without a slope the frequency is the centre.
            ("LS Fc 100 Hz Gain 0 dB", 100.0, 0.6708),
        ] {
            let band = first(filter);
            assert!((band.freq / freq - 1.0).abs() < 1e-3, "{filter}: {band:?}");
            assert!((band.q / q - 1.0).abs() < 1e-3, "{filter}: {band:?}");
        }
    }

    #[test]
    fn the_preamp_has_its_own_decimal_separator() {
        let text = "Preamp: -6,1 dB\nFilter 1: ON PK Fc 100 Hz Gain 6 dB Q 1";
        assert_eq!(parse(text).unwrap().profile.preamp_db, -6.1);
    }

    #[test]
    fn the_unit_of_the_preamp_may_follow_without_a_space() {
        let text = "Preamp: -6.1dB\nFilter: ON PK Fc 100 Hz Gain 6 dB Q 1";
        let import = parse(text).unwrap();
        assert_eq!((import.profile.preamp_db, import.skipped), (-6.1, 0));
        assert!(!import.profile.auto_preamp);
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
        // No thousands start with a zero.
        let text = "Filter 1: ON LSC Fc 1.000 Hz Gain -3 dB Q 0,707";
        assert_eq!((first(text).freq, first(text).q), (1000.0, 0.707));
        let text = "\u{feff}Preamp: -4 dB\nFilter 1: ON PK Fc 100 Hz Gain 4 dB Q 1";
        assert_eq!(parse(text).unwrap().profile.preamp_db, -4.0);
    }

    #[test]
    fn units_may_follow_without_a_space() {
        let import = parse(
            "Filter 1: ON PK Fc 1,000Hz Gain -5.5dB Q 2\nFilter 2: ON PK Fc 90Hz Gain x dB Q 1\n",
        )
        .unwrap();
        assert_eq!(import.profile.bands, [Band::peak(1000.0, -5.5, 2.0)]);
        assert_eq!((import.skipped, import.limited), (1, 0));
    }

    #[test]
    fn other_units_are_not_taken_for_hertz() {
        let import = parse(
            "Filter: ON PK Fc 1kHz Gain 3 dB Q 1\nFilter: ON PK Fc 1 kHz Gain 3 dB Q 1\n\
             Filter: ON PK Fc 1.5k Gain 3 dB Q 1\nFilter: ON PK Fc 90HZ Gain 3 dB Q 1\n",
        )
        .unwrap();
        assert_eq!(import.profile.bands, [Band::peak(90.0, 3.0, 1.0)]);
        assert_eq!((import.skipped, import.limited), (3, 0));
    }

    #[test]
    fn everything_that_is_cut_off_or_left_out_is_counted() {
        let import = parse(
            "Preamp: -40 dB\nCopy: L=R\nDelay: 5 ms\nFilter: ON PK Fc 100 Hz Gain 3 dB Q 20\n\
             Filter: ON NO Fc 50 Hz\nFilter: ON PK Fc 100 Hz Gain 3 dB Q 2\n",
        )
        .unwrap();
        assert_eq!((import.skipped, import.limited), (2, 3));
    }

    #[test]
    fn commands_that_a_profile_cannot_follow_are_counted() {
        let skipped = |line: &str| {
            let text = format!("{line}\nFilter: ON PK Fc 100 Hz Gain 3 dB Q 1");
            parse(&text).unwrap().skipped
        };
        for line in [
            "LoudnessCorrection: State 1 ReferenceLevel 75",
            "Device: Speakers",
            "If: outputChannelCount == 2",
            "ElseIf: 1",
            "Else:",
            "Eval: a = 1",
            "Stage: pre-mix",
        ] {
            assert_eq!(skipped(line), 1, "{line}");
        }
        for line in ["Device: all", "# Device: Speakers", "EndIf:", "Notes"] {
            assert_eq!(skipped(line), 0, "{line}");
        }
    }
}
