use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eq_bridge::protocol::{Receiver, SLOTS, Section};
use eq_bridge::shared::{Memory, now};

use super::{MicStatus, VoiceFilter};
use crate::engine::Meter;
use crate::rates::Rates;
use crate::wasapi::{Com, Enumerator, ProAudio, Recorder};

const FILTER_RATE: u32 = 48_000;
const RETRY: Duration = Duration::from_millis(400);

type Factory = Arc<dyn Fn() -> Box<dyn VoiceFilter> + Send + Sync>;

/// Runs the filter on a background thread. Dropping it returns the
/// microphone to its unprocessed state.
pub struct MicEngine {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    quit: AtomicBool,
    connected: AtomicBool,
    streams: AtomicUsize,
    input: Meter,
    output: Meter,
    factory: Mutex<Option<Factory>>,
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
        *self
            .shared
            .factory
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = factory;
        self.shared.epoch.fetch_add(1, Relaxed);
    }

    pub fn status(&self) -> MicStatus {
        MicStatus {
            connected: self.shared.connected.load(Relaxed),
            streams: self.shared.streams.load(Relaxed),
            input_peak: self.shared.input.take(),
            output_peak: self.shared.output.take(),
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

impl Shared {
    fn run(&self, scope: &str) {
        let _priority = ProAudio::enter();
        while !self.quit.load(Relaxed) {
            match Memory::open(scope) {
                Ok(memory) => {
                    self.connected.store(true, Relaxed);
                    self.serve(&memory);
                    memory.retire_app();
                    self.connected.store(false, Relaxed);
                }
                Err(_) => thread::sleep(RETRY),
            }
        }
    }

    fn serve(&self, memory: &Memory) {
        let mut epoch = None;
        let mut factory: Option<Factory> = None;
        let mut channels: [Option<Channel>; SLOTS] = Default::default();
        while !self.quit.load(Relaxed) {
            let current = self.epoch.load(Relaxed);
            if epoch != Some(current) {
                epoch = Some(current);
                factory = self
                    .factory
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                channels = Default::default();
            }
            let Some(factory) = &factory else {
                memory.retire_app();
                self.streams.store(0, Relaxed);
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            memory.wait(50);
            memory.beat_app(now());
            for (slot, channel) in channels.iter_mut().enumerate() {
                if channel.as_ref().is_none_or(|c| !c.is_alive(memory)) {
                    *channel = Channel::open(memory, slot, factory);
                }
                if let Some(channel) = channel {
                    channel.process(memory, self);
                }
            }
            self.streams
                .store(channels.iter().flatten().count(), Relaxed);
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
            rates: (rate != FILTER_RATE).then(|| Rates::new(rate, FILTER_RATE)),
            receiver,
            input: Vec::new(),
            output: Vec::new(),
        })
    }

    fn is_alive(&self, section: &Section) -> bool {
        self.receiver.is_alive(section, now())
    }

    fn process(&mut self, section: &Section, shared: &Shared) {
        self.input.clear();
        self.output.clear();
        self.receiver.receive(section, &mut self.input);
        if self.input.is_empty() {
            return;
        }
        let peak = |samples: &[f32]| samples.iter().fold(0f32, |p, x| p.max(x.abs()));
        shared.input.record(peak(&self.input));
        match &mut self.rates {
            None => self.filter.process(&self.input, &mut self.output),
            Some(rates) => rates.process(&self.input, &mut *self.filter, &mut self.output),
        }
        shared.output.record(peak(&self.output));
        self.receiver.send_back(section, &self.output);
    }
}

/// Records mono audio from a microphone until `done` returns true. It is
/// called every few milliseconds with everything recorded since.
pub fn record(device: &str, mut done: impl FnMut(&[f32]) -> bool) -> windows::core::Result<()> {
    let com = Com::init()?;
    let recorder = Recorder::microphone(&Enumerator::new(&com)?, device, FILTER_RATE)?;
    let (mut stereo, mut mono) = (Vec::new(), Vec::new());
    let mut last_audio = Instant::now();
    loop {
        stereo.clear();
        recorder.read(&mut stereo)?;
        if !stereo.is_empty() {
            last_audio = Instant::now();
        } else if last_audio.elapsed() > Duration::from_secs(2) {
            return Err(windows::Win32::Foundation::ERROR_TIMEOUT.into());
        }
        mono.clear();
        mono.extend(stereo.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
        if done(&mono) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(10));
    }
}
