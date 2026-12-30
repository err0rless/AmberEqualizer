//! Learns the voice of the user.

use eq_core::tr;
use std::sync::{Arc, Mutex};

use eq_voice::{EnrollError, Enroller, SignalProblem, VoicePrint};

use crate::backend::{Backend, Job};
use crate::lock;

fn hint(problem: SignalProblem) -> &'static str {
    match problem {
        SignalProblem::TooQuiet => tr(
            "소리가 작습니다. 마이크에 가까이 대고 말해 주세요.",
            "Too quiet. Speak closer to the microphone.",
        ),
        SignalProblem::TooNoisy => tr(
            "주변이 시끄럽습니다. 음악이나 선풍기를 잠시 꺼 주세요.",
            "Too noisy. Turn off music or fans for a moment.",
        ),
        SignalProblem::Clipping => tr(
            "소리가 너무 큽니다. 마이크에서 조금 떨어져 주세요.",
            "Too loud. Move away from the microphone a little.",
        ),
    }
}

fn enroll_error(error: EnrollError) -> String {
    match error {
        EnrollError::SeveralVoices => tr(
            "여러 사람의 목소리가 섞였습니다. 혼자 있을 때 다시 해 주세요.",
            "Several voices were mixed. Try again when you are alone.",
        ),
        EnrollError::NotEnoughSpeech => tr(
            "목소리를 충분히 듣지 못했습니다. 다시 해 주세요.",
            "Not enough speech was heard. Try again.",
        ),
    }
    .into()
}

/// Learns the voice of the user from the microphone.
pub struct Enrollment {
    job: Option<Box<dyn Job>>,
    shared: Arc<Mutex<Enrolled>>,
}

#[derive(Default)]
struct Enrolled {
    progress: f32,
    hint: Option<&'static str>,
    result: Option<Result<VoicePrint, String>>,
}

impl Enrollment {
    pub fn start(backend: &mut dyn Backend, device: &str) -> Result<Self, String> {
        const PATIENCE: usize = 3 * eq_voice::SAMPLE_RATE as usize;
        let mut enroller = Some(Enroller::new());
        let mut heard = 0;
        let shared = Arc::new(Mutex::new(Enrolled::default()));
        let sink = shared.clone();
        let job = backend
            .record(
                device,
                Box::new(move |samples| {
                    let Some(active) = &mut enroller else {
                        return false;
                    };
                    active.push(samples);
                    heard += samples.len();
                    let progress = active.progress();
                    // Nobody has to talk right from the start.
                    let problem = active
                        .problem()
                        .filter(|p| *p != SignalProblem::TooQuiet || heard > PATIENCE);
                    {
                        let mut shared = lock(&sink);
                        shared.progress = progress;
                        shared.hint = problem.map(hint);
                    }
                    if progress < 1.0 {
                        return true;
                    }
                    let result = active.finish().map_err(enroll_error);
                    enroller = None;
                    lock(&sink).result = Some(result);
                    false
                }),
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            job: Some(job),
            shared,
        })
    }

    pub fn progress(&self) -> f32 {
        lock(&self.shared).progress
    }

    /// What the user should change for a better result.
    pub fn hint(&self) -> Option<&'static str> {
        lock(&self.shared).hint
    }

    /// The voice print or the reason why there is none, once it has ended.
    pub fn result(&mut self) -> Option<Result<VoicePrint, String>> {
        let job = self.job.take_if(|job| job.is_finished())?;
        let ended = job.finish();
        let result = lock(&self.shared).result.take();
        Some(match (ended, result) {
            (_, Some(result)) => result,
            (Err(e), None) => Err(e),
            (Ok(()), None) => {
                Err(tr("녹음이 중단됐습니다.", "The recording was interrupted.").into())
            }
        })
    }
}
