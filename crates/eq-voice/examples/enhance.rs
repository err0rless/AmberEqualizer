//! Cleans the scenes that `eval/make_scenes.py` has made, for `eval/measure.py`.
//!
//!     cargo run --release -p eq-voice --example enhance -- \
//!         SCENES OUT [threads=4] [only=fan,turns] [lock=1] [strictness=0.5]
//!         [suppression=1] [light=1] [enroll=DIR]
//!
//! With the lock every scene is processed for the voice in
//! `enroll/<speaker>.wav`, which goes through the `Enroller` first.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use eq_voice::{Enroller, FRAME, SAMPLE_RATE, VoiceConfig, VoicePrint, process_recording};

mod common;

use common::Result;

fn main() -> Result<()> {
    let mut paths = Vec::new();
    let mut options = HashMap::new();
    for arg in std::env::args().skip(1) {
        match arg.split_once('=') {
            Some((name, value)) => drop(options.insert(name.to_owned(), value.to_owned())),
            None => paths.push(PathBuf::from(arg)),
        }
    }
    let [scenes, out] = &paths[..] else {
        return Err("expected SCENES OUT".into());
    };
    let number = |name: &str, default: f32| options.get(name).map_or(Ok(default), |v| v.parse());
    let config = VoiceConfig {
        suppression: number("suppression", 1.0)?,
        light: number("light", 1.0)? != 0.0,
        lock: number("lock", 1.0)? != 0.0,
        strictness: number("strictness", 0.5)?,
        print: None,
        ..VoiceConfig::default()
    };
    let enroll = options
        .get("enroll")
        .map_or(scenes.join("enroll"), PathBuf::from);
    let only: Option<Vec<&str>> = options.get("only").map(|only| only.split(',').collect());
    let mut names: Vec<String> = std::fs::read_dir(scenes)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| scenes.join(name).join("mix.wav").exists())
        .filter(|name| {
            let condition = name
                .rsplit_once('_')
                .map_or(&name[..], |(condition, _)| condition);
            only.as_ref()
                .is_none_or(|only| only.iter().any(|o| o == name || *o == condition))
        })
        .collect();
    names.sort();
    std::fs::create_dir_all(out)?;

    let prints: Mutex<HashMap<String, Arc<OnceLock<Learned>>>> = Mutex::default();
    let print_of = |speaker: &str| -> Result<VoicePrint> {
        let print = prints
            .lock()
            .unwrap()
            .entry(speaker.to_owned())
            .or_default()
            .clone();
        let recording = common::read(&enroll.join(format!("{speaker}.wav")))?;
        // Others wait for the first one that needs this voice.
        Ok(print.get_or_init(|| learn(&recording)).clone()?)
    };
    let render = |name: &str| -> Result<()> {
        let folder = scenes.join(name);
        let mut config = config.clone();
        if config.lock {
            let scene: serde_json::Value =
                serde_json::from_slice(&std::fs::read(folder.join("scene.json"))?)?;
            config.print = Some(print_of(scene["speaker"].as_str().ok_or("no speaker")?)?);
        }
        let output = process_recording(&config, &common::read(&folder.join("mix.wav"))?)?;
        write(&out.join(format!("{name}.wav")), &output)
    };
    let (next, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..number("threads", 4.0).unwrap_or(1.0) as usize {
            scope.spawn(|| {
                while let Some(name) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(error) = render(name) {
                        eprintln!("{name}: {error}");
                        failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    match failed.into_inner() {
        0 => Ok(()),
        failed => Err(format!("{failed} of {} scenes failed", names.len()).into()),
    }
}

type Learned = std::result::Result<VoicePrint, String>;

fn learn(recording: &[f32]) -> Learned {
    let mut enroller = Enroller::new();
    let mut problems = HashMap::new();
    // Short recordings are used more than once.
    for frame in recording
        .chunks_exact(FRAME)
        .cycle()
        .take(80 * SAMPLE_RATE as usize / FRAME)
    {
        enroller.push(frame);
        if let Some(problem) = enroller.problem() {
            *problems.entry(format!("{problem:?}")).or_insert(0) += 1;
        }
        if enroller.progress() >= 1.0 {
            break;
        }
    }
    enroller
        .finish()
        .map_err(|e| format!("{e}, frames with problems: {problems:?}"))
}

fn write(path: &Path, samples: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::create(path, spec)?;
    samples.iter().try_for_each(|x| wav.write_sample(*x))?;
    Ok(wav.finalize()?)
}
