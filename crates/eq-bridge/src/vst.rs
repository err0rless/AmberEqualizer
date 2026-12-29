//! The minimal part of the VST 2.4 binary interface that Equalizer APO uses.

use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

use eq_core::{Leveler, Limiter};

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

/// Parameters select what an instance does, see [`crate::MICROPHONE`].
const PARAMETERS: [&str; 2] = [crate::MICROPHONE, crate::LEVELING];

/// The instances that handle one surround stream, two channels each.
///
/// Equalizer APO creates all of them before it prepares the first one.
#[derive(Default)]
struct Group {
    members: AtomicUsize,
    /// Level of each member as the bits of a float.
    power: [AtomicU32; 8],
}

thread_local! {
    /// The group that is being created on this thread.
    static GROUP: RefCell<Option<Arc<Group>>> = const { RefCell::new(None) };
}

/// A place in a [`Group`].
struct Member {
    group: Arc<Group>,
    index: usize,
}

impl Member {
    fn join() -> Self {
        let group = GROUP.with_borrow_mut(|group| group.get_or_insert_default().clone());
        let index = group.members.fetch_add(1, Relaxed);
        Self { group, index }
    }

    /// Highest level of the other members.
    fn others(&self) -> f32 {
        let levels = self.group.power.iter().enumerate();
        levels
            .filter(|(i, _)| *i != self.index)
            .map(|(_, power)| f32::from_bits(power.load(Relaxed)))
            .fold(0.0, f32::max)
    }

    fn publish(&self, power: f32) {
        if let Some(own) = self.group.power.get(self.index) {
            own.store(power.to_bits(), Relaxed);
        }
    }
}

/// What an instance is used for.
enum Role {
    Idle,
    Microphone(Tap),
    /// Amount and, once the sample rate is known, the processors.
    Leveling(f32, Option<(Leveler, Limiter)>),
}

/// The host only knows the pointer to `effect`, hence the fixed layout.
#[repr(C)]
struct Plugin {
    effect: Effect,
    id: usize,
    member: Member,
    role: Role,
    sample_rate: u32,
    buffer: Vec<f32>,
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
    let plugin = Box::new(Plugin {
        effect: Effect {
            magic: MAGIC,
            dispatcher,
            process,
            set_parameter,
            get_parameter,
            programs: 0,
            parameters: PARAMETERS.len() as i32,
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
        id: NEXT_ID.fetch_add(1, Relaxed),
        member: Member::join(),
        role: Role::Idle,
        sample_rate: 48_000,
        buffer: Vec::new(),
    });
    Box::into_raw(plugin).cast()
}

unsafe extern "C" fn dispatcher(
    effect: *mut Effect,
    code: i32,
    index: i32,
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
                let plugin = unsafe { Box::from_raw(plugin) };
                if let (Role::Microphone(mut tap), Some(memory)) = (plugin.role, memory()) {
                    tap.close(&REGISTRY, memory);
                }
            }
            opcode::SET_SAMPLE_RATE if float > 0.0 => {
                GROUP.set(None);
                // SAFETY: the plugin is alive and not processing.
                unsafe { (*plugin).sample_rate = float as u32 };
            }
            opcode::PARAMETER_NAME | opcode::EFFECT_NAME if !data.is_null() => {
                let name = match PARAMETERS.get(index as usize) {
                    Some(name) if code == opcode::PARAMETER_NAME => name,
                    _ => "rust-eq",
                };
                // SAFETY: the host provides room for at least 8 characters and
                // no name is longer than 7.
                unsafe {
                    ptr::copy_nonoverlapping(name.as_ptr(), data.cast(), name.len());
                    data.cast::<u8>().add(name.len()).write(0);
                }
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
            let buffer = &mut plugin.buffer;
            buffer.clear();
            {
                let left = slice::from_raw_parts(*inputs, frames);
                let right = slice::from_raw_parts(*inputs.add(1), frames);
                buffer.extend(left.iter().zip(right).flat_map(|(l, r)| [*l, *r]));
            }
            plugin
                .role
                .process(plugin.sample_rate, &plugin.member, buffer);
            for channel in 0..CHANNELS {
                let output = slice::from_raw_parts_mut(*outputs.add(channel), frames);
                for (y, frame) in output.iter_mut().zip(buffer.chunks_exact(CHANNELS)) {
                    *y = frame[channel];
                }
            }
        }
    }));
}

impl Role {
    /// Processes interleaved stereo in place.
    fn process(&mut self, sample_rate: u32, member: &Member, audio: &mut [f32]) {
        match self {
            Role::Idle => {}
            Role::Leveling(amount, state) => {
                let rate = sample_rate as f32;
                let (leveler, limiter) = state
                    .get_or_insert_with(|| (Leveler::new(rate, *amount), Limiter::new(rate, -0.3)));
                // All channels get the same gain, or sounds would move.
                leveler.process_linked(audio, member.others());
                member.publish(leveler.power());
                limiter.process(audio);
            }
            Role::Microphone(tap) => {
                let Some(memory) = memory() else { return };
                let frames = audio.len() / CHANNELS;
                // Mono microphones arrive with an empty second channel.
                let mono = audio.chunks_exact(CHANNELS).all(|f| f[1] == 0.0);
                for i in 0..frames {
                    let (left, right) = (audio[i * 2], audio[i * 2 + 1]);
                    audio[i] = if mono { left } else { (left + right) * 0.5 };
                }
                tap.process(&REGISTRY, memory, sample_rate, now(), &mut audio[..frames]);
                memory.wake();
                for i in (0..frames).rev() {
                    let sample = audio[i];
                    audio[i * 2..i * 2 + 2].fill(sample);
                }
            }
        }
    }
}

unsafe extern "C" fn set_parameter(effect: *mut Effect, index: i32, value: f32) {
    // SAFETY: the host passes the pointer from `VSTPluginMain` and sets
    // parameters only before it starts processing.
    let plugin = unsafe { &mut *effect.cast::<Plugin>() };
    plugin.role = match PARAMETERS.get(index as usize) {
        Some(&crate::MICROPHONE) if value > 0.0 => Role::Microphone(Tap::new(plugin.id)),
        Some(&crate::LEVELING) if value > 0.0 => Role::Leveling(value, None),
        _ => return,
    };
}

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
    fn leveling_raises_quiet_audio_only() {
        let effect = VSTPluginMain(ptr::null());
        let mut quiet: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.1).sin() * 0.01).collect();
        let mut other = quiet.clone();
        let before = quiet[40_000..].iter().fold(0f32, |p, x| p.max(x.abs()));
        // SAFETY: mimics the host with valid buffers.
        unsafe {
            let mut name = [0u8; 256];
            ((*effect).dispatcher)(
                effect,
                opcode::PARAMETER_NAME,
                1,
                0,
                name.as_mut_ptr().cast(),
                0.0,
            );
            assert_eq!(&name[..6], b"Level\0");
            ((*effect).set_parameter)(effect, 1, 1.0);
            let channels = [quiet.as_mut_ptr(), other.as_mut_ptr()];
            ((*effect).process_replacing)(effect, channels.as_ptr(), channels.as_ptr(), 48_000);
            ((*effect).dispatcher)(effect, opcode::CLOSE, 0, 0, ptr::null_mut(), 0.0);
        }
        let after = quiet[40_000..].iter().fold(0f32, |p, x| p.max(x.abs()));
        assert!(after > before * 4.0, "{before} -> {after}");
        assert_eq!(quiet, other);
    }

    #[test]
    fn surround_channels_share_a_group() {
        // SAFETY: mimics the host, which creates all instances of a stream
        // before it prepares them.
        unsafe {
            let create = || VSTPluginMain(ptr::null());
            let prepare = |effect: *mut Effect| {
                let data = ptr::null_mut();
                ((*effect).dispatcher)(effect, opcode::SET_SAMPLE_RATE, 0, 0, data, 48_000.0);
            };
            let group = |effect: *mut Effect| (*effect.cast::<Plugin>()).member.group.clone();
            let surround = [create(), create()];
            surround.into_iter().for_each(prepare);
            let other = create();
            prepare(other);
            assert!(Arc::ptr_eq(&group(surround[0]), &group(surround[1])));
            assert!(!Arc::ptr_eq(&group(surround[0]), &group(other)));
            for effect in [surround[0], surround[1], other] {
                ((*effect).dispatcher)(effect, opcode::CLOSE, 0, 0, ptr::null_mut(), 0.0);
            }
        }
    }

    #[test]
    fn passes_audio_through_outside_the_audio_engine() {
        let effect = VSTPluginMain(ptr::null());
        let mut left: Vec<f32> = (0..64).map(|i| i as f32).collect();
        let mut silent = vec![0.0f32; 64];
        let mut out = vec![1.0f32; 64];
        // SAFETY: mimics the host with valid buffers.
        unsafe {
            let inputs = [left.as_mut_ptr(), silent.as_mut_ptr()];
            let outputs = [left.as_mut_ptr(), out.as_mut_ptr()];
            ((*effect).set_parameter)(effect, 0, 1.0);
            ((*effect).process_replacing)(effect, inputs.as_ptr(), outputs.as_ptr(), 64);
            ((*effect).dispatcher)(effect, opcode::CLOSE, 0, 0, ptr::null_mut(), 0.0);
        }
        assert!(left.iter().enumerate().all(|(i, x)| *x == i as f32));
        assert_eq!(out, silent);
    }
}
