//! Work that would hold up the audio thread, on a thread of its own.

use std::{
    cell::LazyCell,
    collections::VecDeque,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use crate::{
    VoicePrint,
    encoder::Encoder,
    extractor::{EncodedPhrase, Extractor, Voice},
    follower::Follower,
    highpass::HighPass,
    judge::Question,
    lock::Lock,
    models,
    nn::Weights,
    speaker::{Fingerprint, SpeakerNet},
};

pub(crate) enum Job {
    /// Get everything ready to follow this voice.
    Prepare(VoicePrint),
    Identify(Question),
    /// Improve what is known about the voice from the last `Prepare` with speech
    /// of the current session.
    Learn(Vec<f32>),
    /// Free memory that is no longer in use.
    Discard(Box<dyn Send>),
    /// Say when everything before this is done.
    Report,
}

pub(crate) enum Outcome {
    Ready(Box<Lock>),
    Identified(Question, Box<Fingerprint>),
    /// What is known about the voice now, and whether that includes any lesson.
    Taught(Box<Voice>, bool),
    /// The speech from `Learn`, whether it was of use or not.
    LessonOver(Vec<f32>),
    Done,
}

/// Without this handle the thread ends as soon as it has a result to deliver or no
/// work left.
pub(crate) struct Helper {
    jobs: Sender<Job>,
    outcomes: Receiver<Outcome>,
}

impl Helper {
    pub(crate) fn start() -> std::io::Result<Self> {
        let (jobs, inbox) = channel();
        let (outbox, outcomes) = channel();
        thread::Builder::new()
            .name("eq-voice".into())
            .spawn(move || work(inbox, outbox))?;
        Ok(Self { jobs, outcomes })
    }

    pub(crate) fn give(&self, job: Job) {
        // The thread only ends early if it panics. The lock then stays as it is.
        let _ = self.jobs.send(job);
    }

    /// Something that has been finished since the last call. Never waits.
    pub(crate) fn take(&self) -> Option<Outcome> {
        self.outcomes.try_recv().ok()
    }

    /// The next outcome, or nothing once all jobs so far are done. Waits for it.
    pub(crate) fn wait(&self) -> Option<Outcome> {
        self.outcomes
            .recv()
            .ok()
            .filter(|x| !matches!(x, Outcome::Done))
    }
}

fn work(inbox: Receiver<Job>, outbox: Sender<Outcome>) {
    // Most users never switch the lock on, so nothing is loaded in advance.
    let speaker = LazyCell::new(|| SpeakerNet::new(&Weights::new(models::SPEAKER)));
    let mut user = None;
    for job in inbox {
        let outcome = match job {
            Job::Prepare(print) => {
                let weights = Weights::new(models::EXTRACTOR);
                let user = user.insert(User::new(&print, &speaker, &weights));
                let voice = user.voice();
                let mut extractor = Extractor::new(&weights);
                extractor.warm_up(&voice);
                let follower = Follower::new(extractor, voice);
                Some(Outcome::Ready(Box::new(Lock::new(
                    follower,
                    user.fingerprint.clone(),
                ))))
            }
            Job::Identify(question) => {
                let voice = speaker.run(&question.speech);
                if let Some(user) = &mut user
                    && user.doubt(&voice)
                {
                    let _ = outbox.send(user.learned());
                }
                Some(Outcome::Identified(question, Box::new(voice)))
            }
            Job::Learn(mut speech) => {
                if let Some(user) = &mut user
                    && user.learn(&mut speech, &speaker)
                {
                    let _ = outbox.send(user.learned());
                }
                Some(Outcome::LessonOver(speech))
            }
            Job::Discard(waste) => {
                drop(waste);
                None
            }
            Job::Report => Some(Outcome::Done),
        };
        if outcome.is_some_and(|outcome| outbox.send(outcome).is_err()) {
            return;
        }
    }
}

/// Everything about the voice that the lock follows.
struct User {
    encoder: Encoder,
    fingerprint: Fingerprint,
    enrolled: Vec<EncodedPhrase>,
    /// Learned in this session, the latest last.
    lessons: VecDeque<Lesson>,
}

struct Lesson {
    phrase: EncodedPhrase,
    fingerprint: Fingerprint,
}

impl User {
    /// `weights` are those of the extractor.
    fn new(print: &VoicePrint, speaker: &SpeakerNet, weights: &Weights) -> Self {
        let mut speech = print.speech();
        let fingerprint = speaker.run(&speech);
        // The extractor hears the microphone through the same filter.
        HighPass::new().run(&mut speech);
        let encoder = Encoder::new(weights);
        Self {
            fingerprint,
            enrolled: speech
                .chunks_exact(Encoder::SAMPLES)
                .map(|phrase| encoder.run(phrase))
                .collect(),
            lessons: VecDeque::new(),
            encoder,
        }
    }

    fn voice(&self) -> Box<Voice> {
        let lessons = self.lessons.iter().map(|lesson| &lesson.phrase);
        Box::new(Voice::new(self.enrolled.iter().chain(lessons)))
    }

    fn learned(&self) -> Outcome {
        Outcome::Taught(self.voice(), !self.lessons.is_empty())
    }

    /// Adds a lesson, but only if it certainly comes from the user: with a wrong
    /// one the extractor would let somebody else pass. Tells whether it did.
    /// Changes the speech.
    fn learn(&mut self, speech: &mut [f32], speaker: &SpeakerNet) -> bool {
        const CERTAIN: f32 = 0.55;
        /// The extractor needs more time for every lesson.
        const MOST: usize = 2;
        let fingerprint = speaker.run(speech);
        if fingerprint.similarity(&self.fingerprint) < CERTAIN {
            return false;
        }
        if self.lessons.len() == MOST {
            self.lessons.pop_front();
        }
        HighPass::new().run(speech);
        let phrase = self.encoder.run(speech);
        self.lessons.push_back(Lesson {
            phrase,
            fingerprint,
        });
        true
    }

    /// Drops lessons that turn out to be from somebody else: they resemble a voice
    /// that is clearly not the user's. Tells whether there were any.
    fn doubt(&mut self, voice: &Fingerprint) -> bool {
        const STRANGER: f32 = 0.25;
        const SAME: f32 = 0.55;
        if voice.similarity(&self.fingerprint) > STRANGER {
            return false;
        }
        let before = self.lessons.len();
        self.lessons
            .retain(|lesson| voice.similarity(&lesson.fingerprint) < SAME);
        self.lessons.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{CHILD, MAN, speech};

    #[test]
    fn only_speech_of_the_user_is_learned() {
        let speaker = SpeakerNet::new(&Weights::new(models::SPEAKER));
        let mut own = speech(MAN, 3.0, 16_000.0);
        let foreign = speech(CHILD, 3.0, 16_000.0);
        let mut user = User::new(
            &VoicePrint::new(&own),
            &speaker,
            &Weights::new(models::EXTRACTOR),
        );
        assert!(!user.learn(&mut foreign.clone(), &speaker));
        assert!(user.learn(&mut own, &speaker));

        let fingerprint = speaker.run(&foreign);
        assert!(!user.doubt(&fingerprint));
        let phrase = user.encoder.run(&foreign);
        user.lessons.push_back(Lesson {
            phrase,
            fingerprint: fingerprint.clone(),
        });
        assert!(user.doubt(&fingerprint));
        assert_eq!(user.lessons.len(), 1);
    }
}
