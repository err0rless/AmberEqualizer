//! The minimal part of the VST 2.4 binary interface that Equalizer APO uses.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::dynamics;
use crate::role::{CHANNELS, Dynamic, Group, Leveling, Member, Microphone, Role};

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

mod opcode {
    pub const CLOSE: i32 = 1;
    pub const PARAMETER_NAME: i32 = 8;
    pub const SET_SAMPLE_RATE: i32 = 10;
    pub const SET_BLOCK_SIZE: i32 = 11;
    /// Processing starts (one) or ends (zero).
    pub const SWITCH: i32 = 12;
    pub const EFFECT_NAME: i32 = 45;
}

/// Parameters select what an instance does, see [`crate::MICROPHONE`]. Those of
/// [`dynamics`] follow.
const PARAMETERS: [&str; 3] = [crate::MICROPHONE, crate::LEVELING, crate::CHECK];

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
            parameters: (PARAMETERS.len() + dynamics::COUNT) as i32,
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
    value: isize,
    data: *mut c_void,
    float: f32,
) -> isize {
    let plugin = effect.cast::<Plugin>();
    let result = catch_unwind(AssertUnwindSafe(|| {
        match code {
            opcode::CLOSE => {
                // SAFETY: the host passes the pointer from `VSTPluginMain` and
                // does not use it after closing.
                drop(unsafe { Box::from_raw(plugin) });
            }
            opcode::SET_SAMPLE_RATE if float > 0.0 => {
                Group::complete();
                // SAFETY: the plugin is alive and not processing.
                unsafe { (*plugin).sample_rate = float as u32 };
            }
            // What needs memory or time belongs here and not into `process`, which
            // has to be quick. A host that leaves these calls out still works.
            opcode::SET_BLOCK_SIZE if (1..=1 << 20).contains(&value) => {
                // SAFETY: as above.
                let buffer = unsafe { &mut (*plugin).buffer };
                buffer.reserve(value as usize * CHANNELS);
            }
            opcode::SWITCH if value == 1 => {
                // SAFETY: as above.
                let plugin = unsafe { &mut *plugin };
                plugin.role.prepare(plugin.sample_rate);
            }
            opcode::PARAMETER_NAME | opcode::EFFECT_NAME if !data.is_null() => {
                let name = match index as usize {
                    _ if code != opcode::PARAMETER_NAME => None,
                    index if index < PARAMETERS.len() => Some(PARAMETERS[index].to_string()),
                    index => dynamics::name(index - PARAMETERS.len()),
                };
                let name = name.unwrap_or_else(|| "rust-eq".into());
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
    let result = catch_unwind(AssertUnwindSafe(|| {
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
    if result.is_err() {
        // It would probably fail again with every block.
        // SAFETY: as above.
        contain(|| unsafe { (*effect.cast::<Plugin>()).role = Role::Idle });
    }
}

/// A panic must not end the process, which plays all sound of the computer.
fn contain(action: impl FnOnce()) {
    let _ = catch_unwind(AssertUnwindSafe(action));
}

unsafe extern "C" fn set_parameter(effect: *mut Effect, index: i32, value: f32) {
    // SAFETY: the host passes the pointer from `VSTPluginMain` and sets
    // parameters only before it starts processing.
    let plugin = unsafe { &mut *effect.cast::<Plugin>() };
    contain(|| plugin.set(index, value));
}

impl Plugin {
    fn set(&mut self, index: i32, value: f32) {
        self.role = match PARAMETERS.get(index as usize) {
            Some(&crate::MICROPHONE) if value > 0.0 => Role::Microphone(Microphone::new(self.id)),
            Some(&crate::CHECK) if value > 0.0 => Role::Check(None),
            Some(&crate::LEVELING) if value > 0.0 => Role::Leveling(Leveling::new(value)),
            Some(_) => return,
            None => {
                if !matches!(self.role, Role::Dynamic(_)) {
                    self.role = Role::Dynamic(Dynamic::default());
                }
                if let Role::Dynamic(dynamic) = &mut self.role {
                    let index = (index as usize).wrapping_sub(PARAMETERS.len());
                    dynamics::set(&mut dynamic.bands, index, value);
                }
                return;
            }
        };
    }
}

unsafe extern "C" fn get_parameter(_: *mut Effect, _: i32) -> f32 {
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use eq_core::Band;
    use std::mem::offset_of;
    use std::sync::Arc;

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
            for (code, value) in [(opcode::SET_BLOCK_SIZE, 48_000), (opcode::SWITCH, 1)] {
                ((*effect).dispatcher)(effect, code, 0, value, ptr::null_mut(), 0.0);
            }
            let channels = [quiet.as_mut_ptr(), other.as_mut_ptr()];
            ((*effect).process_replacing)(effect, channels.as_ptr(), channels.as_ptr(), 48_000);
            ((*effect).dispatcher)(effect, opcode::CLOSE, 0, 0, ptr::null_mut(), 0.0);
        }
        let after = quiet[40_000..].iter().fold(0f32, |p, x| p.max(x.abs()));
        assert!(after > before * 4.0, "{before} -> {after}");
        assert_eq!(quiet, other);
    }

    #[test]
    fn dynamic_bands_lower_loud_audio_only() {
        let band = Band::peak(1000.0, -9.0, 1.0).with_threshold(-30.0);
        let text = dynamics::parameters(&[band]);
        let words: Vec<&str> = text.split(' ').collect();
        let change = |level: f32| {
            let effect = VSTPluginMain(ptr::null());
            let mut left: Vec<f32> = (0..48_000)
                .map(|i| (i as f32 * std::f32::consts::TAU / 48.0).sin() * level)
                .collect();
            let mut right = left.clone();
            // SAFETY: mimics the host with valid buffers.
            unsafe {
                for index in 0..(*effect).parameters {
                    let mut name = [0u8; 256];
                    let data = name.as_mut_ptr().cast();
                    ((*effect).dispatcher)(effect, opcode::PARAMETER_NAME, index, 0, data, 0.0);
                    let name = std::ffi::CStr::from_bytes_until_nul(&name).unwrap();
                    let value = words.chunks(2).find(|w| w[0] == name.to_str().unwrap());
                    if let Some(value) = value {
                        ((*effect).set_parameter)(effect, index, value[1].parse().unwrap());
                    }
                }
                ((*effect).dispatcher)(effect, opcode::SWITCH, 0, 1, ptr::null_mut(), 0.0);
                let channels = [left.as_mut_ptr(), right.as_mut_ptr()];
                ((*effect).process_replacing)(effect, channels.as_ptr(), channels.as_ptr(), 48_000);
                ((*effect).dispatcher)(effect, opcode::CLOSE, 0, 0, ptr::null_mut(), 0.0);
            }
            assert_eq!(left, right);
            let peak = left[40_000..].iter().fold(0f32, |p, x| p.max(x.abs()));
            20.0 * (peak / level).log10()
        };
        assert!(change(0.01).abs() < 0.1);
        assert!((change(0.5) + 9.0).abs() < 0.1);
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
