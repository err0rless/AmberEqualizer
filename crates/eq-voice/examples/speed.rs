//! Measures how long blocks of 10 ms take.
//!
//!     cargo run --release -p eq-voice --example speed -- MIC.wav ENROLMENT.wav \
//!         [paced] [bypass] [light] [suppression] [lock]
//!
//! With `paced` the blocks come in real time as they do from a microphone. The
//! memory is then colder and the processor may run slower, which is closer to the
//! truth than one block right after the other. Without a choice all four cases are
//! measured.

use std::time::{Duration, Instant};

use eq_voice::{Enroller, FRAME, LockState, VoiceConfig, VoiceProcessor};

mod common;

const BLOCK: Duration = Duration::from_millis(10);

fn main() -> common::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [microphone, enrolment, options @ ..] = &args[..] else {
        return Err("expected MIC.wav ENROLMENT.wav".into());
    };
    let microphone = common::read(microphone.as_ref())?;
    let enrolment = common::read(enrolment.as_ref())?;
    let paced = options.iter().any(|option| option == "paced");

    let mut enroller = Enroller::new();
    enrolment
        .chunks(FRAME)
        .for_each(|block| enroller.push(block));
    let start = Instant::now();
    let print = enroller.finish()?;
    println!("creating the voice print: {:.0} ms", ms(start.elapsed()));
    let start = Instant::now();
    let processor = VoiceProcessor::new(&VoiceConfig::default())?;
    println!("creating a processor: {:.0} ms", ms(start.elapsed()));
    drop(processor);

    let cases = [
        ("bypass", 0.0, false),
        ("light", 1.0, false),
        ("suppression", 1.0, false),
        ("lock", 1.0, true),
    ];
    let chosen = |name: &str| options.iter().any(|option| option == name);
    let all = !cases.iter().any(|(name, ..)| chosen(name));
    for (name, suppression, lock) in cases {
        if !all && !chosen(name) {
            continue;
        }
        let config = VoiceConfig {
            suppression,
            light: name == "light",
            lock,
            print: Some(print.clone()),
            ..VoiceConfig::default()
        };
        let mut processor = VoiceProcessor::new(&config)?;
        let mut output = Vec::new();
        let start = Instant::now();
        while processor.lock_state() == LockState::Starting {
            std::thread::sleep(Duration::from_millis(1));
            processor.process(&[0.0; FRAME], &mut output);
        }
        if lock {
            println!("{name}: ready after {:.0} ms", ms(start.elapsed()));
        }
        let mut times = Vec::new();
        let mut next = Instant::now();
        for block in microphone.chunks_exact(FRAME) {
            if paced {
                next += BLOCK;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            output.clear();
            let start = Instant::now();
            processor.process(block, &mut output);
            times.push(ms(start.elapsed()));
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let share = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
        println!(
            "{name}: mean {mean:.2} ms ({:.1} % of a core), median {:.2}, 99 % below {:.2}, 99.9 % below {:.2}, worst {:.2}",
            100.0 * mean / ms(BLOCK),
            share(0.5),
            share(0.99),
            share(0.999),
            share(1.0),
        );
    }
    Ok(())
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}
