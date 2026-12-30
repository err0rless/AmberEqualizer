//! Corrections for headphone models, and how to find one of them.

use std::cmp::Reverse;
use std::sync::OnceLock;

use eq_core::{Band, FilterKind, MAX_CORRECTION, Profile, tr};
use serde::{Deserialize, Serialize};

/// Made by `scripts/headphones.py`, which describes the format.
const DATA: &[u8] = include_bytes!("../assets/headphones.bin");
/// Bytes of one filter.
const FILTER: usize = 6;

/// One of the models that there is a measurement of.
pub struct Model {
    pub name: &'static str,
    /// Who has measured it.
    pub source: &'static str,
    kind: u8,
    filters: &'static [u8],
    key: Key,
}

/// What is saved for an output. It has the values itself, so that it sounds the same
/// after an update with other data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub name: String,
    pub source: String,
    /// Otherwise it is only remembered.
    pub enabled: bool,
    bands: Vec<Band>,
}

impl Correction {
    pub fn bands(&self) -> &[Band] {
        if self.enabled { &self.bands } else { &[] }
    }

    /// Also if it is turned off.
    pub fn curve(&self) -> Profile {
        Profile {
            bands: self.bands.clone(),
            ..Profile::flat()
        }
    }

    /// The file may have been edited.
    pub fn sanitize(&mut self) {
        self.bands.truncate(MAX_CORRECTION);
        for band in &mut self.bands {
            *band = Band {
                threshold_db: None,
                ..band.sanitized_correction()
            };
        }
    }
}

impl Model {
    pub fn is(&self, correction: &Correction) -> bool {
        self.name == correction.name && self.source == correction.source
    }

    pub fn kind(&self) -> &'static str {
        match self.kind {
            0 => tr("헤드폰", "Over-ear"),
            1 => tr("인이어", "In-ear"),
            _ => tr("오픈형 이어폰", "Earbuds"),
        }
    }

    pub fn correction(&self) -> Correction {
        let filters = self.filters.chunks_exact(FILTER).enumerate();
        let bands = filters.map(|(i, bytes)| {
            let number = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
            let gain = number(2) as i16;
            Band {
                enabled: true,
                kind: match i {
                    0 => FilterKind::LowShelf,
                    1 => FilterKind::HighShelf,
                    _ => FilterKind::Peak,
                },
                freq: number(0) as f32,
                gain_db: gain as f32 / 10.0,
                q: number(4) as f32 / 100.0,
                threshold_db: None,
            }
        });
        Correction {
            name: self.name.into(),
            source: self.source.into(),
            enabled: true,
            bands: bands.collect(),
        }
    }
}

/// All models by name.
pub fn all() -> &'static [Model] {
    static MODELS: OnceLock<Vec<Model>> = OnceLock::new();
    MODELS.get_or_init(|| {
        let mut rest = DATA;
        let mut take = |count: usize| {
            let (part, after) = rest.split_at(count);
            rest = after;
            part
        };
        let text = |part: &'static [u8]| str::from_utf8(part).expect("the data is valid");
        let count = take(1)[0];
        let sources: Vec<&str> = (0..count)
            .map(|_| {
                let length = take(1)[0] as usize;
                text(take(length))
            })
            .collect();
        let count = take(2);
        let count = u16::from_le_bytes([count[0], count[1]]);
        (0..count)
            .map(|_| {
                let head = take(3);
                let name = text(take(head[2] as usize));
                Model {
                    name,
                    source: sources[head[0] as usize],
                    kind: head[1],
                    filters: take(FILTER * MAX_CORRECTION),
                    key: Key::new(name),
                }
            })
            .collect()
    })
}

pub fn find(name: &str) -> Option<&'static Model> {
    all().iter().find(|model| model.name == name)
}

/// A name without everything that people write in different ways.
#[derive(Default)]
struct Key {
    text: String,
    /// Where words start, and the end.
    words: Vec<usize>,
}

impl Key {
    fn new(name: &str) -> Self {
        let mut this = Self::default();
        let mut in_word = false;
        for c in name.chars().flat_map(char::to_lowercase) {
            let c = match c {
                'à'..='å' => 'a',
                'è'..='ë' => 'e',
                'ì'..='ï' => 'i',
                'ò'..='ö' | 'ø' => 'o',
                'ù'..='ü' => 'u',
                c => c,
            };
            let is_part = c.is_alphanumeric();
            if (is_part && !in_word) || c == '+' {
                this.words.push(this.text.len());
            }
            in_word = is_part;
            if is_part {
                this.text.push(c);
            } else if c == '+' {
                this.text += "plus";
            }
        }
        this.words.push(this.text.len());
        this
    }

    fn parts(&self) -> impl Iterator<Item = &str> {
        self.words.windows(2).map(|w| &self.text[w[0]..w[1]])
    }

    fn is_edge(&self, at: usize) -> bool {
        self.words.binary_search(&at).is_ok()
    }

    /// How badly a part of a query fits, or none if it is not there.
    fn distance(&self, part: &str) -> Option<u32> {
        let places = self.text.match_indices(part);
        let distances =
            places.map(
                |(at, _)| match (self.is_edge(at), self.is_edge(at + part.len())) {
                    (true, true) => 0,
                    (true, false) => 1,
                    (false, _) => 3,
                },
            );
        distances.min()
    }
}

/// Korean names of brands and series, for which all names are in English.
const KOREAN: [(&str, &str); 77] = [
    ("갤럭시", "galaxy"),
    ("구글", "google"),
    ("그라도", "grado"),
    ("낫싱", "nothing"),
    ("노블", "noble"),
    ("누라", "nura"),
    ("데논", "denon"),
    ("두누", "dunu"),
    ("라이브", "live"),
    ("레드미", "redmi"),
    ("레이저", "razer"),
    ("로지텍", "logitech"),
    ("마샬", "marshall"),
    ("맥스", "max"),
    ("메제", "meze"),
    ("모멘텀", "momentum"),
    ("문드롭", "moondrop"),
    ("미니", "mini"),
    ("버즈", "buds"),
    ("베이어다이나믹", "beyerdynamic"),
    ("보스", "bose"),
    ("블레싱", "blessing"),
    ("비츠", "beats"),
    ("뱅앤올룹슨", "bangolufsen"),
    ("사운드코어", "soundcore"),
    ("삼성", "samsung"),
    ("샤오미", "xiaomi"),
    ("소니", "sony"),
    ("소울", "soul"),
    ("솔로", "solo"),
    ("수월우", "moondrop"),
    ("슈어", "shure"),
    ("스컬캔디", "skullcandy"),
    ("스튜디오", "studio"),
    ("스틸시리즈", "steelseries"),
    ("심갓", "simgot"),
    ("아스트로", "astro"),
    ("아이바소", "ibasso"),
    ("애플", "apple"),
    ("앤커", "anker"),
    ("야마하", "yamaha"),
    ("에어팟", "airpods"),
    ("에이케이지", "akg"),
    ("에티모틱", "etymotic"),
    ("엘지", "lg"),
    ("오디오테크니카", "audiotechnica"),
    ("오디지", "audeze"),
    ("오픈런", "openrun"),
    ("울트라", "ultra"),
    ("웨스톤", "westone"),
    ("이어팟", "earpods"),
    ("자브라", "jabra"),
    ("젠하이저", "sennheiser"),
    ("제이비엘", "jbl"),
    ("커세어", "corsair"),
    ("케이젯", "kz"),
    ("크리에이티브", "creative"),
    ("클립쉬", "klipsch"),
    ("키위이어스", "kiwiears"),
    ("탕주", "tangzu"),
    ("톤프리", "tonefree"),
    ("트루디어", "truthear"),
    ("티알엔", "trn"),
    ("파워비츠", "powerbeats"),
    ("파이널", "final"),
    ("파이오니아", "pioneer"),
    ("포칼", "focal"),
    ("프로", "pro"),
    ("플러스", "plus"),
    ("피오", "fiio"),
    ("픽셀", "pixel"),
    ("핏", "fit"),
    ("필립스", "philips"),
    ("하이파이맨", "hifiman"),
    ("하이퍼엑스", "hyperx"),
    ("화웨이", "huawei"),
    ("큐씨와이", "qcy"),
];

fn is_korean(c: char) -> bool {
    matches!(c, '가'..='힣' | 'ㄱ'..='ㆎ')
}

/// Whether someone who types this may be about to type `name`.
fn starts(name: &str, typed: &str) -> bool {
    /// Syllables with the same start follow each other, first the one without a last
    /// consonant.
    const LAST: u32 = 28;
    let index = |c: char| (c as u32).wrapping_sub('가' as u32);
    // The last consonant of a syllable may still be on its way.
    let is_open = |c: char| ('가'..='힣').contains(&c) && index(c).is_multiple_of(LAST);
    let fits = |typed: char, c: char| {
        c == typed || is_open(typed) && index(c) / LAST == index(typed) / LAST
    };
    // One on its own belongs to the next syllable.
    let typed = typed.trim_end_matches(|c| matches!(c, 'ㄱ'..='ㆎ'));
    let Some(last) = typed.chars().next_back() else {
        return false;
    };
    let before = &typed[..typed.len() - last.len_utf8()];
    let rest = name.strip_prefix(before);
    rest.and_then(|rest| rest.chars().next())
        .is_some_and(|c| fits(last, c))
}

/// Splits a part of a query into what can be looked for in the names.
fn translate(part: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = part;
    while let Some(first) = rest.chars().next() {
        if !is_korean(first) {
            let end = rest.find(is_korean).unwrap_or(rest.len());
            found.push(rest[..end].into());
            rest = &rest[end..];
            continue;
        }
        let whole = KOREAN.iter().filter(|(name, _)| rest.starts_with(name));
        if let Some((name, english)) = whole.max_by_key(|(name, _)| name.len()) {
            found.push((*english).into());
            rest = &rest[name.len()..];
            continue;
        }
        let end = rest.find(|c| !is_korean(c)).unwrap_or(rest.len());
        let begun = KOREAN.iter().find(|(name, _)| starts(name, &rest[..end]));
        found.push(begun.map_or(&rest[..end], |(_, english)| english).into());
        rest = &rest[end..];
    }
    found
}

/// The models that fit to what was typed, the best ones first.
pub fn search(query: &str) -> Vec<&'static Model> {
    let key = Key::new(query);
    let parts: Vec<String> = key.parts().flat_map(translate).collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let whole = parts.concat();
    let mut found: Vec<(u32, usize, &Model)> = all()
        .iter()
        .filter_map(|model| {
            let key = &model.key;
            // People write "hd600" and "hd 600", so it only has to be one word for one
            // of them.
            let together = key.distance(&whole);
            let apart = || -> Option<u32> {
                let distances = parts.iter().map(|part| key.distance(part));
                let sum: u32 = distances.sum::<Option<u32>>()?;
                Some(sum + 1)
            };
            let distance = together.into_iter().chain(apart()).min()?;
            Some((distance, key.text.len(), model))
        })
        .collect();
    // The sort is stable, so the rest stays in the order of the alphabet.
    found.sort_by_key(|(distance, length, _)| (*distance, *length));
    found.into_iter().map(|(.., model)| model).collect()
}

/// Models that the name of a device in Windows may stand for. Wireless ones have it
/// from the manufacturer, for the others it only tells about the sound card.
pub fn suggest(device: &str) -> Vec<&'static Model> {
    const SHORTEST: usize = 5;
    const MOST: usize = 4;
    let device = Key::new(device);
    /// The name without the brand, and without what is in brackets at the end.
    fn series(model: &Model) -> &str {
        let key = &model.key;
        let base = model.name.split(" (").next().unwrap_or_default();
        let words = Key::new(base).words.len() - 1;
        if words < 2 {
            return "";
        }
        &key.text[key.words[1]..key.words[words]]
    }
    let is_there = |series: &str| {
        let has_number = series.chars().any(|c| c.is_ascii_digit());
        let is_special = has_number || series.starts_with("airpods");
        series.len() >= SHORTEST && is_special && matches!(device.distance(series), Some(0))
    };
    let fitting = all().iter().map(series).filter(|s| is_there(s));
    let Some(best) = fitting.max_by_key(|s| s.len()) else {
        return Vec::new();
    };
    let mut found: Vec<&Model> = all()
        .iter()
        .filter(|model| series(model).starts_with(best))
        .collect();
    found.sort_by_key(|model| (Reverse(series(model) == best), model.key.text.len()));
    found.truncate(MOST);
    found
}

/// Whether nothing was found because of a Korean name that is not known here.
pub fn has_unknown_korean(query: &str) -> bool {
    let key = Key::new(query);
    let mut parts = key.parts().flat_map(translate);
    parts.any(|part| part.contains(is_korean))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(query: &str) -> &'static str {
        search(query).first().map_or("", |model| model.name)
    }

    #[test]
    fn the_data_is_complete() {
        assert_eq!(all().len(), 6032);
        for model in all() {
            let mut correction = model.correction();
            assert_eq!(correction.bands().len(), MAX_CORRECTION);
            let before = correction.clone();
            correction.sanitize();
            assert_eq!(correction, before, "{}", model.name);
        }
        let model = find("Sennheiser HD 600").unwrap();
        let correction = model.correction();
        assert_eq!((model.source, model.kind), ("oratory1990", 0));
        let shelf = correction.bands()[0];
        assert_eq!((shelf.freq, shelf.gain_db, shelf.q), (105.0, 6.5, 0.7));
        // AutoEq has rounded its own up.
        let preamp = correction.curve().effective_preamp_db();
        assert!((preamp + 6.3).abs() < 0.15, "{preamp}");
    }

    #[test]
    fn models_are_found_however_they_are_written() {
        for query in [
            "HD 600",
            "hd600",
            "sennheiser hd600",
            "hd-600",
            "젠하이저 HD600",
        ] {
            assert_eq!(first(query), "Sennheiser HD 600", "{query}");
        }
        assert_eq!(first("wh1000xm5"), first("소니 WH-1000XM5"));
        assert!(first("wh1000xm5").starts_with("Sony WH-1000XM5"));
        assert_eq!(first("갤럭시버즈+"), "Samsung Galaxy Buds Plus");
        assert_eq!(first("studio buds plus"), "Beats Studio Buds +");
        assert!(first("에어팟 프로").starts_with("Apple AirPods Pro"));
        assert!(first("rode nth").starts_with("RØDE NTH-100"));
        assert!(search("   ").is_empty() && search("asdfqwer").is_empty());
    }

    #[test]
    fn korean_names_are_found_while_they_are_typed() {
        for typed in [
            "젠",
            "젠하",
            "젠하이ㅈ",
            "젠하이저",
            "에어파",
            "에어팟",
            "에어ㅍ",
        ] {
            assert!(!search(typed).is_empty(), "{typed}");
        }
        assert!(search("에어컨").is_empty());
        assert!(has_unknown_korean("에어컨") && !has_unknown_korean("소니 xyz"));
        for (korean, english) in KOREAN {
            assert!(!search(english).is_empty(), "{korean}: {english}");
        }
    }

    #[test]
    fn the_name_of_a_device_can_tell_the_model() {
        let names = |device: &str| -> Vec<&str> {
            suggest(device).iter().map(|model| model.name).collect()
        };
        assert!(names("헤드폰(WH-1000XM5)")[0].starts_with("Sony WH-1000XM5"));
        assert!(names("Headphones (Galaxy Buds2 Pro)")[0].contains("Galaxy Buds2 Pro"));
        assert!(names("헤드폰(KYH의 AirPods Pro)")[0].starts_with("Apple AirPods Pro"));
        for device in [
            "스피커(FiiO K11)",
            "스피커(Realtek(R) Audio)",
            "헤드폰(High Definition Audio Device)",
            "헤드셋 이어폰(2- USB Audio Device)",
            "LG ULTRAGEAR(NVIDIA High Definition Audio)",
            "CABLE Input(VB-Audio Virtual Cable)",
        ] {
            assert_eq!(names(device), [""; 0], "{device}");
        }
    }
}
