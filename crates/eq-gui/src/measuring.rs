//! Records a game while the player does what sounds tell them to.

use eq_core::tr;
use std::f32::consts::TAU;
use std::io;
use std::sync::{Arc, Mutex};

use eq_core::measurement::{Flaw, Measurement, RATE, Recordings, Strength};

use crate::backend::{Backend, Job};
use crate::lock;

/// Time to get back to the game.
pub const LEAD_SECONDS: f32 = 8.0;
/// Between the sound for a stage and its recording.
const REACTION_SECONDS: f32 = 1.2;
/// Between the end of a recording and the next sound.
const REST_SECONDS: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Lead,
    Idle,
    Steps,
    Shots,
}

impl Stage {
    pub const TASKS: [Self; 3] = [Self::Idle, Self::Steps, Self::Shots];

    /// Length of the recording.
    pub fn seconds(self) -> f32 {
        match self {
            Self::Lead => LEAD_SECONDS,
            Self::Idle => 4.0,
            Self::Steps | Self::Shots => 8.0,
        }
    }
}

/// When the stages are announced and when all is over, in seconds.
fn announcements() -> ([(Stage, f32); 3], f32) {
    let mut at = LEAD_SECONDS;
    let stages = Stage::TASKS.map(|stage| {
        let start = at;
        at += REACTION_SECONDS + stage.seconds() + REST_SECONDS;
        (stage, start)
    });
    (stages, at)
}

/// What happens at a time, and whether it is recorded.
pub fn stage_at(seconds: f32) -> (Stage, bool) {
    let (stages, _) = announcements();
    match stages.iter().rfind(|(_, start)| *start <= seconds) {
        None => (Stage::Lead, false),
        Some(&(stage, start)) => {
            let since = seconds - start - REACTION_SECONDS;
            (stage, (0.0..stage.seconds()).contains(&since))
        }
    }
}

/// One to three notes announce the stages, falling ones the end.
fn guide() -> Vec<f32> {
    let (stages, end) = announcements();
    let mut track = Vec::new();
    let mut add = |at: f32, sound: Vec<f32>| {
        track.resize((at * RATE as f32) as usize, 0.0);
        track.extend(sound);
    };
    for ((_, at), count) in stages.into_iter().zip(1..) {
        add(at, notes(count));
    }
    add(end, falling_notes());
    track
}

/// That many notes, loud enough for a game.
fn notes(count: usize) -> Vec<f32> {
    tones(&vec![1046.5; count], 0.25, 0.22)
}

/// Falling notes.
fn falling_notes() -> Vec<f32> {
    tones(&[1046.5, 784.0, 523.3], 0.25, 0.15)
}

/// Notes that start `spacing` seconds apart.
fn tones(notes: &[f32], level: f32, spacing: f32) -> Vec<f32> {
    const LENGTH: f32 = 0.25;
    let rate = RATE as f32;
    let spacing = (spacing * rate) as usize;
    let length = (LENGTH * rate) as usize;
    let mut sound = vec![0.0; (notes.len() - 1) * spacing + length];
    for (i, freq) in notes.iter().enumerate() {
        for (n, sample) in sound[i * spacing..][..length].iter_mut().enumerate() {
            let t = n as f32 / rate;
            let envelope = (t / 0.004).min(1.0) * (-t / 0.05).exp() * (1.0 - t / LENGTH);
            let wave = (TAU * freq * t).sin() + 0.2 * (TAU * 2.0 * freq * t).sin();
            *sample += level * envelope * wave;
        }
    }
    sound
}

#[derive(Default)]
struct Heard {
    /// Samples since the start.
    position: usize,
    recordings: Recordings,
}

impl Heard {
    /// Returns whether more is needed.
    fn hear(&mut self, samples: &[f32]) -> bool {
        let seconds = self.seconds();
        if let (stage, true) = stage_at(seconds) {
            let recording = match stage {
                Stage::Lead => return true,
                Stage::Idle => &mut self.recordings.idle,
                Stage::Steps => &mut self.recordings.steps,
                Stage::Shots => &mut self.recordings.shots,
            };
            recording.extend_from_slice(samples);
        }
        self.position += samples.len();
        self.seconds() < announcements().1
    }

    fn seconds(&self) -> f32 {
        self.position as f32 / (2 * RATE) as f32
    }
}

enum Phase {
    /// Explains what to do.
    Guide,
    Running {
        recording: Box<dyn Job>,
        heard: Arc<Mutex<Heard>>,
    },
    Failed(String),
    Done(Box<Measurement>),
}

/// What the UI shows.
pub enum View<'a> {
    Guide,
    /// With the share of everything that is done.
    Running(Stage, f32),
    Failed(&'a str),
    Done(&'a Measurement, Strength),
}

pub struct Measuring {
    /// File of the game.
    pub program: String,
    /// Of the suggestion.
    pub strength: Strength,
    phase: Phase,
    /// Tells the player what to do. The end is heard after the recording.
    guide: Option<Box<dyn Job>>,
}

impl Measuring {
    pub fn new(program: String) -> Self {
        Self {
            program,
            strength: Strength::default(),
            phase: Phase::Guide,
            guide: None,
        }
    }

    pub fn start(&mut self, backend: &mut dyn Backend) -> io::Result<()> {
        // Ends the last one before.
        self.phase = Phase::Guide;
        self.guide = None;
        let heard = Arc::new(Mutex::new(Heard::default()));
        let sink = heard.clone();
        let recording = backend.record_program(
            &self.program,
            Box::new(move |samples| lock(&sink).hear(samples)),
        )?;
        self.guide = Some(backend.play(guide().into())?);
        self.phase = Phase::Running { recording, heard };
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        matches!(self.phase, Phase::Running { .. })
    }

    /// Returns whether it has just ended.
    pub fn update(&mut self) -> bool {
        self.guide.take_if(|guide| guide.is_finished());
        if !matches!(&self.phase, Phase::Running { recording, .. } if recording.is_finished()) {
            return false;
        }
        let ended = std::mem::replace(&mut self.phase, Phase::Guide);
        let Phase::Running { recording, heard } = ended else {
            return false;
        };
        self.phase = match recording.finish() {
            Err(problem) => {
                self.guide = None;
                Phase::Failed(problem)
            }
            Ok(()) => {
                let recordings = std::mem::take(&mut lock(&heard).recordings);
                match Measurement::new(&recordings) {
                    Ok(measurement) => Phase::Done(measurement.into()),
                    Err(flaw) => Phase::Failed(explain(flaw).into()),
                }
            }
        };
        true
    }

    pub fn view(&self) -> View<'_> {
        match &self.phase {
            Phase::Guide => View::Guide,
            Phase::Running { heard, .. } => {
                let seconds = lock(heard).seconds();
                View::Running(stage_at(seconds).0, seconds / announcements().1)
            }
            Phase::Failed(problem) => View::Failed(problem),
            Phase::Done(measurement) => View::Done(measurement, self.strength),
        }
    }
}

fn explain(flaw: Flaw) -> &'static str {
    match flaw {
        Flaw::Silent => tr(
            "게임에서 소리가 나지 않았습니다. 게임 음량을 확인하고, 측정하는 동안 게임 창을 앞에 두세요.",
            "The game made no sound. Check its volume and keep its window in front while measuring.",
        ),
        Flaw::NoSteps => tr(
            "발소리가 주변 소리에 묻혔습니다. 조용한 곳에서 웅크리지 말고 뛰면서 다시 측정하세요.",
            "Your footsteps were lost in other sounds. Measure again somewhere quiet, running and not crouching.",
        ),
        Flaw::NoShots => tr(
            "총소리가 발소리보다 크지 않았습니다. 삑 소리가 세 번 나면 소음기 없는 총을 계속 쏘세요.",
            "The gunshots weren't louder than the footsteps. After three beeps, keep firing a gun without a suppressor.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stage_is_announced_before_it_is_recorded() {
        let (stages, end) = announcements();
        let track = guide();
        let loud = |from: f32, to: f32| {
            let at = |seconds: f32| ((seconds * RATE as f32) as usize).min(track.len());
            track[at(from)..at(to)].iter().any(|x| x.abs() > 0.05)
        };
        assert!(!loud(0.0, LEAD_SECONDS - 0.01));
        for (stage, start) in stages {
            assert!(loud(start, start + 0.1));
            assert_eq!(stage_at(start + 0.1), (stage, false));
            let first = start + REACTION_SECONDS;
            assert_eq!(stage_at(first + 0.1), (stage, true));
            assert_eq!(stage_at(first + stage.seconds() + 0.1), (stage, false));
            // The player hears only the game meanwhile.
            assert!(!loud(first, first + stage.seconds()));
        }
        assert!(loud(end, end + 0.1));
    }

    #[test]
    fn recordings_have_the_right_length() {
        let mut heard = Heard::default();
        while heard.hear(&[0.1; 960]) {}
        let seconds = |audio: &[f32]| audio.len() as f32 / (2 * RATE) as f32;
        let all = &heard.recordings;
        for (audio, stage) in [&all.idle, &all.steps, &all.shots]
            .into_iter()
            .zip(Stage::TASKS)
        {
            assert!((seconds(audio) - stage.seconds()).abs() < 0.03);
        }
    }
}
