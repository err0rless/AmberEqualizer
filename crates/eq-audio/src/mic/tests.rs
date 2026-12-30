//! Loads the real plugin library the way Equalizer APO does.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{HSTRING, s};

use super::{MicEngine, VoiceFilter};

const BLOCK: usize = 480;
const LEVEL: f32 = 0.25;

/// Ignores the microphone and returns a constant.
struct Constant;

impl VoiceFilter for Constant {
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        // About as slow as a neural network.
        thread::sleep(Duration::from_millis(2));
        output.extend(input.iter().map(|_| LEVEL));
    }
}

type Main = unsafe extern "C" fn(*const c_void) -> *mut u8;
type Dispatcher = unsafe extern "C" fn(*mut u8, i32, i32, isize, *mut c_void, f32) -> isize;
type SetParameter = unsafe extern "C" fn(*mut u8, i32, f32);
type Process = unsafe extern "C" fn(*mut u8, *const *mut f32, *const *mut f32, i32);

/// A plugin instance, addressed by the offsets of the C header.
struct Instance(*mut u8);

impl Instance {
    fn new(main: Main) -> Self {
        // SAFETY: the entry point accepts a null callback.
        let effect = unsafe { main(std::ptr::null()) };
        // SAFETY: the header starts with the magic number.
        assert_eq!(unsafe { effect.cast::<i32>().read() }, 0x5673_7450);
        let this = Self(effect);
        this.dispatch(10, 48_000.0);
        // SAFETY: offset 24 holds `setParameter`, the first one is "Mic".
        unsafe {
            let set = effect.add(24).cast::<SetParameter>().read();
            set(effect, 0, 1.0);
        }
        this
    }

    fn dispatch(&self, code: i32, value: f32) {
        // SAFETY: offset 8 holds the dispatcher.
        unsafe {
            let dispatcher = self.0.add(8).cast::<Dispatcher>().read();
            dispatcher(self.0, code, 0, 0, std::ptr::null_mut(), value);
        }
    }

    fn process(&self, input: &[f32]) -> Vec<f32> {
        let mut left = input.to_vec();
        let mut right = vec![0.0f32; input.len()];
        let mut out = [vec![0.0f32; input.len()], vec![0.0f32; input.len()]];
        let inputs = [left.as_mut_ptr(), right.as_mut_ptr()];
        let outputs = [out[0].as_mut_ptr(), out[1].as_mut_ptr()];
        // SAFETY: offset 120 holds `processReplacing`, all buffers are valid.
        unsafe {
            let process = self.0.add(120).cast::<Process>().read();
            process(self.0, inputs.as_ptr(), outputs.as_ptr(), BLOCK as i32);
        }
        std::mem::take(&mut out[0])
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.dispatch(1, 0.0);
    }
}

/// Needs `RUST_EQ_PLUGIN`, the path of the built plugin, and
/// `RUST_EQ_BRIDGE_TEST`, which lets the plugin connect outside of audiodg.
fn load() -> Main {
    let path = std::env::var("RUST_EQ_PLUGIN").expect("RUST_EQ_PLUGIN");
    // SAFETY: loads our own library and casts its entry point to its type.
    unsafe {
        let module = LoadLibraryW(&HSTRING::from(path)).unwrap();
        std::mem::transmute(GetProcAddress(module, s!("VSTPluginMain")).unwrap())
    }
}

/// The real networks, with the time they took for each block.
struct Voice(eq_voice::VoiceProcessor, Arc<Mutex<Vec<f32>>>);

impl VoiceFilter for Voice {
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        let start = Instant::now();
        self.0.process(input, output);
        let time = start.elapsed().as_secs_f32() * 1000.0;
        self.1.lock().unwrap().push(time);
    }
}

/// Counts how often the voice breaks up next to whatever else is running, a game
/// for example. `RUST_EQ_SECONDS` sets the duration.
#[test]
#[ignore = "needs the built plugin"]
fn measures_gaps_in_real_time() {
    let seconds = std::env::var("RUST_EQ_SECONDS").map_or(10, |s| s.parse().unwrap());
    let main = load();
    let _priority = crate::wasapi::ProAudio::enter();
    let instance = Instance::new(main);
    let engine = MicEngine::start("Local").unwrap();
    let times = Arc::new(Mutex::new(Vec::new()));
    let kept = times.clone();
    engine.set_filter(Some(Arc::new(move || {
        let config = eq_voice::VoiceConfig {
            // The case that takes longest.
            light: false,
            ..Default::default()
        };
        let processor = eq_voice::VoiceProcessor::new(&config).unwrap();
        Box::new(Voice(processor, kept.clone()))
    })));
    let speech = eq_voice::demo_speech(10.0);
    let start = Instant::now();
    let mut last = start;
    let (mut intervals, mut changes) = (Vec::new(), Vec::new());
    let mut before = (0, 0.0);
    for (n, block) in (1..=seconds * 100).zip(speech.chunks_exact(BLOCK).cycle()) {
        let due = start + Duration::from_millis(10) * n;
        thread::sleep(due.saturating_duration_since(Instant::now()));
        intervals.push(last.elapsed().as_secs_f32() * 1000.0);
        last = Instant::now();
        instance.process(block);
        let status = engine.status();
        if (status.gaps, status.delay) != before {
            before = (status.gaps, status.delay);
            changes.push((n as f32 / 100.0, before));
        }
    }
    let shares = |values: &mut Vec<f32>| {
        values.sort_by(f32::total_cmp);
        [0.5, 0.99, 0.999, 1.0].map(|p| values[(p * (values.len() - 1) as f32) as usize])
    };
    println!(
        "time for a block, median, 99 %, 99.9 %, worst: {:.2?} ms",
        shares(&mut times.lock().unwrap())
    );
    println!("between blocks: {:.2?} ms", shares(&mut intervals));
    println!("second, (gaps, delay): {changes:?}");
    println!("{} gaps in {seconds} s", before.0);
}

/// Runs in real time but uses no audio device.
#[test]
#[ignore = "needs the built plugin"]
fn plugin_exchanges_audio_with_the_engine() {
    let main = load();
    let _timer = crate::wasapi::ProAudio::enter();
    let mut instances = vec![Instance::new(main)];
    let engine = MicEngine::start("Local").unwrap();
    let start = Instant::now();
    let mut n = 0u32;
    let mut run = |instances: &mut Vec<Instance>, blocks: usize, reload: usize| {
        let mut output = Vec::new();
        for block in 0..blocks {
            n += 1;
            let deadline = start + Duration::from_millis(10) * n;
            thread::sleep(deadline.saturating_duration_since(Instant::now()));
            let input: Vec<f32> = (0..BLOCK as u32)
                .map(|i| ((n * BLOCK as u32 + i) as f32 * 0.03).sin() * -0.1)
                .collect();
            if reload > 0 && block % reload == 0 {
                instances.push(Instance::new(main));
            }
            // The newest instance is the one that is heard after a reload.
            let mut all: Vec<_> = instances.iter().map(|i| i.process(&input)).collect();
            output.extend(all.pop().unwrap());
            if instances.len() > 1 && block % reload.max(1) == 1 {
                instances.remove(0);
            }
        }
        output
    };

    // Without a filter the microphone passes through.
    let original = run(&mut instances, 60, 0);
    assert!(original[BLOCK * 10..].iter().any(|x| x.abs() > 0.09));

    engine.set_filter(Some(Arc::new(|| Box::new(Constant))));
    run(&mut instances, 60, 0);
    let steady = run(&mut instances, 200, 0);
    let editing = run(&mut instances, 200, 5);
    let status = engine.status();

    // Another program opens the microphone, and loading its filter takes long.
    engine.set_filter(Some(Arc::new(|| {
        thread::sleep(Duration::from_millis(60));
        Box::new(Constant)
    })));
    run(&mut instances, 60, 0);
    let other = Instance::new(main);
    let mut beside = Vec::new();
    for block in 0..100 {
        beside.extend(run(&mut instances, 1, 0));
        other.process(&[block as f32 * 1e-3 + 1e-3; BLOCK]);
    }
    let streams = engine.status().streams;
    drop(other);
    println!("{status:?}");
    let wrong = |audio: &[f32]| audio.iter().filter(|x| (**x - LEVEL).abs() > 1e-4).count();
    println!(
        "deviating samples: {} steady, {} while reloading",
        wrong(&steady),
        wrong(&editing)
    );
    assert_eq!(status.streams, 1);
    assert_eq!(wrong(&steady), 0);
    assert_eq!(wrong(&editing), 0);
    println!("{} beside another stream", wrong(&beside));
    assert_eq!((streams, wrong(&beside)), (2, 0));

    // A filter that crashes must not take the microphone with it.
    engine.set_filter(Some(Arc::new(|| panic!("on purpose"))));
    let crashed = run(&mut instances, 60, 0);
    assert!(engine.status().failed);
    assert!(crashed[BLOCK * 40..].iter().any(|x| x.abs() > 0.09));
    engine.set_filter(Some(Arc::new(|| Box::new(Constant))));
    let again = run(&mut instances, 60, 0);
    assert_eq!(wrong(&again[BLOCK * 40..]), 0);
    assert!(!engine.status().failed);

    // The app quits: back to the original without silence.
    drop(engine);
    let after = run(&mut instances, 40, 0);
    assert!(after[BLOCK * 10..].iter().any(|x| x.abs() > 0.09));
    assert!(after[BLOCK * 10..].iter().all(|x| x.abs() < 0.11));
}
