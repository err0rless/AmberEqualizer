//! Real-time side of the bridge, independent of the plugin interface.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::protocol::{Section, Sender, TIMEOUT_MS};

/// The app is woken for every block, but its filter works in steps of 10 ms and needs
/// a few milliseconds for each. So it gets at least this part of a second.
const SHORTEST_WAIT: u32 = 100;
/// If more time would have saved sound twice within this time, the app gets it.
const PATIENCE_MS: u64 = 60_000;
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
    /// Time the app has to return a block, in samples.
    delay: usize,
    /// It gets twice as much as usual.
    extended: bool,
    /// Whether the app has delivered since the stream started or went on.
    delivers: bool,
    gap: Gap,
    /// When more time would last have helped.
    last_miss: Option<u64>,
    /// Share of the processed and the original signal in the output.
    processed: f32,
    original: f32,
    last_caller: usize,
    last_time: u64,
    last_input: Vec<f32>,
    last_output: Vec<f32>,
    /// The last processed block, or its echo while the app is late.
    wet: Vec<f32>,
}

/// Whether the app is late.
#[derive(Clone, Copy, PartialEq)]
enum Gap {
    No,
    /// So far by less than the time it could still get. Holds the samples since the
    /// gap started or was last counted as a miss.
    Short(usize),
    /// It hangs or starts again. More time would not help.
    Long,
}

impl Stream {
    fn new(sample_rate: u32, block: usize) -> Self {
        Self {
            sender: None,
            sample_rate,
            delay: 0,
            extended: false,
            delivers: false,
            gap: Gap::No,
            last_miss: None,
            processed: 0.0,
            original: 0.0,
            last_caller: 0,
            last_time: 0,
            last_input: Vec::with_capacity(block),
            last_output: Vec::with_capacity(block),
            wet: Vec::with_capacity(block),
        }
    }

    /// Whether `input` is the block that another instance just delivered.
    fn repeats(&self, input: &[f32], now: u64) -> bool {
        now.saturating_sub(self.last_time) <= SAME_BLOCK_MS && self.last_input == input
    }

    /// The usual time for the app, in whole blocks. One is enough if it is not short.
    fn wait(&self, block: usize) -> usize {
        let shortest = self.sample_rate.div_ceil(SHORTEST_WAIT) as usize;
        shortest.div_ceil(block) * block
    }

    /// Waits at least as long as the app needs. Never goes back: that would skip
    /// sound.
    fn extend_delay(&mut self, block: usize) {
        let times = if self.extended { 2 } else { 1 };
        self.delay = self.delay.max(self.wait(block) * times);
    }

    /// The app has to deliver first before it can be late.
    fn expect_nothing(&mut self) {
        self.delivers = false;
        self.gap = Gap::No;
    }

    /// Keeps count of the gaps after a block of this length. `arrived` tells whether
    /// the app would be in time with twice the usual wait. Returns true if it gets
    /// that from now on.
    fn is_too_slow(
        &mut self,
        section: &Section,
        block: usize,
        ready: bool,
        arrived: bool,
        now: u64,
    ) -> bool {
        self.delivers |= ready;
        if !self.delivers {
            return false;
        }
        let wait = self.wait(block);
        let mut missed = false;
        self.gap = match self.gap {
            before if ready => {
                missed = matches!(before, Gap::Short(_));
                Gap::No
            }
            Gap::No => {
                section.count_gap();
                Gap::Short(0)
            }
            // Being late all the time counts again and again.
            Gap::Short(since) if arrived => {
                missed = since + block >= wait;
                Gap::Short(if missed { 0 } else { since + block })
            }
            _ => Gap::Long,
        };
        if !missed || self.extended {
            return false;
        }
        let last = self.last_miss.replace(now);
        self.extended = last.is_some_and(|last| now.saturating_sub(last) < PATIENCE_MS);
        self.extended
    }

    fn process(&mut self, caller: usize, section: &Section, now: u64, audio: &mut [f32]) {
        if caller != self.last_caller && self.repeats(audio, now) {
            audio.copy_from_slice(&self.last_output);
            return;
        }
        if now.saturating_sub(self.last_time) >= TIMEOUT_MS {
            // The stream was paused and the app has given it up. A new slot also
            // keeps the sound from before the pause away.
            self.close(section);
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
            self.expect_nothing();
        }
        // Without a free slot the microphone stays unprocessed.
        let Some(mut sender) = self.sender else {
            self.last_output.clone_from(&self.last_input);
            return;
        };
        self.extend_delay(audio.len());
        sender.send(section, audio, now);
        self.sender = Some(sender);

        self.wet.resize(audio.len(), 0.0);
        let mut ready = sender.processed(section, self.delay as u64, &mut self.wet);
        let longer = self.delay + self.wait(audio.len());
        let arrived = sender.is_ready(section, longer as u64);
        let alive = section.app_alive(now);
        if !alive {
            self.expect_nothing();
        } else if self.is_too_slow(section, audio.len(), ready, arrived, now) {
            self.extend_delay(audio.len());
            ready = sender.processed(section, self.delay as u64, &mut self.wet);
            if ready {
                self.gap = Gap::No;
            }
        }
        sender.announce_delay(section, self.delay as u64);
        sender.original(section, self.delay as u64, audio);
        // While the app is merely late, silence is better than a noise burst.
        let processed_goal = if alive && ready { 1.0 } else { 0.0 };
        let original_goal = if alive { 0.0 } else { 1.0 };
        if !ready {
            // Backwards, the last block goes on without a click while it fades.
            self.wet.reverse();
        }
        let step = 1.0 / (FADE_SECONDS * self.sample_rate as f32);
        for (x, wet) in audio.iter_mut().zip(&self.wet) {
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
        if audio.is_empty() {
            return;
        }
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
        /// The app needs until after the next block.
        slow: bool,
        /// The app returns all but the last block.
        behind: bool,
        backlog: Vec<f32>,
        /// What the app does to the signal.
        volume: f32,
        /// Blocks between input and output.
        delay: usize,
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
                slow: false,
                behind: false,
                backlog: Vec::new(),
                volume: -1.0,
                delay: 1,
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
                if let (false, Some(rx)) = (self.slow, &mut self.receiver) {
                    rx.receive(&self.section, &mut self.backlog);
                    let kept = if self.behind { BLOCK } else { 0 };
                    let done = self.backlog.len().saturating_sub(kept);
                    let mut audio: Vec<f32> = self.backlog.drain(..done).collect();
                    audio.iter_mut().for_each(|x| *x *= self.volume);
                    rx.send_back(&self.section, &audio);
                }
            }
            outputs
        }

        /// The delayed input, multiplied by `gain`.
        fn assert_output(&self, output: &[f32], gain: f32) {
            for (i, x) in output.iter().enumerate() {
                let n = self.n - BLOCK + i - BLOCK * self.delay;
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
            // The app removes everything, but it is late in between.
            rig.slow = i % 7 == 3;
            rig.volume = 0.0;
            let out = rig.block(&mut [&mut tap]);
            assert!(out[0].iter().all(|x| *x == 0.0));
        }
        assert!(rig.section.gaps() > 0);
    }

    /// Runs `blocks` blocks, of which the app is late for those in `late`.
    fn run(rig: &mut Rig, tap: &mut Tap, blocks: usize, late: &[usize]) -> Vec<f32> {
        let mut output = Vec::new();
        for i in 0..blocks {
            rig.slow = late.contains(&i);
            output.extend(rig.block(&mut [&mut *tap]).remove(0));
        }
        output
    }

    #[test]
    fn a_gap_is_counted_and_does_not_click() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        let output = run(&mut rig, &mut tap, 40, &[20, 21, 22]);
        assert_eq!(rig.section.gaps(), 1);
        let step = |x: &[f32]| (x[1] - x[0]).abs();
        // The sine itself moves by up to 0.025.
        let start = 5 * BLOCK;
        assert!(output[start..].windows(2).map(step).fold(0.0, f32::max) < 0.03);
        assert!(output[22 * BLOCK..23 * BLOCK].iter().all(|x| *x == 0.0));
        rig.assert_output(&output[output.len() - BLOCK..], -1.0);
    }

    #[test]
    fn an_app_that_is_often_late_gets_more_time() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        // Now and then is not often.
        run(&mut rig, &mut tap, 40, &[20]);
        run(&mut rig, &mut tap, 7000, &[6500]);
        let output = run(&mut rig, &mut tap, 10, &[]);
        rig.assert_output(&output[9 * BLOCK..], -1.0);
        let output = run(&mut rig, &mut tap, 40, &[20]);
        assert_eq!(rig.section.gaps(), 3);
        rig.delay = 2;
        rig.assert_output(&output[39 * BLOCK..], -1.0);
        // From now on it may be late by a block.
        let late: Vec<_> = (0..40).step_by(3).collect();
        let output = run(&mut rig, &mut tap, 40, &late);
        assert_eq!(rig.section.gaps(), 3);
        rig.assert_output(&output[39 * BLOCK..], -1.0);
        assert_eq!(rig.receiver.unwrap().delay(&rig.section), 0.02);
    }

    #[test]
    fn an_app_that_stays_a_little_behind_gets_more_time() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        run(&mut rig, &mut tap, 20, &[]);
        rig.behind = true;
        let output = run(&mut rig, &mut tap, 20, &[]);
        assert_eq!(rig.section.gaps(), 1);
        rig.delay = 2;
        rig.assert_output(&output[19 * BLOCK..], -1.0);
        // The first late block and the two that prove it.
        let silent = |x: &&[f32]| x.iter().all(|x| *x == 0.0);
        assert!(output.chunks(BLOCK).filter(silent).count() <= 1);
        assert!(output[5 * BLOCK..].chunks(BLOCK).all(|x| !silent(&x)));
    }

    #[test]
    fn going_on_after_a_pause_is_no_gap() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        run(&mut rig, &mut tap, 20, &[]);
        // The app has to load its filter again.
        rig.now += 2_000;
        rig.receiver = None;
        let output = run(&mut rig, &mut tap, 20, &[0, 1, 2, 3, 4, 5]);
        assert_eq!(rig.section.gaps(), 0);
        assert!(output[..BLOCK].iter().all(|x| *x == 0.0), "old sound");
        rig.assert_output(&output[19 * BLOCK..], -1.0);
    }

    #[test]
    fn hanging_or_restarting_does_not_earn_more_time() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        for _ in 0..5 {
            run(&mut rig, &mut tap, 30, &[10, 11, 12, 13]);
        }
        let output = run(&mut rig, &mut tap, 10, &[]);
        rig.assert_output(&output[9 * BLOCK..], -1.0);
        assert_eq!(rig.section.gaps(), 5);
    }

    #[test]
    fn a_new_slot_starts_without_a_gap() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        run(&mut rig, &mut tap, 20, &[18]);
        assert_eq!(rig.section.gaps(), 1);
        // Another stream takes the slot while this one pauses.
        rig.now += 10_000;
        Sender::claim(&rig.section, 48_000, rig.now).unwrap();
        run(&mut rig, &mut tap, 20, &[]);
        assert_eq!(rig.section.gaps(), 1);
    }

    #[test]
    fn the_app_gets_at_least_10_ms() {
        let registry = Registry::new();
        let section = Section::boxed();
        let mut tap = Tap::new(1);
        for (rate, block, delay) in [
            (48_000, 128, 512),
            (48_000, 240, 480),
            (48_000, 480, 480),
            (44_100, 441, 441),
            (48_000, 1024, 1024),
            (96_000, 480, 960),
        ] {
            tap.process(&registry, &section, rate, 1000, &mut vec![0.5; block]);
            let stream = tap.stream.take().unwrap();
            assert_eq!(lock(&stream).delay, delay);
            registry.leave(&section, stream);
        }
    }

    /// Lets an app return blocks of 128 samples, except those in `late`. Returns the
    /// gaps and the delay at the end.
    fn short_blocks(late: impl Fn(usize) -> bool) -> (u64, usize) {
        const SHORT: usize = 128;
        let (registry, section) = (Registry::new(), Section::boxed());
        let mut tap = Tap::new(1);
        let mut receiver = None;
        let mut backlog = Vec::new();
        for i in 0..1000 {
            let now = 1000 + (i * SHORT / 48) as u64;
            section.beat_app(now);
            tap.process(&registry, &section, 48_000, now, &mut [0.5; SHORT]);
            let receiver =
                receiver.get_or_insert_with(|| Receiver::open(&section, 0, now).unwrap());
            receiver.receive(&section, &mut backlog);
            if !late(i) {
                receiver.send_back(&section, &backlog);
                backlog.clear();
            }
        }
        let delay = lock(tap.stream.as_ref().unwrap()).delay;
        (section.gaps(), delay)
    }

    #[test]
    fn short_blocks_get_more_time_too() {
        // 13 ms where 10.7 are allowed.
        assert_eq!(short_blocks(|i| (500..505).contains(&i)), (1, 512));
        assert_eq!(short_blocks(|i| i > 100 && i % 20 < 5), (2, 1024));
        // More time does not help an app that hangs.
        assert_eq!(short_blocks(|i| i > 100 && i % 200 < 50), (4, 512));
    }

    #[test]
    fn a_block_without_sound_changes_nothing() {
        let mut rig = Rig::new(true);
        let mut tap = Tap::new(1);
        run(&mut rig, &mut tap, 20, &[]);
        tap.process(&rig.registry, &rig.section, 48_000, rig.now, &mut []);
        let output = run(&mut rig, &mut tap, 2, &[]);
        rig.assert_output(&output[BLOCK..], -1.0);
        assert_eq!(rig.section.gaps(), 0);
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
            if i >= rig.delay {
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
