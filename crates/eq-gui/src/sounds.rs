//! Short sounds that tell what a key has done, some of them made by the user.

use std::f32::consts::TAU;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eq_audio::{MuteSounds, RATE};
use eq_core::storage::write_file;
use serde::{Deserialize, Serialize};

pub type Clip = Arc<Vec<f32>>;

/// The longest sound that a user can make.
pub const LONGEST: f32 = 2.5;

/// What the key for muting plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MuteSound {
    Off,
    #[default]
    Bell,
    Marimba,
    Beep,
    /// Recorded by the user or from files.
    Own,
}

/// How a note sounds.
struct Voice {
    /// Strength of its multiples: the note itself comes first.
    partials: &'static [(f32, f32)],
    attack: f32,
    /// Until it has lost most of its strength.
    decay: f32,
    /// Of the note, which then ends.
    length: f32,
}

const BELL: Voice = Voice {
    partials: &[(1.0, 1.0), (2.0, 0.35), (3.01, 0.12)],
    attack: 0.003,
    decay: 0.11,
    length: 0.42,
};
const MARIMBA: Voice = Voice {
    partials: &[(1.0, 1.0), (3.9, 0.12)],
    attack: 0.012,
    decay: 0.09,
    length: 0.36,
};
/// Does not decay, so it is heard best while much else is going on.
const BEEP: Voice = Voice {
    partials: &[(1.0, 1.0), (3.0, 0.3), (5.0, 0.12)],
    attack: 0.004,
    decay: 1.0,
    length: 0.09,
};

/// Notes and the seconds at which they start.
fn melody(voice: &Voice, level: f32, notes: &[(f32, f32)]) -> Vec<f32> {
    let rate = RATE as f32;
    let last = notes.last().map_or(0.0, |(_, start)| *start);
    let mut sound = vec![0.0; ((last + voice.length) * rate) as usize];
    let scale = level / voice.partials.iter().map(|(_, share)| share).sum::<f32>();
    for &(freq, start) in notes {
        for (n, sample) in sound[(start * rate) as usize..].iter_mut().enumerate() {
            let t = n as f32 / rate;
            if t >= voice.length {
                break;
            }
            let end = ((voice.length - t) / 0.02).min(1.0);
            let envelope = (t / voice.attack).min(1.0) * (-t / voice.decay).exp() * end;
            let partials = voice.partials.iter();
            let wave: f32 = partials
                .map(|(n, share)| share * (TAU * freq * n * t).sin())
                .sum();
            *sample += scale * envelope * wave;
        }
    }
    sound
}

/// The microphone is off, and it is on again. One can tell them apart by the pitch of the
/// first note already, not only by the direction: that would be lost behind a shot.
pub fn of_mute(sound: MuteSound) -> Option<MuteSounds> {
    let [off, on] = match sound {
        MuteSound::Off => return None,
        MuteSound::Bell | MuteSound::Own => [
            melody(&BELL, 0.5, &[(587.3, 0.0), (293.7, 0.13)]),
            melody(&BELL, 0.42, &[(880.0, 0.0), (1760.0, 0.13)]),
        ],
        MuteSound::Marimba => [
            melody(&MARIMBA, 0.5, &[(392.0, 0.0), (261.6, 0.15)]),
            melody(&MARIMBA, 0.42, &[(698.5, 0.0), (1046.5, 0.15)]),
        ],
        // Also by the number of notes.
        MuteSound::Beep => [
            melody(&BEEP, 0.36, &[(330.0, 0.0), (330.0, 0.08), (330.0, 0.16)]),
            melody(&BEEP, 0.24, &[(1046.5, 0.0), (1046.5, 0.14)]),
        ],
    };
    Some([Arc::new(off), Arc::new(on)])
}

/// Something else than the microphone was switched off, or on. Shorter and quieter than the
/// sounds for muting, so that nobody takes one for the other.
pub fn of_switch(on: bool) -> Clip {
    let notes: &[(f32, f32)] = if on {
        &[(659.3, 0.0), (987.8, 0.07)]
    } else {
        &[(493.9, 0.0)]
    };
    Arc::new(melody(&MARIMBA, 0.26, notes))
}

/// Makes something usable of what the user has recorded or chosen: without the silence
/// around it, and about as loud as the other sounds. `None` if there is nothing to hear.
pub fn prepared(audio: &[f32]) -> Option<Vec<f32>> {
    /// Of the loudest part. Rather quiet, as the player hears it often.
    const LOUDNESS: f32 = 0.13;
    const HIGHEST: f32 = 0.7;
    const BLOCK: usize = RATE as usize / 50;
    const SILENCE: f32 = 0.0005;
    let enough = (LONGEST * RATE as f32) as usize;
    let mean = |block: &[f32]| block.iter().sum::<f32>() / block.len() as f32;
    let audio = &audio[..audio.len().min(2 * enough)];
    let powers: Vec<f32> = audio
        .chunks(BLOCK)
        .map(|block| {
            // Some microphones add a constant.
            let mean = mean(block);
            let power: f32 = block.iter().map(|x| (x - mean).powi(2)).sum();
            (power / block.len() as f32).sqrt()
        })
        .collect();
    let loudest = powers.iter().copied().fold(0.0, f32::max);
    if !loudest.is_finite() || loudest < SILENCE {
        return None;
    }
    let is_heard = |power: &f32| *power > loudest * 0.03;
    let first = powers.iter().position(is_heard)?.saturating_sub(1);
    let last = powers.iter().rposition(is_heard)? + 2;
    let part = &audio[first * BLOCK..(last * BLOCK).min(audio.len())];
    let part = &part[..part.len().min(enough)];
    let mean = mean(part);
    let highest = part.iter().map(|x| (x - mean).abs()).fold(0.0, f32::max);
    let gain = (LOUDNESS / loudest).min(HIGHEST / highest);
    let fade = (part.len() / 4).min(RATE as usize / 100) as f32;
    let length = part.len() as f32;
    let faded = part.iter().enumerate().map(|(i, x)| {
        let i = i as f32;
        (x - mean) * gain * ((i + 1.0) / fade).min((length - i) / fade).min(1.0)
    });
    Some(faded.collect())
}

/// For muting and for the end of it.
fn paths(dir: &Path) -> [PathBuf; 2] {
    ["mute.wav", "unmute.wav"].map(|name| dir.join("sounds").join(name))
}

/// The sounds of the user, as far as there are any.
pub fn load(dir: &Path) -> [Option<Clip>; 2] {
    paths(dir).map(|path| {
        let audio = from_wav(&fs::read(path).ok()?)?;
        Some(Arc::new(audio))
    })
}

/// `which` is 0 for muting and 1 for the end of it.
pub fn save(dir: &Path, which: usize, audio: &[f32]) -> io::Result<()> {
    let path = &paths(dir)[which];
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    write_file(path, &to_wav(audio))
}

const HEADER: usize = 44;

/// Mono with 16 bits, which every program can play.
fn to_wav(audio: &[f32]) -> Vec<u8> {
    let size = audio.len() as u32 * 2;
    let mut file = Vec::with_capacity(HEADER + size as usize);
    file.extend(b"RIFF");
    file.extend((HEADER as u32 - 8 + size).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend(size.to_le_bytes());
    let samples = audio.iter().map(|x| (x.clamp(-1.0, 1.0) * 32_767.0) as i16);
    file.extend(samples.flat_map(i16::to_le_bytes));
    file
}

/// Reads what [`to_wav`] has written, nothing else.
pub fn from_wav(file: &[u8]) -> Option<Vec<f32>> {
    let (header, samples) = file.split_at_checked(HEADER)?;
    // Without the two lengths.
    let same = |range: std::ops::Range<usize>| header[range.clone()] == to_wav(&[])[range];
    if !same(0..4) || !same(8..40) {
        return None;
    }
    let samples = samples.chunks_exact(2);
    let samples = samples.map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_767.0);
    let longest = (LONGEST * RATE as f32) as usize;
    Some(samples.take(longest).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How often it swings in the first 50 ms.
    fn pitch(sound: &[f32]) -> f32 {
        let part = &sound[..RATE as usize / 20];
        let turns = part.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0));
        turns.count() as f32 * 10.0
    }

    #[test]
    fn muting_sounds_lower_than_its_end() {
        assert!(of_mute(MuteSound::Off).is_none());
        for sound in [MuteSound::Bell, MuteSound::Marimba, MuteSound::Beep] {
            let [off, on] = of_mute(sound).unwrap();
            assert!(pitch(&off) * 1.4 < pitch(&on), "{sound:?}");
            for clip in [off, on] {
                assert!(clip.len() < RATE as usize * 6 / 10, "{sound:?}");
                let highest = clip.iter().map(|x| x.abs()).fold(0.0, f32::max);
                assert!((0.12..0.5).contains(&highest), "{sound:?}: {highest}");
            }
        }
        assert_ne!(of_switch(true), of_switch(false));
    }

    #[test]
    fn recordings_lose_their_silence_and_get_a_common_loudness() {
        let rate = RATE as usize;
        let tone = |level: f32| -> Vec<f32> {
            let inside = |i: usize| (rate / 2..rate).contains(&i);
            let at = |i: usize| (TAU * 440.0 * i as f32 / RATE as f32).sin() * level;
            let sample = |i| 0.01 + if inside(i) { at(i) } else { 0.0 };
            (0..rate * 2).map(sample).collect()
        };
        for level in [0.004, 0.05, 0.9] {
            let clip = prepared(&tone(level)).unwrap();
            let seconds = clip.len() as f32 / RATE as f32;
            assert!((0.5..0.57).contains(&seconds), "{level}: {seconds}");
            let highest = clip.iter().map(|x| x.abs()).fold(0.0, f32::max);
            assert!((highest - 0.184).abs() < 0.01, "{level}: {highest}");
            assert!(clip[0].abs() < 0.02 && clip.last().unwrap().abs() < 0.02);
        }
        assert!(prepared(&vec![0.01; rate]).is_none());
        assert!(prepared(&[]).is_none());
        assert!(prepared(&[f32::NAN; 4000]).is_none());
        let long = prepared(
            &vec![0.5; rate * 9]
                .iter()
                .enumerate()
                .map(|(i, x)| x * (i as f32 * 0.1).sin())
                .collect::<Vec<_>>(),
        );
        assert_eq!(long.unwrap().len(), (LONGEST * RATE as f32) as usize);
    }

    #[test]
    fn sounds_are_kept_in_files() {
        let dir = std::env::temp_dir().join(format!("eq-sounds-{}", std::process::id()));
        assert_eq!(load(&dir), [None, None]);
        save(&dir, 1, &[0.0, 0.5, -1.0]).unwrap();
        let [off, on] = load(&dir);
        assert!(off.is_none());
        let on = on.unwrap();
        assert_eq!(on.len(), 3);
        assert!((on[1] - 0.5).abs() < 1e-3 && (on[2] + 1.0).abs() < 1e-3);
        fs::write(&paths(&dir)[1], b"RIFF").unwrap();
        assert_eq!(load(&dir)[1], None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
