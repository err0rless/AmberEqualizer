//! The threads that filter the microphone.

use std::cell::Cell;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use eq_bridge::protocol::{Receiver, SLOTS, Section};
use eq_bridge::shared::{Memory, now};

use super::recording::{explain, record};
use super::{MicStatus, VoiceFilter};
use crate::RATE;
use crate::rates::Rates;
use crate::sync::{Meter, Task, lock};
use crate::wasapi::ProAudio;

const RETRY: Duration = Duration::from_millis(400);

type Samples = Arc<Mutex<Vec<f32>>>;
pub type Factory = Arc<dyn Fn() -> Box<dyn VoiceFilter> + Send + Sync>;

/// Runs the filter on a background thread. Dropping it returns the
/// microphone to its unprocessed state.
pub struct MicEngine {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
pub(super) struct Shared {
    quit: AtomicBool,
    /// A filter crashed. The microphone passes through until the next one is set.
    failed: AtomicBool,
    /// One bit for each slot with a running stream.
    streams: AtomicU32,
    input: Meter,
    output: Meter,
    factory: Mutex<Option<Factory>>,
    /// Receives the unfiltered microphone, if there is a recording.
    tap: Mutex<Option<Samples>>,
    /// See [`MicEngine::last_check`].
    checked: AtomicU64,
    gaps: AtomicU64,
    /// Bits of a `f32`, see [`MicStatus::delay`].
    delay: AtomicU32,
    /// Bumped whenever `factory` changes.
    epoch: AtomicU64,
}

impl MicEngine {
    /// `scope` is "Global" for the real audio engine.
    pub fn start(scope: &'static str) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let thread = thread::Builder::new().name("eq-mic".into()).spawn({
            let shared = shared.clone();
            move || shared.run(scope)
        })?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Sets how filters are created, one per stream. `None` passes the
    /// microphone through.
    pub fn set_filter(&self, factory: Option<Factory>) {
        *lock(&self.shared.factory) = factory;
        self.shared.epoch.fetch_add(1, Relaxed);
    }

    /// Starts recording the unprocessed microphone as mono audio with 48 kHz.
    /// `sink` runs on another thread and ends the recording by returning false.
    pub fn record(
        &self,
        device: String,
        mut sink: impl FnMut(&[f32]) -> bool + Send + 'static,
    ) -> std::io::Result<Task> {
        let shared = self.shared.clone();
        Task::start("eq-record", move |quit| {
            record(&shared, &device, quit, &mut sink).map_err(explain)
        })
    }

    /// Changes while the output named in [`Setup::check`](crate::apo::Setup::check)
    /// plays through Equalizer APO.
    pub fn last_check(&self) -> u64 {
        self.shared.checked.load(Relaxed)
    }

    pub fn status(&self) -> MicStatus {
        MicStatus {
            failed: self.shared.failed.load(Relaxed),
            streams: self.shared.streams.load(Relaxed).count_ones() as usize,
            input_peak: self.shared.input.take(),
            output_peak: self.shared.output.take(),
            gaps: self.shared.gaps.load(Relaxed),
            delay: f32::from_bits(self.shared.delay.load(Relaxed)),
        }
    }
}

impl Drop for MicEngine {
    fn drop(&mut self) {
        self.shared.quit.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The end of a recording that receives the unfiltered microphone.
pub(super) struct Tap<'a> {
    shared: &'a Shared,
    samples: Samples,
}

impl Deref for Tap<'_> {
    type Target = Mutex<Vec<f32>>;

    fn deref(&self) -> &Self::Target {
        &self.samples
    }
}

impl Drop for Tap<'_> {
    fn drop(&mut self) {
        // The next recording may have replaced it already.
        lock(&self.shared.tap).take_if(|tap| Arc::ptr_eq(tap, &self.samples));
    }
}

impl Shared {
    /// Whether the microphone is not delivered as it is.
    pub(super) fn is_filtering(&self) -> bool {
        lock(&self.factory).is_some() && !self.failed.load(Relaxed)
    }

    pub(super) fn tap(&self) -> Tap<'_> {
        let samples = Samples::default();
        *lock(&self.tap) = Some(samples.clone());
        Tap {
            shared: self,
            samples,
        }
    }

    fn run(&self, scope: &str) {
        let _priority = ProAudio::enter();
        while !self.quit.load(Relaxed) {
            match Memory::open(scope) {
                Ok(memory) => {
                    self.serve(&memory);
                    memory.retire_app();
                }
                Err(_) => thread::sleep(RETRY),
            }
        }
    }

    fn serve(&self, memory: &Memory) {
        // The count outlives the app.
        let counted = Cell::new(memory.gaps());
        let watch = || {
            self.checked.store(memory.last_check(), Relaxed);
            let gaps = memory.gaps();
            let new = gaps - counted.replace(gaps);
            self.gaps.fetch_add(new, Relaxed);
        };
        while !self.quit.load(Relaxed) {
            let epoch = self.epoch.load(Relaxed);
            let factory = lock(&self.factory).clone();
            let changed = || self.quit.load(Relaxed) || self.epoch.load(Relaxed) != epoch;
            let pass_through = || {
                memory.retire_app();
                while !changed() {
                    watch();
                    thread::sleep(Duration::from_millis(50));
                }
            };
            self.failed.store(false, Relaxed);
            let Some(factory) = &factory else {
                pass_through();
                continue;
            };
            // Every slot has a thread, so that a stream that is just starting or
            // needs a lot of time does not interrupt the others.
            let stop = AtomicBool::new(false);
            let failed = thread::scope(|scope| {
                let workers: [_; SLOTS] = std::array::from_fn(|slot| {
                    let stop = &stop;
                    scope.spawn(move || self.work(memory, slot, factory, stop))
                });
                let wake = || workers.iter().for_each(|worker| worker.thread().unpark());
                while !changed() && !workers.iter().any(|worker| worker.is_finished()) {
                    memory.wait(50);
                    watch();
                    memory.beat_app(now());
                    wake();
                }
                stop.store(true, Relaxed);
                wake();
                let ends = workers.map(|worker| worker.join());
                ends.iter().any(Result::is_err)
            });
            self.streams.store(0, Relaxed);
            if failed {
                self.failed.store(true, Relaxed);
                pass_through();
            }
        }
    }

    /// Filters the streams that use this slot, one after the other.
    fn work(&self, memory: &Memory, slot: usize, factory: &Factory, stop: &AtomicBool) {
        let _priority = ProAudio::enter();
        let bit = 1 << slot;
        let mut channel: Option<Channel> = None;
        while !stop.load(Relaxed) {
            thread::park_timeout(Duration::from_millis(50));
            if channel.as_ref().is_none_or(|c| !c.is_alive(memory)) {
                channel = Channel::open(memory, slot, factory);
                if channel.is_some() {
                    self.streams.fetch_or(bit, Relaxed);
                } else {
                    self.streams.fetch_and(!bit, Relaxed);
                }
            }
            if let Some(channel) = &mut channel {
                // All streams carry the same microphone, one is enough.
                let first = self.streams.load(Relaxed).trailing_zeros() as usize == slot;
                channel.process(memory, self, first);
            }
        }
    }
}

/// One microphone stream with its filter.
struct Channel {
    receiver: Receiver,
    filter: Box<dyn VoiceFilter>,
    /// Present if the device does not run at the rate of the filter.
    rates: Option<Rates>,
    input: Vec<f32>,
    output: Vec<f32>,
}

impl Channel {
    fn open(section: &Section, slot: usize, factory: &Factory) -> Option<Self> {
        let receiver = Receiver::open(section, slot, now())?;
        let rate = receiver.sample_rate();
        Some(Self {
            filter: factory(),
            rates: (rate != RATE).then(|| Rates::new(rate, RATE)),
            receiver,
            input: Vec::new(),
            output: Vec::new(),
        })
    }

    fn is_alive(&self, section: &Section) -> bool {
        self.receiver.is_alive(section, now())
    }

    fn process(&mut self, section: &Section, shared: &Shared, first: bool) {
        self.input.clear();
        self.output.clear();
        self.receiver.receive(section, &mut self.input);
        if self.input.is_empty() {
            return;
        }
        let peak = |samples: &[f32]| samples.iter().fold(0f32, |p, x| p.max(x.abs()));
        shared.input.record(peak(&self.input));
        let delay = self.receiver.delay(section);
        shared.delay.store(delay.to_bits(), Relaxed);
        match &mut self.rates {
            None => self.filter.process(&self.input, &mut self.output),
            Some(rates) => rates.process(&self.input, &mut *self.filter, &mut self.output),
        }
        if first && let Some(tap) = &*lock(&shared.tap) {
            let audio = self.rates.as_ref().map_or(&self.input, Rates::converted);
            lock(tap).extend_from_slice(audio);
        }
        shared.output.record(peak(&self.output));
        self.receiver.send_back(section, &self.output);
    }
}
