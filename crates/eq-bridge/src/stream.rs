//! Real-time side of the bridge, independent of the plugin interface.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::protocol::{Section, Sender};

/// Time the app has to return a block, in blocks of the audio engine.
const DELAY_BLOCKS: usize = 2;
const FADE_SECONDS: f32 = 0.008;
/// Longest time between two instances that get the same block. The clock moves in
/// steps of up to 16 ms, and one may fall between the two.
const SAME_BLOCK_MS: u64 = 16;

fn is_silent(audio: &[f32]) -> bool {
    audio.iter().all(|x| *x == 0.0)
}

/// One microphone stream.
///
/// Equalizer APO replaces all plugin instances whenever its configuration
/// changes and briefly runs both generations in parallel on the same input.
/// They share a stream, so that the network keeps its state and no unprocessed
/// audio slips through.
pub struct Stream {
    sender: Option<Sender>,
    sample_rate: u32,
    delay: usize,
    /// Share of the processed and the original signal in the output.
    processed: f32,
    original: f32,
    last_caller: usize,
    last_time: u64,
    last_input: Vec<f32>,
    last_output: Vec<f32>,
    scratch: Vec<f32>,
}

impl Stream {
    fn new(sample_rate: u32, block: usize) -> Self {
        Self {
            sender: None,
            sample_rate,
            delay: 0,
            processed: 0.0,
            original: 0.0,
            last_caller: 0,
            last_time: 0,
            last_input: Vec::with_capacity(block),
            last_output: Vec::with_capacity(block),
            scratch: Vec::with_capacity(block),
        }
    }

    /// Whether `input` is the block that another instance just delivered.
    fn repeats(&self, input: &[f32], now: u64) -> bool {
        now.saturating_sub(self.last_time) <= SAME_BLOCK_MS && self.last_input == input
    }

    fn process(&mut self, caller: usize, section: &Section, now: u64, audio: &mut [f32]) {
        if caller != self.last_caller && self.repeats(audio, now) {
            audio.copy_from_slice(&self.last_output);
            return;
        }
        self.last_caller = caller;
        self.last_time = now;
        self.last_input.clear();
        self.last_input.extend_from_slice(audio);

        self.sender.take_if(|sender| !sender.owns(section));
        if self.sender.is_none() {
            self.sender = Sender::claim(section, self.sample_rate, now);
            let app = section.app_alive(now);
            self.original = if app { 0.0 } else { 1.0 };
            self.processed = 0.0;
        }
        // Without a free slot the microphone stays unprocessed.
        let Some(sender) = &mut self.sender else {
            self.last_output.clone_from(&self.last_input);
            return;
        };
        self.delay = self.delay.max(audio.len() * DELAY_BLOCKS);
        let delay = self.delay as u64;
        sender.send(section, audio, now);

        self.scratch.resize(audio.len(), 0.0);
        let ready = sender.processed(section, delay, &mut self.scratch);
        let alive = section.app_alive(now);
        sender.original(section, delay, audio);
        // While the app is merely late, silence is better than a noise burst.
        let processed_goal = if alive && ready { 1.0 } else { 0.0 };
        let original_goal = if alive { 0.0 } else { 1.0 };
        if !ready {
            // Nothing to fade out from.
            self.processed = 0.0;
            self.scratch.fill(0.0);
        }
        let step = 1.0 / (FADE_SECONDS * self.sample_rate as f32);
        for (x, wet) in audio.iter_mut().zip(&self.scratch) {
            self.processed += (processed_goal - self.processed).clamp(-step, step);
            self.original += (original_goal - self.original).clamp(-step, step);
            // The other side is not trusted to deliver numbers.
            let wet = if wet.is_finite() { *wet } else { 0.0 };
            *x = *x * self.original + wet * self.processed;
        }
        self.last_output.clear();
        self.last_output.extend_from_slice(audio);
    }

    fn close(&mut self, section: &Section) {
        if let Some(sender) = self.sender.take() {
            sender.release(section);
        }
    }
}

type Shared = Arc<Mutex<Stream>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// All streams of this process.
pub struct Registry(Mutex<Vec<Shared>>);

impl Registry {
    pub const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// The stream that `input` belongs to, or a new one.
    fn join(&self, input: &[f32], sample_rate: u32, now: u64) -> Option<Shared> {
        let mut streams = lock(&self.0);
        let mut same = streams.iter().filter(|s| {
            let s = lock(s);
            s.sample_rate == sample_rate && s.repeats(input, now)
        });
        let first = same.next();
        if is_silent(input) {
            // Digital silence only identifies a stream if no other one is silent.
            return first.filter(|_| same.next().is_none()).cloned();
        }
        if let Some(stream) = first {
            return Some(stream.clone());
        }
        let stream = Arc::new(Mutex::new(Stream::new(sample_rate, input.len())));
        streams.push(stream.clone());
        Some(stream)
    }

    fn leave(&self, section: &Section, stream: Shared) {
        let mut streams = lock(&self.0);
        streams.retain(|s| !Arc::ptr_eq(s, &stream));
        // Another generation may still use it: then keep it registered.
        if Arc::strong_count(&stream) > 1 {
            streams.push(stream);
        } else {
            lock(&stream).close(section);
        }
    }
}

/// One plugin instance.
pub struct Tap {
    id: usize,
    stream: Option<Shared>,
}

impl Tap {
    pub fn new(id: usize) -> Self {
        Self { id, stream: None }
    }

    /// Replaces a block of mono audio with the processed signal.
    pub fn process(
        &mut self,
        registry: &Registry,
        section: &Section,
        sample_rate: u32,
        now: u64,
        audio: &mut [f32],
    ) {
        if self.stream.is_none() {
            self.stream = registry.join(audio, sample_rate, now);
        }
        if let Some(stream) = &self.stream {
            lock(stream).process(self.id, section, now, audio);
        }
    }

    pub fn close(&mut self, registry: &Registry, section: &Section) {
        if let Some(stream) = self.stream.take() {
            registry.leave(section, stream);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Receiver;

    const BLOCK: usize = 480;

    /// Simulates the audio engine and an app that negates the signal.
    struct Rig {
        registry: Registry,
        section: Box<Section>,
        receiver: Option<Receiver>,
        app: bool,
        /// The microphone is switched off.
        muted: bool,
        now: u64,
        n: usize,
    }

    impl Rig {
        fn new(app: bool) -> Self {
            Self {
                registry: Registry::new(),
                section: Section::boxed(),
                receiver: None,
                app,
                muted: false,
                now: 1000,
                n: 0,
            }
        }

        fn sample(n: usize) -> f32 {
            (n as f32 * 0.05).sin() * 0.5
        }

        /// Runs one block through all taps, returning their outputs.
        fn block(&mut self, taps: &mut [&mut Tap]) -> Vec<Vec<f32>> {
            let mut input: Vec<f32> = (self.n..self.n + BLOCK).map(Self::sample).collect();
            if self.muted {
                input.fill(0.0);
            }
            self.n += BLOCK;
            self.now += 10;
            if self.app {
                self.section.beat_app(self.now);
            }
            let outputs = taps
                .iter_mut()
                .map(|tap| {
                    let mut audio = input.clone();
                    tap.process(&self.registry, &self.section, 48_000, self.now, &mut audio);
                    audio
                })
                .collect();
            if self.app {
                if self.receiver.is_none() {
                    self.receiver = Receiver::open(&self.section, 0, self.now);
                }
                if let Some(rx) = &mut self.receiver {
                    let mut audio = Vec::new();
                    rx.receive(&self.section, &mut audio);
                    audio.iter_mut().for_each(|x| *x = -*x);
                    rx.send_back(&self.section, &audio);
                }
            }
            outputs
        }

        /// The delayed input, multiplied by `gain`.
        fn assert_output(&self, output: &[f32], gain: f32) {
            for (i, x) in output.iter().enumerate() {
                let n = self.n - BLOCK + i - BLOCK * DELAY_BLOCKS;
                assert!((x - Self::sample(n) * gain).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn passes_through_without_the_app() {
        let mut rig = Rig::new(false);
        let mut tap = Tap::new(1);
        for i in 0..20 {
            let out = rig.block(&mut [&mut tap]);
            if i > 3 {
                rig.assert_output(&out[0], 1.0);
            }
        }
    }

    #[test]
    fn switches_when_the_app_comes_and_goes() {
        let mut rig = Rig::new(false);
        let mut tap = Tap::new(1);
        for step in 0..3 {
            rig.app = step == 1;
            let mut out = Vec::new();
            for _ in 0..80 {
                out = rig.block(&mut [&mut tap]);
            }
            rig.assert_output(&out[0], if rig.app { -1.0 } else { 1.0 });
        }
    }

    #[test]
    fn never_leaks_the_original_while_the_app_is_late() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        for i in 0..60 {
            // The app stays alive but skips work in between.
            let receiver = (i % 7 == 3).then(|| rig.receiver.take()).flatten();
            let out = rig.block(&mut [&mut tap]);
            if receiver.is_some() {
                rig.receiver = receiver;
            }
            for (i, x) in out[0].iter().enumerate() {
                let n = (rig.n - BLOCK + i).checked_sub(BLOCK * DELAY_BLOCKS);
                let original = n.map_or(0.0, Rig::sample);
                assert!(x * original <= 1e-6, "same sign as the original");
            }
        }
    }

    #[test]
    fn a_new_generation_continues_the_stream() {
        let mut rig = Rig::new(true);
        let (mut old, mut new) = (Tap::new(1), Tap::new(2));
        for _ in 0..20 {
            rig.block(&mut [&mut old]);
        }
        for _ in 0..3 {
            let out = rig.block(&mut [&mut old, &mut new]);
            assert_eq!(out[0], out[1]);
            rig.assert_output(&out[1], -1.0);
        }
        old.close(&rig.registry, &rig.section);
        for _ in 0..5 {
            let out = rig.block(&mut [&mut new]);
            rig.assert_output(&out[0], -1.0);
        }
        new.close(&rig.registry, &rig.section);
        assert!(lock(&rig.registry.0).is_empty());
        assert!(Receiver::open(&rig.section, 0, rig.now).is_none());
    }

    #[test]
    fn a_new_generation_continues_a_silent_stream() {
        let mut rig = Rig::new(true);
        let (mut old, mut new) = (Tap::new(1), Tap::new(2));
        for _ in 0..20 {
            rig.block(&mut [&mut old]);
        }
        rig.muted = true;
        rig.block(&mut [&mut old]);
        rig.block(&mut [&mut old, &mut new]);
        old.close(&rig.registry, &rig.section);
        rig.block(&mut [&mut new]);
        rig.muted = false;
        for i in 0..5 {
            let out = rig.block(&mut [&mut new]);
            if i >= DELAY_BLOCKS {
                rig.assert_output(&out[0], -1.0);
            }
        }
        assert_eq!(lock(&rig.registry.0).len(), 1);
    }

    #[test]
    fn silence_does_not_join_different_microphones() {
        let registry = Registry::new();
        let section = Section::boxed();
        let mut taps = [Tap::new(1), Tap::new(2)];
        for (i, tap) in taps.iter_mut().enumerate() {
            let mut audio = [i as f32 + 1.0; BLOCK];
            tap.process(&registry, &section, 48_000, 1000, &mut audio);
            tap.process(&registry, &section, 48_000, 1010, &mut [0.0; BLOCK]);
        }
        let mut new = Tap::new(3);
        new.process(&registry, &section, 48_000, 1010, &mut [0.0; BLOCK]);
        assert!(new.stream.is_none());
    }

    #[test]
    fn a_tick_between_two_generations_does_not_part_them() {
        let registry = Registry::new();
        let section = Section::boxed();
        let (mut old, mut new) = (Tap::new(1), Tap::new(2));
        old.process(&registry, &section, 48_000, 1000, &mut [0.5; BLOCK]);
        new.process(&registry, &section, 48_000, 1016, &mut [0.5; BLOCK]);
        assert_eq!(lock(&registry.0).len(), 1);
    }

    #[test]
    fn invalid_numbers_from_the_app_are_dropped() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        for i in 0..200 {
            if let (true, Some(rx)) = (i == 20, &mut rig.receiver) {
                // One bad block, then the app is gone.
                rx.send_back(&rig.section, &[f32::NAN; BLOCK]);
                rig.receiver = None;
                rig.app = false;
            }
            let out = rig.block(&mut [&mut tap]);
            assert!(out[0].iter().all(|x| x.is_finite()));
        }
    }

    #[test]
    fn a_paused_stream_gets_a_new_slot() {
        let mut rig = Rig::new(false);
        let mut paused = Tap::new(1);
        rig.block(&mut [&mut paused]);
        rig.now += 10_000;
        let other = Sender::claim(&rig.section, 48_000, rig.now).unwrap();
        rig.block(&mut [&mut paused]);
        assert!(other.owns(&rig.section));
        let stream = paused.stream.as_ref().unwrap();
        assert!(lock(stream).sender.as_ref().unwrap().owns(&rig.section));
    }

    #[test]
    fn passes_through_when_all_slots_are_taken() {
        let mut rig = Rig::new(false);
        let _others: Vec<_> = (0..crate::protocol::SLOTS)
            .map(|_| Sender::claim(&rig.section, 48_000, rig.now))
            .collect();
        let (mut old, mut new) = (Tap::new(1), Tap::new(2));
        rig.block(&mut [&mut old]);
        let out = rig.block(&mut [&mut old, &mut new]);
        assert_eq!(out[0], out[1]);
        assert_eq!(out[0][5], Rig::sample(BLOCK + 5));
    }
}
