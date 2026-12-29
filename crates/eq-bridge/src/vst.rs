//! The minimal part of the VST 2.4 binary interface that Equalizer APO uses.

use std::ffi::{c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::shared::{Memory, now};
use crate::stream::{Registry, Tap};

type Dispatcher = unsafe extern "C" fn(*mut Effect, i32, i32, isize, *mut c_void, f32) -> isize;
type Process = unsafe extern "C" fn(*mut Effect, *const *mut f32, *const *mut f32, i32);
type SetParameter = unsafe extern "C" fn(*mut Effect, i32, f32);
type GetParameter = unsafe extern "C" fn(*mut Effect, i32) -> f32;

/// `AEffect`
#[repr(C)]
pub struct Effect {
    magic: i32,
    dispatcher: Dispatcher,
    process: Process,
    set_parameter: SetParameter,
    get_parameter: GetParameter,
    programs: i32,
    parameters: i32,
    inputs: i32,
    outputs: i32,
    flags: i32,
    reserved: [isize; 2],
    initial_delay: i32,
    qualities: [i32; 2],
    io_ratio: f32,
    object: *mut c_void,
    user: *mut c_void,
    unique_id: i32,
    version: i32,
    process_replacing: Process,
    process_double: *const c_void,
    future: [u8; 56],
}

const MAGIC: i32 = i32::from_be_bytes(*b"VstP");
const UNIQUE_ID: i32 = i32::from_be_bytes(*b"RsEq");
const CAN_REPLACE: i32 = 1 << 4;
const CHANNELS: usize = 2;

mod opcode {
    pub const CLOSE: i32 = 1;
    pub const PARAMETER_NAME: i32 = 8;
    pub const SET_SAMPLE_RATE: i32 = 10;
    pub const EFFECT_NAME: i32 = 45;
}

/// The host only knows the pointer to `effect`, hence the fixed layout.
#[repr(C)]
struct Plugin {
    effect: Effect,
    tap: Tap,
    sample_rate: u32,
    mono: Vec<f32>,
}

static REGISTRY: Registry = Registry::new();

/// Connects only inside the audio engine. The Equalizer APO editor also loads
/// plugins to draw curves and must not disturb the microphone.
fn memory() -> Option<&'static Memory> {
    static MEMORY: OnceLock<Option<Memory>> = OnceLock::new();
    MEMORY
        .get_or_init(|| {
            let program = std::env::current_exe().ok()?;
            let name = program.file_name()?.to_str()?;
            let scope = if name.eq_ignore_ascii_case("audiodg.exe") {
                "Global"
            } else {
                std::env::var_os("RUST_EQ_BRIDGE_TEST")?;
                "Local"
            };
            Memory::create(scope).ok()
        })
        .as_ref()
}

/// Entry point of the plugin.
#[unsafe(no_mangle)]
pub extern "C" fn VSTPluginMain(_host: *const c_void) -> *mut Effect {
    static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
    memory();
    let plugin = Box::new(Plugin {
        effect: Effect {
            magic: MAGIC,
            dispatcher,
            process,
            set_parameter,
            get_parameter,
            programs: 0,
            parameters: 0,
            inputs: CHANNELS as i32,
            outputs: CHANNELS as i32,
            flags: CAN_REPLACE,
            reserved: [0; 2],
            initial_delay: 0,
            qualities: [0; 2],
            io_ratio: 1.0,
            object: ptr::null_mut(),
            user: ptr::null_mut(),
            unique_id: UNIQUE_ID,
            version: 1,
            process_replacing: process,
            process_double: ptr::null(),
            future: [0; 56],
        },
        tap: Tap::new(NEXT_ID.fetch_add(1, Relaxed)),
        sample_rate: 48_000,
        mono: Vec::new(),
    });
    Box::into_raw(plugin).cast()
}

unsafe extern "C" fn dispatcher(
    effect: *mut Effect,
    code: i32,
    _index: i32,
    _value: isize,
    data: *mut c_void,
    float: f32,
) -> isize {
    let plugin = effect.cast::<Plugin>();
    let result = catch_unwind(AssertUnwindSafe(|| {
        match code {
            opcode::CLOSE => {
                // SAFETY: the host passes the pointer from `VSTPluginMain` and
                // does not use it after closing.
                let mut plugin = unsafe { Box::from_raw(plugin) };
                if let Some(memory) = memory() {
                    plugin.tap.close(&REGISTRY, memory);
                }
            }
            opcode::SET_SAMPLE_RATE if float > 0.0 => {
                // SAFETY: the plugin is alive and not processing.
                unsafe { (*plugin).sample_rate = float as u32 };
            }
            opcode::PARAMETER_NAME | opcode::EFFECT_NAME if !data.is_null() => {
                let name = if code == opcode::EFFECT_NAME {
                    c"rust-eq"
                } else {
                    c""
                };
                // SAFETY: the host provides room for at least 8 characters.
                unsafe {
                    ptr::copy_nonoverlapping(
                        name.as_ptr(),
                        data.cast::<c_char>(),
                        name.count_bytes() + 1,
                    )
                };
                return 1;
            }
            _ => {}
        }
        0
    }));
    result.unwrap_or(0)
}

unsafe extern "C" fn process(
    effect: *mut Effect,
    inputs: *const *mut f32,
    outputs: *const *mut f32,
    frames: i32,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the host passes the pointer from `VSTPluginMain`, `CHANNELS`
        // valid buffers of `frames` samples each and never calls concurrently.
        // Input and output buffers may be the same, so inputs are read fully
        // before the first output slice exists.
        unsafe {
            let plugin = &mut *effect.cast::<Plugin>();
            let frames = frames.max(0) as usize;
            let mono = &mut plugin.mono;
            mono.clear();
            {
                let left = slice::from_raw_parts(*inputs, frames);
                let right = slice::from_raw_parts(*inputs.add(1), frames);
                // Mono microphones arrive with an empty second channel.
                if right.iter().all(|x| *x == 0.0) {
                    mono.extend_from_slice(left);
                } else {
                    mono.extend(left.iter().zip(right).map(|(l, r)| (l + r) * 0.5));
                }
            }
            if let Some(memory) = memory() {
                plugin
                    .tap
                    .process(&REGISTRY, memory, plugin.sample_rate, now(), mono);
                memory.wake();
            }
            for channel in 0..CHANNELS {
                slice::from_raw_parts_mut(*outputs.add(channel), frames).copy_from_slice(mono);
            }
        }
    }));
}

unsafe extern "C" fn set_parameter(_: *mut Effect, _: i32, _: f32) {}

unsafe extern "C" fn get_parameter(_: *mut Effect, _: i32) -> f32 {
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn layout_matches_the_c_header() {
        assert_eq!(offset_of!(Plugin, effect), 0);
        assert_eq!(offset_of!(Effect, dispatcher), 8);
        assert_eq!(offset_of!(Effect, programs), 40);
        assert_eq!(offset_of!(Effect, flags), 56);
        assert_eq!(offset_of!(Effect, reserved), 64);
        assert_eq!(offset_of!(Effect, object), 96);
        assert_eq!(offset_of!(Effect, unique_id), 112);
        assert_eq!(offset_of!(Effect, process_replacing), 120);
        assert_eq!(size_of::<Effect>(), 192);
    }

    #[test]
    fn passes_audio_through_outside_the_audio_engine() {
        let effect = VSTPluginMain(ptr::null());
        let mut left: Vec<f32> = (0..64).map(|i| i as f32).collect();
        let mut silent = vec![0.0f32; 64];
        let mut out = vec![0.0f32; 64];
        // SAFETY: mimics the host with valid buffers.
        unsafe {
            let inputs = [left.as_mut_ptr(), silent.as_mut_ptr()];
            let outputs = [left.as_mut_ptr(), out.as_mut_ptr()];
            ((*effect).process_replacing)(effect, inputs.as_ptr(), outputs.as_ptr(), 64);
            assert_eq!(left, out);
            assert_eq!(out[63], 63.0);
            ((*effect).dispatcher)(effect, opcode::CLOSE, 0, 0, ptr::null_mut(), 0.0);
        }
    }
}
