//! The presets that come with the app.

use super::{Category, Preset};
use crate::{Band, FilterKind, Profile, tr};

/// Built-in presets. Their ids are stable because the app stores them.
///
/// None of the values are our own: see `docs/features/equalizer.md` for the sources.
pub(super) fn factory_presets() -> Vec<Preset> {
    use FilterKind::{HighPass, HighShelf, LowShelf, Peak};

    let preset = |id: &str, name: &str, category, description: &str, bands| Preset {
        id: format!("factory.{id}"),
        name: name.into(),
        category,
        description: description.into(),
        profile: Profile {
            preamp_db: 0.0,
            auto_preamp: true,
            leveling: 0.0,
            bands,
        },
    };
    let bands = |list: &[(FilterKind, f32, f32, f32)]| -> Vec<Band> {
        let band = |&(kind, freq, gain, q)| Band::new(kind, freq, gain, q);
        list.iter().map(band).collect()
    };
    // Winamp gives points of a curve at 60 Hz to 16 kHz, not filters. These follow the
    // curve within about 1 dB, only the highest treble of Dance and Party is off by 2 dB.
    let winamp = |[low, a, b, c, d, e, f, high]: [f32; 8]| {
        bands(&[
            (LowShelf, 100.0, low, 0.71),
            (Peak, 170.0, a, 1.0),
            (Peak, 310.0, b, 1.2),
            (Peak, 600.0, c, 1.2),
            (Peak, 1000.0, d, 1.2),
            (Peak, 3000.0, e, 0.8),
            (Peak, 6000.0, f, 1.0),
            (HighShelf, 9000.0, high, 0.71),
        ])
    };
    // The curves of Fone FPS at ten frequencies, an octave apart.
    let fone = |[low, a, b, c, d, e, f, g, h, high]: [f32; 10]| {
        bands(&[
            (LowShelf, 45.0, low, 0.71),
            (Peak, 62.0, a, 1.0),
            (Peak, 125.0, b, 1.0),
            (Peak, 250.0, c, 1.0),
            (Peak, 500.0, d, 1.0),
            (Peak, 1000.0, e, 1.0),
            (Peak, 2000.0, f, 1.0),
            (Peak, 4000.0, g, 1.0),
            (Peak, 8000.0, h, 1.0),
            (HighShelf, 12_000.0, high, 0.71),
        ])
    };
    let game = Category::Game;
    let music = Category::Music;

    vec![
        preset(
            "fps",
            tr("발소리 강조", "Footsteps"),
            game,
            tr(
                "저음을 줄이고 발소리와 재장전 소리를 올립니다 · Fone FPS",
                "Less bass, clearer footsteps and reloads · Fone FPS",
            ),
            fone([-4.5, -2.5, -2.0, -0.5, 0.0, 0.0, 2.5, 4.5, 2.0, 0.0]),
        ),
        preset(
            "competitive",
            tr("경쟁전", "Competitive"),
            game,
            tr(
                "발소리를 올리되 오래 들어도 덜 피곤합니다 · Fone FPS",
                "Clear footsteps, easier on the ears · Fone FPS",
            ),
            fone([-3.0, -1.5, -0.5, 0.0, 0.0, 0.5, 2.0, 3.0, 1.0, 1.0]),
        ),
        preset(
            "battle_royale",
            tr("배틀로얄", "Battle royale"),
            game,
            tr(
                "폭발음과 총소리를 줄이고 발소리를 올립니다 · Sound Deck",
                "Softer blasts and gunshots, clearer footsteps · Sound Deck",
            ),
            bands(&[
                (HighPass, 35.0, 0.0, 0.71),
                (LowShelf, 110.0, -5.0, 0.7),
                (Peak, 320.0, 3.0, 1.2),
                (Peak, 1800.0, 2.0, 1.0),
                (Peak, 3400.0, 4.0, 1.1),
                (Peak, 6500.0, -2.0, 1.6),
                (HighShelf, 10_000.0, 2.0, 0.7),
            ]),
        ),
        preset(
            "explosions",
            tr("폭발음 줄이기", "Softer explosions"),
            game,
            tr(
                "폭발과 총소리의 저음을 크게 줄입니다 · Fone FPS",
                "Cuts the low end of blasts and gunshots · Fone FPS",
            ),
            fone([-8.5, -4.5, -2.5, 0.0, 0.0, 0.0, 0.5, 1.5, 0.5, 0.0]),
        ),
        preset(
            "voice_chat",
            tr("음성 채팅", "Voice chat"),
            game,
            tr(
                "저음을 줄여 팀원의 목소리를 또렷하게 합니다 · Fone FPS",
                "Less bass, clearer teammates · Fone FPS",
            ),
            fone([-4.0, -2.0, -0.5, 0.0, 0.5, 2.0, 2.0, 0.5, 0.0, -1.0]),
        ),
        preset(
            "flat",
            tr("원래 소리", "Original"),
            music,
            tr(
                "보정하지 않은 원래 소리입니다",
                "The sound as it is, unchanged",
            ),
            Profile::flat().bands,
        ),
        preset(
            "perfect",
            tr("퍼펙트 EQ", "Perfect EQ"),
            music,
            tr(
                "저음과 고음을 고르게 올립니다 · Ziyad Nazem",
                "Lifts bass and treble evenly · Ziyad Nazem",
            ),
            bands(&[
                (Peak, 32.0, 4.0, 1.5),
                (Peak, 64.0, 2.0, 1.5),
                (Peak, 125.0, 1.0, 1.5),
                (Peak, 250.0, 0.0, 1.5),
                (Peak, 500.0, -1.0, 1.5),
                (Peak, 1000.0, -2.0, 1.5),
                (Peak, 2000.0, 0.0, 1.5),
                (Peak, 4000.0, 2.0, 1.5),
                (Peak, 8000.0, 3.0, 1.5),
                (Peak, 16_000.0, 3.0, 1.5),
            ]),
        ),
        preset(
            "bass",
            tr("베이스 부스트", "Bass boost"),
            music,
            tr(
                "저음을 크게, 고음을 조금 올립니다 · Ziyad Nazem의 Boosted",
                "A lot more bass, some more treble · Boosted by Ziyad Nazem",
            ),
            bands(&[
                (Peak, 32.0, 5.0, 1.5),
                (Peak, 64.0, 5.0, 1.5),
                (Peak, 125.0, 0.0, 1.5),
                (Peak, 250.0, 0.0, 1.5),
                (Peak, 500.0, 1.0, 1.5),
                (Peak, 1000.0, 1.0, 1.5),
                (Peak, 2000.0, 2.0, 1.5),
                (Peak, 4000.0, 4.0, 1.5),
                (Peak, 8000.0, 3.0, 1.5),
                (Peak, 16_000.0, 2.0, 1.5),
            ]),
        ),
        preset(
            "full_bass",
            tr("풀 베이스", "Full bass"),
            music,
            tr(
                "저음을 올리고 고음을 크게 줄입니다 · Winamp",
                "More bass, much less treble · Winamp",
            ),
            winamp([5.5, 4.5, 3.5, 2.5, 0.0, -2.0, -4.0, -7.0]),
        ),
        preset(
            "pop",
            tr("팝", "Pop"),
            music,
            tr("중음을 도톰하게 올립니다 · Winamp", "Fuller mids · Winamp"),
            winamp([-1.5, 2.0, 2.5, 3.0, 2.0, -0.5, -1.5, -1.5]),
        ),
        preset(
            "rock",
            tr("록", "Rock"),
            music,
            tr(
                "중음을 줄이고 저음과 고음을 강조합니다 · Winamp",
                "Fewer mids, more bass and treble · Winamp",
            ),
            winamp([4.5, 3.5, -3.5, -4.0, -1.5, 1.0, 4.5, 6.5]),
        ),
        preset(
            "electronic",
            tr("일렉트로닉", "Electronic"),
            music,
            tr(
                "킥과 고음을 강조합니다 · Winamp의 Techno",
                "Stronger kick and treble · Techno from Winamp",
            ),
            winamp([4.5, 3.5, -0.5, -2.5, -2.5, -1.0, 4.5, 5.5]),
        ),
        preset(
            "dance",
            tr("댄스", "Dance"),
            music,
            tr(
                "저음을 올리고 고음을 줄입니다 · Winamp",
                "More bass, less treble · Winamp",
            ),
            winamp([6.0, 3.5, 0.0, -0.5, 0.0, -3.0, -4.0, -2.0]),
        ),
        preset(
            "club",
            tr("클럽", "Club"),
            music,
            tr(
                "중음을 넓게 올립니다 · Winamp",
                "A broad lift of the mids · Winamp",
            ),
            winamp([0.0, -0.5, 1.5, 2.0, 2.5, 3.0, 0.5, 0.0]),
        ),
        preset(
            "party",
            tr("파티", "Party"),
            music,
            tr(
                "저음과 가장 높은 소리를 올립니다 · Winamp",
                "More bass and more of the highest treble · Winamp",
            ),
            winamp([4.0, 4.0, -1.0, 0.0, 0.0, 0.0, -0.5, 2.5]),
        ),
        preset(
            "reggae",
            tr("레게", "Reggae"),
            music,
            tr(
                "중음을 줄이고 목소리와 기타를 올립니다 · Winamp",
                "Fewer mids, more vocals and guitar · Winamp",
            ),
            winamp([0.0, 0.0, 0.0, -4.0, 0.5, 3.0, 2.5, -0.5]),
        ),
        preset(
            "classical",
            tr("클래식", "Classical"),
            music,
            tr(
                "고음을 부드럽게 줄입니다 · Winamp",
                "Softens the treble · Winamp",
            ),
            winamp([0.0, 0.0, 0.0, 0.0, 0.0, 0.5, -4.5, -5.0]),
        ),
        preset(
            "live",
            tr("라이브", "Live"),
            music,
            tr(
                "깊은 저음을 줄이고 중음을 올립니다 · Winamp",
                "Less deep bass, more mids · Winamp",
            ),
            winamp([-3.5, -0.5, 2.0, 1.5, 2.5, 3.0, 1.0, 1.5]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PresetLibrary;

    #[test]
    fn factory_presets_are_valid_and_unique() {
        let presets = factory_presets();
        for (i, p) in presets.iter().enumerate() {
            assert_eq!(p.profile, p.profile.clone().sanitized(), "{}", p.name);
            assert!(
                presets[..i]
                    .iter()
                    .all(|o| o.id != p.id && o.name != p.name)
            );
        }
    }

    #[test]
    fn winamp_presets_follow_the_original_curve() {
        const FREQS: [f32; 10] = [
            60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12_000.0, 14_000.0, 16_000.0,
        ];
        // From 1 to 64 with 0 dB at 33, as in Winamp's files.
        let originals = [
            ("rock", [45, 40, 23, 19, 26, 39, 47, 50, 50, 50]),
            ("pop", [29, 40, 44, 45, 41, 30, 28, 28, 29, 29]),
            ("electronic", [45, 42, 33, 23, 24, 33, 45, 48, 48, 47]),
            ("classical", [33, 33, 33, 33, 33, 33, 20, 20, 20, 16]),
            ("live", [24, 33, 39, 41, 42, 42, 39, 37, 37, 36]),
            ("full_bass", [48, 48, 48, 42, 35, 25, 18, 15, 14, 14]),
            ("club", [33, 33, 38, 42, 42, 42, 38, 33, 33, 33]),
            ("reggae", [33, 33, 31, 22, 33, 43, 43, 33, 33, 33]),
        ];
        let library = PresetLibrary::default();
        for (id, points) in originals {
            let profile = &library.get(&format!("factory.{id}")).unwrap().profile;
            for (freq, point) in FREQS.into_iter().zip(points) {
                let wanted = (point as f32 - 33.0) / 31.0 * 12.0;
                let curve = profile.response_db(freq, 48_000.0);
                assert!(
                    (curve - wanted).abs() < 1.7,
                    "{id} {freq}: {curve} {wanted}"
                );
            }
        }
    }

    #[test]
    fn fone_presets_follow_the_original_curve() {
        let originals = [
            (
                "fps",
                [-5.0, -4.0, -3.0, -1.0, 0.0, 1.0, 4.0, 6.0, 3.0, 0.0],
            ),
            (
                "competitive",
                [-3.0, -2.0, -1.0, 0.0, 0.0, 1.0, 3.0, 4.0, 2.0, 1.0],
            ),
            (
                "explosions",
                [-9.0, -7.0, -4.0, -1.0, 0.0, 0.0, 1.0, 2.0, 1.0, 0.0],
            ),
            (
                "voice_chat",
                [-4.0, -3.0, -1.0, 0.0, 1.0, 3.0, 3.0, 1.0, 0.0, -1.0],
            ),
        ];
        let library = PresetLibrary::default();
        for (id, gains) in originals {
            let profile = &library.get(&format!("factory.{id}")).unwrap().profile;
            for (i, wanted) in gains.into_iter().enumerate() {
                let freq = 31.25 * 2f32.powi(i as i32);
                let curve = profile.response_db(freq, 48_000.0);
                assert!(
                    (curve - wanted).abs() < 0.7,
                    "{id} {freq}: {curve} {wanted}"
                );
            }
        }
    }
}
