//! Prints numbers that change with every bit of the output. Run it before and after
//! a refactoring, on the same machine:
//!
//! cargo run --release -p eq-voice --example fingerprint

use std::hash::{DefaultHasher, Hasher};

use eq_voice::{Enroller, Tone, VoiceConfig, demo_speech, process_recording};

fn main() {
    let speech = demo_speech(16.0);
    let mut enroller = Enroller::new();
    enroller.push(&speech);
    println!("enrolled {:.3}", enroller.progress());
    let print = enroller.finish().expect("the speech is long enough");

    // A second voice, half an octave higher, takes over in the middle.
    let mut seed = 1u32;
    let signal: Vec<f32> = (0..6 * 48_000)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed as f32 / u32::MAX as f32 - 0.5) * 0.02;
            let voice = if i < 3 * 48_000 {
                speech[i]
            } else {
                speech[(i - 3 * 48_000) * 3 / 2]
            };
            voice * 0.4 + noise
        })
        .collect();
    for (light, lock) in [(false, false), (false, true), (true, false), (true, true)] {
        for suppression in [1.0, 0.5, 0.0] {
            for tone in [Tone::Off, Tone::Auto] {
                let config = VoiceConfig {
                    light,
                    lock,
                    suppression,
                    tone,
                    leveling: tone == Tone::Auto,
                    print: Some(print.clone()),
                    ..VoiceConfig::default()
                };
                let output = process_recording(&config, &signal).expect("a thread can start");
                let mut hasher = DefaultHasher::new();
                output.iter().for_each(|x| hasher.write_u32(x.to_bits()));
                println!(
                    "light {light:5} lock {lock:5} suppression {suppression:.1} tone {tone:?}: {:016x}",
                    hasher.finish()
                );
            }
        }
    }
}
