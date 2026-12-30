use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eq_core::{DriftController, Processor, Profile, Resampler};

use crate::sync::{Meter, lock};
use crate::wasapi::{Com, Enumerator, Playback, ProAudio, Recorder};
use crate::{Device, Mode, State, Status};

const DEVICE_POLL: Duration = Duration::from_secs(1);
const MONITOR_POLL: Duration = Duration::from_millis(15);
const RETRY: Duration = Duration::from_secs(1);
/// FIFO level before each read. One period to play plus one for jitter.
const TARGET_SECONDS: f32 = 0.020;
/// The spectrum tap is dropped rather than growing without bound.
const TAP_SAMPLES: usize = 48_000;

/// Runs audio on background threads. Dropping it stops them.
pub struct Engine {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    quit: AtomicBool,
    sleep: Condvar,

    routing: Mutex<Routing>,
    /// Bumped whenever `routing` changes.
    routing_epoch: AtomicU64,
    settings: Mutex<Settings>,
    /// Bumped whenever `settings` changes.
    settings_epoch: AtomicU64,

    state: Mutex<State>,
    peak: Meter,
    limiter: Meter,
    latency_ms: AtomicU32,
    rebuffers: AtomicU32,
    tap: Mutex<Tap>,
}

#[derive(Default)]
struct Routing {
    mode: Mode,
    /// `None` until the first device scan has finished.
    devices: Option<Vec<Device>>,
    microphones: Vec<Device>,
}

#[derive(Default)]
struct Settings {
    profile: Profile,
    enabled: bool,
}

#[derive(Default)]
struct Tap {
    sample_rate: u32,
    samples: Vec<f32>,
}

impl Engine {
    pub fn start() -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let mut engine = Self {
            shared: shared.clone(),
            threads: Vec::new(),
        };
        for (name, run) in [
            ("eq-devices", watch_devices as fn(&Shared)),
            ("eq-audio", run_audio),
        ] {
            let shared = shared.clone();
            let thread = thread::Builder::new()
                .name(name.into())
                .spawn(move || run(&shared))?;
            engine.threads.push(thread);
        }
        Ok(engine)
    }

    pub fn set_mode(&self, mode: Mode) {
        let mut routing = lock(&self.shared.routing);
        if routing.mode != mode {
            routing.mode = mode;
            self.shared.routing_epoch.fetch_add(1, Relaxed);
            self.shared.sleep.notify_all();
        }
    }

    pub fn set_profile(&self, profile: &Profile, enabled: bool) {
        let mut settings = lock(&self.shared.settings);
        settings.profile.clone_from(profile);
        settings.enabled = enabled;
        self.shared.settings_epoch.fetch_add(1, Relaxed);
    }

    /// Currently active output devices, refreshed about once per second.
    pub fn devices(&self) -> Vec<Device> {
        lock(&self.shared.routing)
            .devices
            .clone()
            .unwrap_or_default()
    }

    /// Like [`devices`](Self::devices) for microphones.
    pub fn microphones(&self) -> Vec<Device> {
        lock(&self.shared.routing).microphones.clone()
    }

    pub fn status(&self) -> Status {
        Status {
            state: lock(&self.shared.state).clone(),
            peak: self.shared.peak.take(),
            limiter_gain: 1.0 - self.shared.limiter.take(),
            latency_ms: f32::from_bits(self.shared.latency_ms.load(Relaxed)),
            rebuffers: self.shared.rebuffers.load(Relaxed),
        }
    }

    /// Moves recent output audio into `samples` and returns its sample rate.
    pub fn take_samples(&self, samples: &mut Vec<f32>) -> u32 {
        samples.clear();
        let mut tap = lock(&self.shared.tap);
        std::mem::swap(&mut tap.samples, samples);
        tap.sample_rate
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        {
            // Hold the lock so that no thread misses the notification.
            let _routing = lock(&self.shared.routing);
            self.shared.quit.store(true, Relaxed);
            self.shared.sleep.notify_all();
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn running(&self) -> bool {
        !self.quit.load(Relaxed)
    }

    /// Sleeps until `duration` has passed or the routing changed.
    fn sleep(&self, duration: Duration) {
        let routing = lock(&self.routing);
        if self.running() {
            let _ = self.sleep.wait_timeout(routing, duration);
        }
    }

    fn set_state(&self, state: State) {
        let mut current = lock(&self.state);
        if *current != state {
            *current = state;
        }
    }

    /// Reports the audio that was just produced. Called on the audio thread, so
    /// it skips the spectrum tap when the UI holds the lock.
    fn publish(&self, samples: &[f32], sample_rate: u32) {
        self.peak
            .record(samples.iter().fold(0.0, |peak, x| peak.max(x.abs())));
        if let Ok(mut tap) = self.tap.try_lock() {
            if tap.sample_rate != sample_rate || tap.samples.len() > TAP_SAMPLES {
                tap.samples.clear();
                tap.sample_rate = sample_rate;
            }
            tap.samples.extend_from_slice(samples);
        }
    }
}

fn watch_devices(shared: &Shared) {
    let Ok(com) = Com::init() else { return };
    let mut enumerator = None;
    while shared.running() {
        if enumerator.is_none() {
            enumerator = Enumerator::new(&com).ok();
        }
        let scan = enumerator
            .as_ref()
            .map(|e| Ok::<_, windows::core::Error>((e.outputs()?, e.microphones()?)));
        match scan {
            Some(Ok((devices, microphones))) => {
                let mut routing = lock(&shared.routing);
                routing.microphones = microphones;
                if routing.devices.as_ref() != Some(&devices) {
                    routing.devices = Some(devices);
                    shared.routing_epoch.fetch_add(1, Relaxed);
                    shared.sleep.notify_all();
                }
            }
            // The audio service may have been restarted.
            _ => enumerator = None,
        }
        let deadline = Instant::now() + DEVICE_POLL;
        while shared.running() && Instant::now() < deadline {
            shared.sleep(DEVICE_POLL);
        }
    }
}

/// What the audio thread should be doing, derived from [`Routing`].
#[derive(Clone, PartialEq, Eq)]
enum Route {
    Idle(State),
    Monitor { source: String },
    Relay { source: String, output: String },
}

impl Routing {
    fn route(&self) -> Route {
        let Some(devices) = &self.devices else {
            return Route::Idle(State::Starting);
        };
        let Some(source) = devices.iter().find(|d| d.is_default) else {
            return Route::Idle(State::NoDefaultDevice);
        };
        let source = source.id.clone();
        match &self.mode {
            Mode::Idle => Route::Idle(State::Idle),
            Mode::Monitor => Route::Monitor { source },
            Mode::Relay { output } => {
                let output = output.as_ref();
                match devices.iter().find(|d| Some(&d.id) == output) {
                    None => Route::Idle(State::NoOutput),
                    Some(d) if d.is_default => Route::Idle(State::SameDevice),
                    Some(d) => Route::Relay {
                        source,
                        output: d.id.clone(),
                    },
                }
            }
        }
    }
}

/// Tells a running stream when it has to be rebuilt.
struct RouteWatch<'a> {
    shared: &'a Shared,
    route: &'a Route,
    epoch: u64,
}

impl RouteWatch<'_> {
    fn is_current(&mut self) -> bool {
        if !self.shared.running() {
            return false;
        }
        let epoch = self.shared.routing_epoch.load(Relaxed);
        if epoch != self.epoch {
            // Unrelated changes, such as another device, must not interrupt.
            self.epoch = epoch;
            return lock(&self.shared.routing).route() == *self.route;
        }
        true
    }
}

fn run_audio(shared: &Shared) {
    let com = match Com::init() {
        Ok(com) => com,
        Err(e) => return shared.set_state(State::Failed(e.message())),
    };
    let _priority = ProAudio::enter();

    while shared.running() {
        let epoch = shared.routing_epoch.load(Relaxed);
        let route = lock(&shared.routing).route();
        let watch = RouteWatch {
            shared,
            route: &route,
            epoch,
        };
        let result = match &route {
            Route::Idle(state) => {
                shared.set_state(state.clone());
                shared.sleep(RETRY);
                Ok(())
            }
            Route::Monitor { source } => monitor(&com, watch, source),
            Route::Relay { source, output } => relay(&com, watch, source, output),
        };
        shared.latency_ms.store(0, Relaxed);
        if let Err(e) = result {
            shared.set_state(State::Failed(e.message()));
            shared.sleep(RETRY);
        }
    }
}

fn monitor(com: &Com, mut watch: RouteWatch, source: &str) -> windows::core::Result<()> {
    let loopback = Recorder::loopback(&Enumerator::new(com)?, source)?;
    let shared = watch.shared;
    shared.set_state(State::Monitoring);
    let mut audio = Vec::new();
    let mut pause = Pause::new(loopback.sample_rate());
    while watch.is_current() {
        audio.clear();
        loopback.read(&mut audio)?;
        pause.fill(&mut audio);
        shared.publish(&audio, loopback.sample_rate());
        thread::sleep(MONITOR_POLL);
    }
    Ok(())
}

fn relay(
    com: &Com,
    mut watch: RouteWatch,
    source: &str,
    output: &str,
) -> windows::core::Result<()> {
    let shared = watch.shared;
    let enumerator = Enumerator::new(com)?;
    let loopback = Recorder::loopback(&enumerator, source)?;
    let sample_rate = loopback.sample_rate();
    let playback = Playback::open(&enumerator, output, sample_rate)?;

    let mut settings_epoch = shared.settings_epoch.load(Relaxed);
    let mut processor = {
        let settings = lock(&shared.settings);
        Processor::new(sample_rate as f32, &settings.profile, settings.enabled)
    };
    let mut stream = Stream::new(sample_rate, playback.buffer_frames() as usize);
    let mut audio = Vec::with_capacity(sample_rate as usize);
    let mut pause = Pause::new(sample_rate);
    let mut timeouts = 0;
    shared.set_state(State::Relaying);

    while watch.is_current() {
        if playback.wait(200) {
            timeouts = 0;
        } else {
            timeouts += 1;
            if timeouts > 5 {
                // The device stopped without reporting an error. Start over.
                return Ok(());
            }
        }

        let epoch = shared.settings_epoch.load(Relaxed);
        if epoch != settings_epoch
            && let Ok(settings) = shared.settings.try_lock()
        {
            settings_epoch = epoch;
            processor.set_profile(&settings.profile);
            processor.set_enabled(settings.enabled);
        }

        audio.clear();
        loopback.read(&mut audio)?;
        if !audio.is_empty() {
            let gain = processor.process(&mut audio);
            shared.limiter.record(1.0 - gain);
            stream.push(&audio);
        }
        pause.fill(&mut audio);
        shared.publish(&audio, sample_rate);
        playback.write(|out| stream.fill(out))?;
        shared.rebuffers.store(stream.rebuffers, Relaxed);

        let frames = stream.level() + processor.latency();
        let latency = frames as f32 / sample_rate as f32 * 1000.0;
        shared.latency_ms.store(latency.to_bits(), Relaxed);
    }
    Ok(())
}

/// A loopback delivers nothing while no program plays. The spectrum needs to know.
struct Pause {
    sample_rate: u32,
    /// How far the audio has been delivered.
    until: Instant,
}

impl Pause {
    /// Longer than the usual time between two packets.
    const SHORTEST: Duration = Duration::from_millis(100);

    fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            until: Instant::now(),
        }
    }

    /// Turns a pause into stereo silence.
    fn fill(&mut self, audio: &mut Vec<f32>) {
        let missing = self.until.elapsed();
        if audio.is_empty() {
            if missing < Self::SHORTEST {
                return;
            }
            let seconds = missing.as_secs_f32().min(1.0);
            audio.resize((seconds * self.sample_rate as f32) as usize * 2, 0.0);
        }
        self.until = Instant::now();
    }
}

/// Bridges the clocks of the two devices.
struct Stream {
    fifo: Resampler,
    drift: DriftController,
    target: usize,
    limit: usize,
    /// Frames queued in the playback buffer after each write.
    device_frames: usize,
    /// Playing, as opposed to waiting for the FIFO to fill up.
    primed: bool,
    rebuffers: u32,
}

impl Stream {
    fn new(sample_rate: u32, device_frames: usize) -> Self {
        let target = (sample_rate as f32 * TARGET_SECONDS) as usize;
        Self {
            fifo: Resampler::new(),
            drift: DriftController::new(sample_rate as f32, target),
            target,
            limit: target * 5,
            device_frames,
            primed: false,
            rebuffers: 0,
        }
    }

    fn level(&self) -> usize {
        self.fifo.buffered() + self.device_frames
    }

    fn push(&mut self, samples: &[f32]) {
        if self.fifo.buffered() > self.limit {
            // We were suspended for a while. Catch up instead of lagging.
            self.fifo.clear();
            self.primed = false;
        }
        self.fifo.push(samples);
    }

    fn fill(&mut self, out: &mut [f32]) {
        if !self.primed {
            if self.fifo.buffered() < self.target {
                return;
            }
            self.primed = true;
            self.drift.reset();
        }
        let wanted = out.len() / 2;
        let speed = self.drift.speed(self.fifo.buffered(), wanted);
        let produced = self.fifo.pull(out, speed);
        if produced < wanted {
            // The source paused. Fade what is left and wait for new audio.
            let fade = produced.min(64);
            let tail = &mut out[(produced - fade) * 2..produced * 2];
            for (i, frame) in tail.chunks_exact_mut(2).enumerate() {
                let gain = 1.0 - (i + 1) as f32 / fade as f32;
                frame[0] *= gain;
                frame[1] *= gain;
            }
            self.fifo.clear();
            self.primed = false;
            self.rebuffers += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eq_core::Band;

    #[test]
    fn a_long_pause_becomes_silence() {
        let mut pause = Pause::new(48_000);
        let mut audio = Vec::new();
        pause.fill(&mut audio);
        assert!(audio.is_empty());
        thread::sleep(Pause::SHORTEST);
        pause.fill(&mut audio);
        assert!(audio.len() >= 9600 && audio.iter().all(|x| *x == 0.0));
        audio.clear();
        pause.fill(&mut audio);
        assert!(audio.is_empty());
    }

    fn device(id: &str, is_default: bool) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            is_default,
            has_apo: false,
        }
    }

    #[test]
    fn routes() {
        let relay = |output: Option<&str>| Mode::Relay {
            output: output.map(Into::into),
        };
        let route = |mode, devices| {
            Routing {
                mode,
                devices,
                ..Default::default()
            }
            .route()
        };
        let both = || Some(vec![device("a", true), device("b", false)]);

        assert!(route(relay(None), None) == Route::Idle(State::Starting));
        assert!(route(relay(Some("b")), Some(vec![])) == Route::Idle(State::NoDefaultDevice));
        assert!(route(relay(None), both()) == Route::Idle(State::NoOutput));
        assert!(route(relay(Some("gone")), both()) == Route::Idle(State::NoOutput));
        assert!(route(relay(Some("a")), both()) == Route::Idle(State::SameDevice));
        assert!(
            route(relay(Some("b")), both())
                == Route::Relay {
                    source: "a".into(),
                    output: "b".into()
                }
        );
        assert!(route(Mode::Monitor, both()) == Route::Monitor { source: "a".into() });
    }

    /// Mean power around 1 kHz.
    fn band_power(samples: &[f32], sample_rate: u32) -> f32 {
        let size = sample_rate as usize / 20;
        let mut total = 0.0;
        for freq in [940.0, 970.0, 1000.0, 1030.0, 1060.0] {
            let step = std::f32::consts::TAU * freq / sample_rate as f32;
            for window in samples.chunks_exact(size * 2) {
                let (mut re, mut im) = (0.0, 0.0);
                for (i, frame) in window.chunks_exact(2).enumerate() {
                    let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos();
                    let (sin, cos) = (step * i as f32).sin_cos();
                    re += frame[0] * hann * cos;
                    im += frame[0] * hann * sin;
                }
                total += re * re + im * im;
            }
        }
        total / samples.len().max(1) as f32
    }

    /// Compares the default output with what the relay plays on another device.
    /// A barely audible tone guarantees a signal; other audio may keep playing.
    /// The relay is attenuated by 30 dB so the second device stays quiet.
    /// Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "needs two audio outputs"]
    fn relay_applies_the_curve_on_real_devices() {
        const AMPLITUDE: f32 = 0.001;
        const ATTENUATION: f32 = -30.0;
        let com = Com::init().unwrap();
        let enumerator = Enumerator::new(&com).unwrap();
        let devices = enumerator.outputs().unwrap();
        let source = devices.iter().find(|d| d.is_default).unwrap();
        let output = devices.iter().find(|d| !d.is_default).expect("an output");
        println!("{} -> {}", source.name, output.name);

        let profile = |gain| Profile {
            preamp_db: ATTENUATION,
            auto_preamp: false,
            leveling: 0.0,
            bands: vec![Band::peak(1000.0, gain, 1.0)],
        };
        let tone = Playback::open(&enumerator, &source.id, 48_000).unwrap();
        let before = Recorder::loopback(&enumerator, &source.id).unwrap();
        let after = Recorder::loopback(&enumerator, &output.id).unwrap();
        let engine = Engine::start().unwrap();
        // Set the attenuation first so nothing is played at full level.
        engine.set_profile(&profile(0.0), true);
        engine.set_mode(Mode::Relay {
            output: Some(output.id.clone()),
        });

        let mut phase = 0f32;
        for gain in [0.0, 12.0, -12.0] {
            engine.set_profile(&profile(gain), true);
            let (mut dry, mut wet) = (Vec::new(), Vec::new());
            let mut rebuffers = 0;
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(4500) {
                tone.wait(100);
                tone.write(|out| {
                    for frame in out.chunks_exact_mut(2) {
                        phase = (phase + 1000.0 / 48_000.0).fract();
                        frame.fill((phase * std::f32::consts::TAU).sin() * AMPLITUDE);
                    }
                })
                .unwrap();
                before.read(&mut dry).unwrap();
                after.read(&mut wet).unwrap();
                if start.elapsed() < Duration::from_millis(1500) {
                    dry.clear();
                    wet.clear();
                    rebuffers = engine.status().rebuffers;
                }
            }
            let ratio = band_power(&wet, after.sample_rate())
                / band_power(&dry, before.sample_rate())
                * (before.sample_rate() as f32 / after.sample_rate() as f32);
            let level = 10.0 * ratio.log10();
            let status = engine.status();
            println!("{gain:+} dB -> {level:+.2} dB, {status:?}");
            assert_eq!(status.state, State::Relaying);
            assert_eq!(status.rebuffers, rebuffers, "dropouts");
            assert!((level - ATTENUATION - gain).abs() < 1.0);
        }
    }
}
