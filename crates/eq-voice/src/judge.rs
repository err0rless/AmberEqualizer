//! Second opinion on who is speaking.
//!
//! The extractor decides within milliseconds, but some voices fool it for as long
//! as they talk, and it may take the user for somebody else when they shout. A
//! speaker network is far more reliable once it has heard a second of speech. The
//! judge cuts the signal into phrases of one speaker, has them compared with the
//! voice print, and overrules the extractor for the rest of a phrase.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::{NARROW_FRAME as FRAME, encoder::Encoder, level::decibels, speaker::Fingerprint};

/// The longest speech that is compared, in frames.
const WINDOW: usize = 200;
/// A pause of this many frames ends a phrase.
const PAUSE: usize = 30;
/// Frames of speech before the first comparison, and between two of them before
/// and after the user has been recognised.
const FIRST: usize = 40;
const AGAIN: usize = 20;
const RELAXED: usize = 60;

/// Samples that the extractor learns from: the most and what is enough for a
/// start. Speech has to be this similar to become a part of it.
const LESSON: usize = Encoder::SAMPLES;
const START: usize = LESSON / 2;
const CERTAIN: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// There has not been enough speech yet.
    Pending,
    Unknown,
    User,
    Other,
}

pub(crate) struct Judge {
    user: Fingerprint,
    /// Moves the limits.
    strictness: f32,
    /// Usual level of the user in dB, once it is known.
    usual: Option<f32>,
    /// Loudest recent speech.
    peak: f32,
    /// Smoothed power of the speech and of what the extractor keeps of it.
    speech: f32,
    kept: f32,
    /// Whether the extractor lets the current phrase pass.
    open: bool,
    /// Frames for which the extractor has disagreed with `open`.
    against: usize,
    silence: usize,
    phrase: Phrase,
    /// Memory for the next question, missing while one is being answered.
    spare: Option<Vec<f32>>,
    /// Speech of the user from this session that the extractor should learn, and
    /// whether it already knows some.
    lesson: Vec<f32>,
    taught: bool,
    /// Memory for the next lesson, missing while one is being learned.
    spare_lesson: Option<Vec<f32>>,
}

/// Power of a frame in the voice band.
#[derive(Clone, Copy, Default)]
pub(crate) struct Power {
    /// Of the microphone.
    pub(crate) noisy: f32,
    /// Of the denoised signal.
    pub(crate) speech: f32,
    /// Of the part that the extractor takes for the user.
    pub(crate) kept: f32,
}

struct Phrase {
    /// Unique, so that late answers cannot be mistaken.
    id: u32,
    /// The end of what was said.
    speech: Vec<f32>,
    /// Sum of about the same time.
    power: Power,
    /// Frames of speech so far, and at which number to ask next.
    length: usize,
    next: usize,
    /// How many of them have become part of a lesson.
    learned: usize,
    verdict: Verdict,
}

/// Speech that should be turned into a `Fingerprint`.
pub(crate) struct Question {
    pub(crate) speech: Vec<f32>,
    phrase: u32,
    length: usize,
}

impl Phrase {
    fn new(mut speech: Vec<f32>) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        speech.clear();
        Self {
            id: NEXT.fetch_add(1, Relaxed),
            speech,
            power: Power::default(),
            length: 0,
            next: FIRST,
            learned: 0,
            verdict: Verdict::Pending,
        }
    }
}

impl Judge {
    pub(crate) fn new(user: Fingerprint) -> Self {
        let buffer = || Vec::with_capacity(WINDOW * FRAME);
        let lesson = || Vec::with_capacity(LESSON + WINDOW * FRAME);
        Self {
            user,
            strictness: 0.5,
            usual: None,
            peak: 0.0,
            speech: 0.0,
            kept: 0.0,
            open: true,
            against: 0,
            silence: PAUSE,
            phrase: Phrase::new(buffer()),
            spare: Some(buffer()),
            lesson: lesson(),
            taught: false,
            spare_lesson: Some(lesson()),
        }
    }

    pub(crate) fn set_strictness(&mut self, strictness: f32) {
        self.strictness = strictness;
    }

    /// Whether the extractor alone would let the current speech pass.
    pub(crate) fn open(&self) -> bool {
        self.open
    }

    pub(crate) fn verdict(&self) -> Verdict {
        self.phrase.verdict
    }

    pub(crate) fn speaking(&self) -> bool {
        self.silence < PAUSE / 2
    }

    /// Takes a frame of the denoised signal and what the extractor keeps of it.
    pub(crate) fn hear(&mut self, power: Power, speech: &[f32], kept: &[f32]) {
        const QUIET: f32 = 1e-6;
        const RANGE: f32 = 1e-3;
        const SMOOTH: f32 = 0.1;
        self.peak = (self.peak * 0.9995).max(power.speech);
        if power.speech < QUIET.max(self.peak * RANGE) {
            self.silence = self.silence.saturating_add(1);
            return;
        }
        if self.silence >= PAUSE {
            (self.speech, self.kept) = (0.0, 0.0);
            self.begin(power.kept > 0.15 * power.speech);
        }
        self.silence = 0;
        self.speech += SMOOTH * (power.speech - self.speech);
        self.kept += SMOOTH * (power.kept - self.kept);
        // Changes its mind at 10 dB below the input and at 6 dB.
        let open = self.kept > self.speech * if self.open { 0.1 } else { 0.25 };
        self.against = if open == self.open {
            0
        } else {
            self.against + 1
        };
        if self.against == 10 {
            self.begin(open);
        }
        let source = if self.open { kept } else { speech };
        self.phrase.extend(power, source);
    }

    /// The speech to compare next, if it is time for that.
    pub(crate) fn question(&mut self) -> Option<Question> {
        let phrase = &mut self.phrase;
        if phrase.length < phrase.next {
            return None;
        }
        let mut speech = self.spare.take()?;
        phrase.next = phrase.length + AGAIN;
        speech.clear();
        speech.extend_from_slice(&phrase.speech);
        Some(Question {
            speech,
            phrase: phrase.id,
            length: phrase.length,
        })
    }

    /// Returns memory that is left over: after a question of another judge there is
    /// more than one spare.
    pub(crate) fn answer(&mut self, question: Question, voice: &Fingerprint) -> Option<Vec<f32>> {
        let Question {
            speech,
            phrase,
            length,
        } = question;
        let level = level(&speech);
        let similarity = voice.similarity(&self.user);
        let current = phrase == self.phrase.id;
        // Later only what the extractor did not recognise is worth a lesson.
        let useful = !self.taught || !self.open;
        if current && useful && similarity > CERTAIN && self.lesson.len() < LESSON {
            let new = speech.len().min((length - self.phrase.learned) * FRAME);
            self.lesson.extend_from_slice(&speech[speech.len() - new..]);
            self.phrase.learned = length;
        }
        let unused = self.spare.replace(speech);
        if !current {
            return unused;
        }
        // Who shouts sounds different, but is also louder than usual.
        let louder = self.usual.map_or(0.0, |usual| level - usual);
        let shift = (self.strictness - 0.5) * 0.2 - ((louder - 3.0) * 0.02).clamp(0.0, 0.15)
            + ((-8.0 - louder) * 0.01).clamp(0.0, 0.1);
        self.phrase.verdict = self.weigh(similarity - shift, length);
        if self.open && similarity > CERTAIN && length >= WINDOW / 2 {
            self.usual = Some(self.usual.map_or(level, |x| x + 0.3 * (level - x)));
            self.phrase.next = self.phrase.next.max(length + RELAXED);
        }
        unused
    }

    /// Decides whose voice it is. The numbers come from replaying the decisions
    /// for some 7000 pieces of speech with known speakers.
    fn weigh(&self, similarity: f32, length: usize) -> Verdict {
        let Phrase { power, verdict, .. } = &self.phrase;
        // More speech makes the user more similar to the voice print and everybody
        // else less.
        let more = (length.clamp(FIRST, WINDOW) as f32 / 100.0).log2();
        let user = 0.38 + 0.04 * more;
        if self.open {
            // Noise makes every voice less similar.
            let clear = (power.speech_db().clamp(-5.0, 25.0) - 10.0) / 10.0;
            let stay = if *verdict == Verdict::Other {
                0.06
            } else {
                0.0
            };
            match similarity {
                x if x < 0.14 + 0.16 * more + 0.06 * clear + stay => Verdict::Other,
                x if x > user => Verdict::User,
                _ => Verdict::Unknown,
            }
        } else {
            // The extractor nearly silences strangers. When it fails to recognise
            // the user it keeps more of the voice.
            let kept = (power.kept_db().clamp(-45.0, 0.0) + 30.0) / 10.0;
            let stay = if *verdict == Verdict::User { 0.1 } else { 0.0 };
            match similarity + 0.1 * kept + stay {
                x if x > user => Verdict::User,
                _ => Verdict::Unknown,
            }
        }
    }

    /// Speech that is almost certainly the user's, as soon as there is enough.
    pub(crate) fn lesson(&mut self) -> Option<Vec<f32>> {
        let enough = if self.taught { LESSON } else { START };
        if self.lesson.len() < enough {
            return None;
        }
        let mut lesson = std::mem::replace(&mut self.lesson, self.spare_lesson.take()?);
        lesson.drain(..lesson.len().saturating_sub(LESSON));
        Some(lesson)
    }

    /// Takes the memory of a lesson that is over. Returns what is left over.
    pub(crate) fn take_back(&mut self, mut lesson: Vec<f32>) -> Option<Vec<f32>> {
        lesson.clear();
        self.spare_lesson.replace(lesson)
    }

    #[cfg(test)]
    pub(crate) fn is_asking(&self) -> bool {
        self.spare.is_none()
    }

    #[cfg(test)]
    pub(crate) fn is_teaching(&self) -> bool {
        self.spare_lesson.is_none()
    }

    /// Whether the extractor knows any lesson now.
    pub(crate) fn set_taught(&mut self, taught: bool) {
        self.taught = taught;
    }

    fn begin(&mut self, open: bool) {
        // If the extractor did not recognise the user before a short pause and
        // still does not, it is most likely the same person.
        const SHORT: usize = 150;
        let failed = self.phrase.verdict == Verdict::User && !self.open;
        let same = failed && !open && self.silence < SHORT;
        self.open = open;
        self.against = 0;
        self.phrase = Phrase::new(std::mem::take(&mut self.phrase.speech));
        if same {
            self.phrase.verdict = Verdict::User;
        }
    }
}

impl Phrase {
    fn extend(&mut self, power: Power, speech: &[f32]) {
        const FADE: f32 = 1.0 - 1.0 / WINDOW as f32;
        let sum = &mut self.power;
        for (sum, x) in [
            (&mut sum.noisy, power.noisy),
            (&mut sum.speech, power.speech),
            (&mut sum.kept, power.kept),
        ] {
            *sum = *sum * FADE + x;
        }
        let surplus = (self.speech.len() + FRAME).saturating_sub(WINDOW * FRAME);
        self.speech.drain(..surplus);
        self.speech.extend_from_slice(speech);
        self.length += 1;
    }
}

impl Power {
    /// Level of the speech compared to the noise that was removed.
    fn speech_db(&self) -> f32 {
        decibels(self.speech) - decibels((self.noisy - self.speech).max(0.0))
    }

    /// Level of what the extractor keeps compared to all speech.
    fn kept_db(&self) -> f32 {
        decibels(self.kept) - decibels(self.speech)
    }
}

fn level(speech: &[f32]) -> f32 {
    decibels(speech.iter().map(|x| x * x).sum::<f32>() / speech.len() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(n: usize) -> Fingerprint {
        Fingerprint::new(std::array::from_fn(|i| (i == n) as u8 as f32))
    }

    /// Something between two voices.
    fn mixture(similarity: f32) -> Fingerprint {
        let rest = (1.0 - similarity * similarity).sqrt();
        Fingerprint::new(std::array::from_fn(|i| {
            [similarity, rest].get(i).copied().unwrap_or(0.0)
        }))
    }

    fn frame(judge: &mut Judge, level: f32, kept: f32) {
        let power = Power {
            noisy: level * 1.1,
            speech: level,
            kept: level * kept,
        };
        judge.hear(power, &[0.1; FRAME], &[0.1; FRAME]);
    }

    /// Lets somebody speak for a number of frames. The speech is answered with
    /// `like` whenever the judge asks.
    fn speak(judge: &mut Judge, frames: usize, kept: f32, like: &Fingerprint) {
        for _ in 0..frames {
            frame(judge, 0.01, kept);
            if let Some(question) = judge.question() {
                assert!(question.speech.len() >= FIRST * FRAME);
                judge.answer(question, like);
            }
        }
    }

    fn pause(judge: &mut Judge, frames: usize) {
        (0..frames).for_each(|_| frame(judge, 0.0, 0.0));
    }

    #[test]
    fn a_stranger_whom_the_extractor_lets_pass_is_found_out() {
        let mut judge = Judge::new(voice(0));
        speak(&mut judge, FIRST - 1, 1.0, &voice(1));
        assert_eq!((judge.open(), judge.verdict()), (true, Verdict::Pending));
        speak(&mut judge, 1, 1.0, &voice(1));
        assert_eq!((judge.open(), judge.verdict()), (true, Verdict::Unknown));
        speak(&mut judge, AGAIN, 1.0, &voice(1));
        assert_eq!((judge.open(), judge.verdict()), (true, Verdict::Other));
        // The next phrase may come from the user.
        pause(&mut judge, PAUSE);
        speak(&mut judge, 1, 1.0, &voice(0));
        assert_eq!(judge.verdict(), Verdict::Pending);
    }

    #[test]
    fn the_user_is_recognised_when_the_extractor_fails() {
        let mut judge = Judge::new(voice(0));
        speak(&mut judge, 80, 0.01, &voice(0));
        assert_eq!((judge.open(), judge.verdict()), (false, Verdict::User));
        // It stays like this after a short pause but not after a long one.
        pause(&mut judge, PAUSE);
        speak(&mut judge, 1, 0.01, &voice(0));
        assert_eq!((judge.open(), judge.verdict()), (false, Verdict::User));
        pause(&mut judge, 200);
        speak(&mut judge, 1, 0.01, &voice(0));
        assert_eq!((judge.open(), judge.verdict()), (false, Verdict::Pending));
        // Somebody else takes over without a pause.
        speak(&mut judge, 80, 0.01, &voice(0));
        speak(&mut judge, 40, 1.0, &voice(1));
        assert_eq!((judge.open(), judge.verdict()), (true, Verdict::Pending));
    }

    #[test]
    fn what_the_extractor_keeps_counts_as_evidence() {
        for (kept, verdict) in [(0.03, Verdict::User), (0.0001, Verdict::Unknown)] {
            let mut judge = Judge::new(voice(0));
            speak(&mut judge, 100, kept, &mixture(0.3));
            assert_eq!((judge.open(), judge.verdict()), (false, verdict));
        }
    }

    #[test]
    fn strictness_moves_the_limits() {
        for (strictness, verdict) in [
            (0.0, Verdict::User),
            (0.5, Verdict::Unknown),
            (1.0, Verdict::Other),
        ] {
            let mut judge = Judge::new(voice(0));
            judge.set_strictness(strictness);
            speak(&mut judge, WINDOW, 1.0, &mixture(0.36));
            assert_eq!(judge.verdict(), verdict);
        }
    }

    #[test]
    fn late_answers_do_not_count() {
        let mut judge = Judge::new(voice(0));
        (0..FIRST).for_each(|_| frame(&mut judge, 0.01, 1.0));
        let question = judge.question().unwrap();
        pause(&mut judge, PAUSE);
        frame(&mut judge, 0.01, 1.0);
        judge.answer(question, &voice(1));
        assert_eq!(judge.verdict(), Verdict::Pending);
    }

    #[test]
    fn asks_for_one_thing_at_a_time() {
        let mut judge = Judge::new(voice(0));
        let mut open = None;
        for _ in 0..300 {
            frame(&mut judge, 0.01, 1.0);
            if let Some(question) = judge.question() {
                assert!(open.replace(question).is_none());
            }
        }
        judge.answer(open.unwrap(), &voice(0));
        assert!(judge.question().is_some());
    }

    #[test]
    fn the_extractor_gets_lessons_until_it_knows_the_user() {
        let mut judge = Judge::new(voice(0));
        speak(&mut judge, 300, 1.0, &voice(1));
        assert_eq!(judge.lesson(), None);
        pause(&mut judge, PAUSE);
        speak(&mut judge, 200, 1.0, &voice(0));
        let lesson = judge.lesson().unwrap();
        assert!((START..=LESSON).contains(&lesson.len()));
        assert_eq!(judge.lesson(), None);
        assert_eq!(judge.take_back(lesson), None);
        judge.set_taught(true);
        // From now on only what it did not recognise.
        speak(&mut judge, 1000, 1.0, &voice(0));
        assert_eq!(judge.lesson(), None);
        pause(&mut judge, PAUSE);
        speak(&mut judge, 200, 0.0, &voice(0));
        assert_eq!(judge.lesson(), None);
        speak(&mut judge, 200, 0.0, &voice(0));
        assert_eq!(judge.lesson().map(|x| x.len()), Some(LESSON));
    }
}
