use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eq_bridge::protocol::{Receiver, SLOTS, Section};
use eq_bridge::shared::{Memory, now};
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_NOT_FOUND, ERROR_TIMEOUT};
use windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED;
use windows::core::{Error, Result};

use super::{MicStatus, VoiceFilter};
use crate::engine::{Meter, lock};
use crate::rates::Rates;
use crate::wasapi::{Com, Enumerator, Playback, ProAudio, Recorder};

const FILTER_RATE: u32 = 48_000;
const RETRY: Duration = Duration::from_millis(400);

pub type Factory = Arc<dyn Fn() -> Box<dyn VoiceFilter> + Send + Sync>;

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
    /// One bit for each slot with a running stream.
    streams: AtomicU32,
    input: Meter,
    output: Meter,
    factory: Mutex<Option<Factory>>,
    /// Collects the unfiltered microphone while `tapping`.
    tap: Mutex<Vec<f32>>,
    tapping: AtomicBool,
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

    /// Starts recording the unprocessed microphone, see [`Recording`]. `sink`
    /// runs on another thread and ends the recording by returning false.
    pub fn record(
        &self,
        device: String,
        mut sink: impl FnMut(&[f32]) -> bool + Send + 'static,
    ) -> std::io::Result<Recording> {
        let shared = self.shared.clone();
        lock(&shared.tap).clear();
        shared.tapping.store(true, Relaxed);
        let quit = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new().name("eq-record".into()).spawn({
            let (shared, quit) = (shared.clone(), quit.clone());
            move || record(&shared, &device, &quit, &mut sink)
        })?;
        Ok(Recording {
            shared,
            quit,
            thread: Some(thread),
        })
    }

    pub fn status(&self) -> MicStatus {
        MicStatus {
            connected: self.shared.connected.load(Relaxed),
            streams: self.shared.streams.load(Relaxed).count_ones() as usize,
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
        while !self.quit.load(Relaxed) {
            let epoch = self.epoch.load(Relaxed);
            let factory = lock(&self.factory).clone();
            let changed = || self.quit.load(Relaxed) || self.epoch.load(Relaxed) != epoch;
            let Some(factory) = &factory else {
                memory.retire_app();
                while !changed() {
                    thread::sleep(Duration::from_millis(50));
                }
                continue;
            };
            // Every slot has a thread, so that a stream that is just starting or
            // needs a lot of time does not interrupt the others.
            let stop = AtomicBool::new(false);
            thread::scope(|scope| {
                let workers: [_; SLOTS] = std::array::from_fn(|slot| {
                    let stop = &stop;
                    scope.spawn(move || self.work(memory, slot, factory, stop))
                });
                let wake = || workers.iter().for_each(|worker| worker.thread().unpark());
                while !changed() && !workers.iter().any(|worker| worker.is_finished()) {
                    memory.wait(50);
                    memory.beat_app(now());
                    wake();
                }
                stop.store(true, Relaxed);
                wake();
            });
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
                channel.process(memory, self, first && self.tapping.load(Relaxed));
            }
        }
        self.streams.fetch_and(!bit, Relaxed);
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

    fn process(&mut self, section: &Section, shared: &Shared, tap: bool) {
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
        if tap {
            let audio = self.rates.as_ref().map_or(&self.input, Rates::converted);
            lock(&shared.tap).extend_from_slice(audio);
        }
        shared.output.record(peak(&self.output));
        self.receiver.send_back(section, &self.output);
    }
}

/// Records unprocessed mono audio at 48 kHz until `sink` returns false. It is
/// called every few milliseconds with the audio since the last call.
///
/// While the engine filters this microphone, Windows only delivers the result.
/// The original then comes from the engine.
fn record(
    shared: &Shared,
    device: &str,
    quit: &AtomicBool,
    sink: &mut impl FnMut(&[f32]) -> bool,
) -> Result<()> {
    /// Time for the engine to pick up the stream and to start a filter.
    const SETTLE: Duration = Duration::from_millis(1500);
    let filtering = lock(&shared.factory).is_some() && shared.connected.load(Relaxed);
    let com = Com::init()?;
    let recorder = Recorder::microphone(&Enumerator::new(&com)?, device, FILTER_RATE)?;
    let start = Instant::now();
    let mut last_audio = start;
    let (mut stereo, mut mono, mut tapped) = (Vec::new(), Vec::new(), Vec::new());
    let mut from_engine = (!filtering).then_some(false);
    while !quit.load(Relaxed) {
        stereo.clear();
        recorder.read(&mut stereo)?;
        if !stereo.is_empty() {
            last_audio = Instant::now();
        } else if last_audio.elapsed() > Duration::from_secs(2) {
            return Err(ERROR_TIMEOUT.into());
        }
        mono.extend(stereo.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
        tapped.append(&mut lock(&shared.tap));
        if from_engine.is_none() && (!tapped.is_empty() || start.elapsed() > SETTLE) {
            from_engine = Some(!tapped.is_empty());
        }
        if let Some(from_engine) = from_engine {
            if !sink(if from_engine { &tapped } else { &mono }) {
                return Ok(());
            }
            mono.clear();
            tapped.clear();
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// What the user can do about a failed recording.
fn explain(error: &Error) -> String {
    let code = error.code();
    if code == E_ACCESSDENIED {
        "Windows가 마이크 사용을 막고 있습니다. 설정 > 개인 정보 및 보안 > 마이크에서 허용하세요."
    } else if code == ERROR_TIMEOUT.to_hresult() {
        "마이크에서 소리가 오지 않습니다. 음소거 버튼과 연결을 확인하세요."
    } else if code == ERROR_NOT_FOUND.to_hresult() || code == AUDCLNT_E_DEVICE_INVALIDATED {
        "마이크를 찾을 수 없습니다. 연결을 확인하세요."
    } else {
        return format!("마이크를 열지 못했습니다: {}", error.message());
    }
    .into()
}

/// A recording that runs in the background. Dropping it stops the recording.
pub struct Recording {
    shared: Arc<Shared>,
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<()>>>,
}

impl Recording {
    /// The error that ended the recording, if there was one.
    pub fn finish(mut self) -> std::result::Result<(), String> {
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(Err(e))) => Err(explain(&e)),
            Some(Err(_)) => Err("녹음이 중단되었습니다.".into()),
            _ => Ok(()),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.shared.tapping.store(false, Relaxed);
        lock(&self.shared.tap).clear();
    }
}

/// Plays mono 48 kHz audio on the default output in the background.
pub struct Player {
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<()>>>,
}

impl Player {
    pub fn start(audio: Arc<Vec<f32>>) -> std::io::Result<Self> {
        let quit = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new().name("eq-player".into()).spawn({
            let quit = quit.clone();
            move || play(&audio, &quit)
        })?;
        Ok(Self {
            quit,
            thread: Some(thread),
        })
    }

    pub fn finish(mut self) -> std::result::Result<(), String> {
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(Err(e))) if e.code() == ERROR_NOT_FOUND.to_hresult() => {
                Err("소리를 재생할 장치가 없습니다.".into())
            }
            Some(Ok(Err(e))) => Err(format!("재생하지 못했습니다: {}", e.message())),
            Some(Err(_)) => Err("재생이 중단되었습니다.".into()),
            _ => Ok(()),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn play(audio: &[f32], quit: &AtomicBool) -> Result<()> {
    let com = Com::init()?;
    let enumerator = Enumerator::new(&com)?;
    let Some(output) = enumerator.outputs()?.into_iter().find(|d| d.is_default) else {
        return Err(ERROR_NOT_FOUND.into());
    };
    let playback = Playback::open(&enumerator, &output.id, FILTER_RATE)?;
    let mut rest = audio;
    while !rest.is_empty() && !quit.load(Relaxed) {
        playback.wait(200);
        playback.write(|out| {
            let frames = rest.len().min(out.len() / 2);
            for (frame, x) in out.chunks_exact_mut(2).zip(rest) {
                frame.fill(*x);
            }
            rest = &rest[frames..];
        })?;
    }
    // Let the buffer run out.
    thread::sleep(Duration::from_millis(50));
    Ok(())
}
