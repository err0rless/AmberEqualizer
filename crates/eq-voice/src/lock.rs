//! The speaker lock: finds the parts of a signal that belong to the user.

use realfft::num_complex::Complex32;

use crate::{
    extractor::Voice,
    follower::Follower,
    judge::{Judge, Power, Question, Verdict},
    level::{VOICE, power},
    speaker::Fingerprint,
    stft::Narrow,
};

/// Bins up to 7 kHz, for which the follower knows the voice. The gain above comes
/// from the upper half of them.
const KNOWN: usize = 140;
const UPPER: usize = KNOWN / 2;

/// What the speaker lock is doing right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LockState {
    /// Switched off, or there is no voice print.
    #[default]
    Off,
    /// A new voice print is being prepared. Until then every voice passes.
    Starting,
    /// Nobody is speaking.
    Idle,
    /// The user is speaking.
    Open,
    /// Somebody else is speaking and is held back.
    Closed,
}

pub(crate) struct Lock {
    follower: Follower,
    judge: Judge,
    /// Frames to let pass until the follower knows what belongs to the user.
    blind: usize,
    /// The denoised signal and the user's part of it, for the judge.
    all: Narrow,
    kept: Narrow,
    /// Sums of the power up to each bin, for all and for the kept part.
    sums: [Vec<f32>; 2],
    /// How well the follower recognises the user in the current sound, 0 to 1.
    recognised: f32,
    /// Gain for a sound of which the follower keeps everything. More than 1, because
    /// it often loses a part of the voice.
    margin: f32,
    /// Bounds of the gain, by which the judge overrules the follower.
    least: f32,
    most: f32,
    /// Share of the current signal that passes.
    passing: f32,
}

impl Lock {
    pub(crate) fn new(follower: Follower, user: Fingerprint) -> Self {
        Self {
            follower,
            judge: Judge::new(user),
            blind: Follower::INCOMPLETE,
            all: Narrow::new(),
            kept: Narrow::new(),
            sums: std::array::from_fn(|_| vec![0.0; KNOWN + 1]),
            recognised: 0.0,
            margin: margin(0.5),
            least: 0.0,
            most: 1.0,
            passing: 1.0,
        }
    }

    /// See [`VoiceConfig::strictness`](crate::VoiceConfig::strictness).
    pub(crate) fn set_strictness(&mut self, strictness: f32) {
        self.judge.set_strictness(strictness);
        self.margin = margin(strictness);
    }

    /// Takes a new frame of the microphone. `noisy` and `clean` are what goes into
    /// and comes out of the suppressor for the frame that it puts out now. Writes
    /// the gain for every bin of the latter.
    pub(crate) fn run(
        &mut self,
        input: &[f32],
        noisy: &[Complex32],
        clean: &[Complex32],
        gains: &mut [f32],
    ) {
        let voice = self.follower.run(input);
        if self.blind > 0 {
            self.blind -= 1;
            gains.fill(1.0);
            return;
        }
        let power = Power {
            noisy: power(noisy),
            speech: power(clean),
            kept: power(voice),
        };
        self.judge
            .hear(power, self.all.run(clean), self.kept.run(voice));
        let share = if power.speech > 1e-6 {
            power.kept / power.speech
        } else {
            0.0
        };
        self.recognised = (self.recognised * 0.9).max((4.0 * share).min(1.0));
        let (least, most) = match (self.judge.open(), self.judge.verdict()) {
            (false, Verdict::User) => (1.0, 1.0),
            (true, Verdict::Other) => (0.0, 0.0),
            // Noise makes the follower lose parts of the voice.
            (true, Verdict::User) => (0.5 * self.recognised, 1.0),
            (true, _) => (0.25 * self.recognised, 1.0),
            (false, _) => (0.0, 1.0),
        };
        // In doubt for the user until the judge has heard enough.
        let doubt = (self.judge.open(), self.judge.verdict()) == (false, Verdict::Pending);
        let margin = self.margin * if doubt { 2.0 } else { 1.0 };
        self.least += 0.3 * (least - self.least);
        self.most += 0.3 * (most - self.most);

        for (sums, x) in self.sums.iter_mut().zip([clean, voice]) {
            for (f, x) in x[..KNOWN].iter().enumerate() {
                sums[f + 1] = sums[f] + x.norm_sqr();
            }
        }
        let gain = |from: usize, to: usize| {
            let [all, kept] = [0, 1].map(|i| (self.sums[i][to] - self.sums[i][from]).max(0.0));
            let gain = margin * (kept + 1e-9) / (all + 1e-9);
            gain.max(self.least).min(self.most)
        };
        for (f, y) in gains[..KNOWN].iter_mut().enumerate() {
            let width = f / 20 + 1;
            *y = gain(f.saturating_sub(width), (f + width + 1).min(KNOWN));
        }
        gains[KNOWN..].fill(gain(UPPER, KNOWN));

        let passed: f32 = VOICE
            .map(|f| clean[f].norm_sqr() * gains[f] * gains[f])
            .sum();
        self.passing = passed / (VOICE.map(|f| clean[f].norm_sqr()).sum::<f32>() + 1e-9);
    }

    pub(crate) fn state(&self) -> LockState {
        match self.judge.speaking() {
            false => LockState::Idle,
            true if self.passing > 0.25 => LockState::Open,
            true => LockState::Closed,
        }
    }

    #[cfg(test)]
    pub(crate) fn judge(&self) -> &Judge {
        &self.judge
    }

    /// Speech that the lock wants to have identified, now and then.
    pub(crate) fn question(&mut self) -> Option<Question> {
        self.judge.question()
    }

    /// Returns memory that is left over, if there is any.
    pub(crate) fn answer(&mut self, question: Question, voice: &Fingerprint) -> Option<Vec<f32>> {
        self.judge.answer(question, voice)
    }

    /// Fresh speech of the user to learn from, now and then.
    pub(crate) fn lesson(&mut self) -> Option<Vec<f32>> {
        self.judge.lesson()
    }

    /// Takes the memory of a lesson that is over. Returns what is left over.
    pub(crate) fn take_back(&mut self, lesson: Vec<f32>) -> Option<Vec<f32>> {
        self.judge.take_back(lesson)
    }

    /// Takes new knowledge about the voice, with or without lessons in it, and
    /// returns the old one.
    pub(crate) fn learned(&mut self, voice: Box<Voice>, lessons: bool) -> Box<Voice> {
        self.judge.set_taught(lessons);
        self.follower.set_voice(voice)
    }
}

/// From 16 for the most tolerant lock to 4 for the strictest.
fn margin(strictness: f32) -> f32 {
    (4.0 - 2.0 * strictness).exp2()
}
