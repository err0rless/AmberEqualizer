//! Measures how long blocks of 10 ms take.
//!
//!     cargo run --release -p eq-voice --example speed -- MIC.wav ENROLMENT.wav [paced]
//!
//! With `paced` the blocks come in real time as they do from a microphone. The
//! memory is then colder and the processor may run slower, which is closer to the
//! truth than one block right after the other.

use std::time::{Duration, Instant};

use eq_voice::{Enroller, FRAME, LockState, VoiceConfig, VoiceProcessor};

mod common;

const BLOCK: Duration = Duration::from_millis(10);

fn main() -> common::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [microphone, enrolment, rest @ ..] = &args[..] else {
        return Err("expected MIC.wav ENROLMENT.wav".into());
    };
    let microphone = common::read(microphone.as_ref())?;
    let enrolment = common::read(enrolment.as_ref())?;
    let paced = rest.iter().any(|arg| arg == "paced");

    let mut enroller = Enroller::new()?;
    enrolment
        .chunks(FRAME)
        .for_each(|block| enroller.push(block));
    let start = Instant::now();
    let print = enroller.finish()?;
    println!("creating the voice print takes {:.0?}", start.elapsed());
    let start = Instant::now();
    drop(VoiceProcessor::new(&VoiceConfig::default())?);
    println!("creating a processor takes {:.0?}", start.elapsed());

    let mut config = VoiceConfig {
        print: Some(print),
        ..VoiceConfig::default()
    };
    for (name, lock, suppression) in [
        ("bypass", false, 0.0),
        ("suppression", false, 1.0),
        ("suppression and lock", true, 1.0),
    ] {
        config.lock = lock;
        config.suppression = suppression;
        let mut processor = VoiceProcessor::new(&config)?;
        let mut output = Vec::new();
        while processor.state().lock == LockState::Starting {
            std::thread::sleep(BLOCK);
            processor.process(&[0.0; FRAME], &mut output);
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
            times.push(start.elapsed());
        }
        times.sort();
        let mean = times.iter().sum::<Duration>() / times.len() as u32;
        let share = |part: f32| times[((times.len() - 1) as f32 * part) as usize];
        println!(
            "{name}: mean {mean:.0?} ({:.1} % of a core), median {:.0?}, 99 % below {:.0?}, worst {:.0?}",
            100.0 * mean.as_secs_f32() / BLOCK.as_secs_f32(),
            share(0.5),
            share(0.99),
            share(1.0),
        );
    }
    Ok(())
}
