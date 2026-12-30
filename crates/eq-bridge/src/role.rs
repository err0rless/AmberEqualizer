//! What a plugin instance does with the sound, independent of the plugin interface.

use std::cell::{OnceCell, RefCell};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use eq_core::{Band, Dynamics, Leveler, Limiter, MAX_BANDS, remove_invalid};

use crate::shared::{Memory, now};
use crate::stream::{Registry, Tap};

/// Channels of one instance, interleaved.
pub const CHANNELS: usize = 2;

static REGISTRY: Registry = Registry::new();

/// The memory of all microphones of this process. It goes away with the last one,
/// because Windows may unload the library then.
///
/// Connects only inside the audio engine. The Equalizer APO editor also loads
/// plugins to draw curves and must not disturb the microphone.
fn memory() -> Option<Arc<Memory>> {
    static MEMORY: Mutex<Weak<Memory>> = Mutex::new(Weak::new());
    let mut shared = MEMORY.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(memory) = shared.upgrade() {
        return Some(memory);
    }
    let program = std::env::current_exe().ok()?;
    let name = program.file_name()?.to_str()?;
    let scope = if name.eq_ignore_ascii_case("audiodg.exe") {
        "Global"
    } else {
        std::env::var_os("RUST_EQ_BRIDGE_TEST")?;
        "Local"
    };
    let memory = Arc::new(Memory::create(scope).ok()?);
    *shared = Arc::downgrade(&memory);
    Some(memory)
}

/// What an instance is used for.
pub enum Role {
    Idle,
    Microphone(Microphone),
    Leveling(Leveling),
    Dynamic(Dynamic),
    /// Shows the app that the sound of an output gets here.
    Check(Option<Arc<Memory>>),
}

impl Role {
    /// Does what takes time before the sound starts.
    pub fn prepare(&mut self, sample_rate: u32) {
        match self {
            Role::Idle => {}
            Role::Check(connection) => *connection = memory(),
            Role::Microphone(microphone) => {
                microphone.memory.get_or_init(memory);
            }
            Role::Leveling(leveling) => {
                leveling.processors(sample_rate);
            }
            Role::Dynamic(dynamic) => {
                dynamic.processor(sample_rate);
            }
        }
    }

    /// Processes interleaved stereo in place.
    pub fn process(&mut self, sample_rate: u32, member: &Member, audio: &mut [f32]) {
        match self {
            Role::Idle => {}
            Role::Check(connection) => {
                if let Some(memory) = connection {
                    memory.mark_checked(now());
                }
            }
            Role::Microphone(microphone) => microphone.process(sample_rate, audio),
            Role::Leveling(leveling) => leveling.process(sample_rate, member, audio),
            Role::Dynamic(dynamic) => dynamic.process(sample_rate, member, audio),
        }
    }
}

/// Exchanges the microphone with the app.
pub struct Microphone {
    tap: Tap,
    memory: OnceCell<Option<Arc<Memory>>>,
}

impl Microphone {
    /// `id` is different for every instance.
    pub fn new(id: usize) -> Self {
        Self {
            tap: Tap::new(id),
            memory: OnceCell::new(),
        }
    }

    fn process(&mut self, sample_rate: u32, audio: &mut [f32]) {
        let Some(memory) = self.memory.get_or_init(memory).as_deref() else {
            return;
        };
        remove_invalid(audio);
        let frames = to_mono(audio);
        self.tap
            .process(&REGISTRY, memory, sample_rate, now(), &mut audio[..frames]);
        memory.wake();
        to_stereo(audio);
    }
}

/// Mixes the channels into the first half and returns its length.
fn to_mono(audio: &mut [f32]) -> usize {
    let frames = audio.len() / CHANNELS;
    // Mono microphones arrive with an empty second channel.
    let mono = audio.chunks_exact(CHANNELS).all(|f| f[1] == 0.0);
    for i in 0..frames {
        let (left, right) = (audio[i * 2], audio[i * 2 + 1]);
        audio[i] = if mono { left } else { (left + right) * 0.5 };
    }
    frames
}

/// Copies the first half to both channels.
fn to_stereo(audio: &mut [f32]) {
    for i in (0..audio.len() / CHANNELS).rev() {
        let sample = audio[i];
        audio[i * 2..i * 2 + 2].fill(sample);
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        if let Some(Some(memory)) = self.memory.get() {
            self.tap.close(&REGISTRY, memory);
        }
    }
}

/// Raises quiet sounds on an output.
pub struct Leveling {
    amount: f32,
    /// Present once the sample rate is known.
    processors: Option<(Leveler, Limiter)>,
}

impl Leveling {
    pub fn new(amount: f32) -> Self {
        Self {
            amount,
            processors: None,
        }
    }

    fn processors(&mut self, sample_rate: u32) -> &mut (Leveler, Limiter) {
        let rate = sample_rate as f32;
        self.processors
            .get_or_insert_with(|| (Leveler::new(rate, self.amount), Limiter::new(rate)))
    }

    fn process(&mut self, sample_rate: u32, member: &Member, audio: &mut [f32]) {
        let (leveler, limiter) = self.processors(sample_rate);
        // Channels with gains of their own would move sounds. When one becomes loud,
        // the others follow a block later.
        leveler.process_linked(audio, member.others());
        member.publish(leveler.power());
        limiter.process(audio);
    }
}

/// Applies bands whose gain depends on the sound.
#[derive(Default)]
pub struct Dynamic {
    pub bands: Vec<Band>,
    /// Present once the sample rate is known.
    processor: Option<Dynamics>,
}

impl Dynamic {
    fn processor(&mut self, sample_rate: u32) -> &mut Dynamics {
        self.processor
            .get_or_insert_with(|| Dynamics::new(sample_rate as f32, &self.bands))
    }

    fn process(&mut self, sample_rate: u32, member: &Member, audio: &mut [f32]) {
        let processor = self.processor(sample_rate);
        // As with the leveling.
        processor.process(audio, |band| member.others_around(band));
        for (band, power) in processor.powers().enumerate() {
            member.publish_around(band, power);
        }
    }
}

/// The instances that handle one surround stream, two channels each.
///
/// Equalizer APO creates all of them before it prepares the first one.
#[derive(Default)]
pub struct Group {
    members: AtomicUsize,
    /// Level of each member as the bits of a float.
    power: [AtomicU32; 8],
    /// The same around each dynamic band.
    around: [[AtomicU32; MAX_BANDS]; 8],
}

thread_local! {
    /// The group that is being created on this thread.
    static GROUP: RefCell<Option<Arc<Group>>> = const { RefCell::new(None) };
}

impl Group {
    /// The next instance belongs to another stream.
    pub fn complete() {
        GROUP.set(None);
    }
}

/// A place in a [`Group`].
pub struct Member {
    pub group: Arc<Group>,
    index: usize,
}

impl Member {
    pub fn join() -> Self {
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

    /// Highest level of the other members around a dynamic band.
    fn others_around(&self, band: usize) -> f32 {
        let levels = self.group.around.iter().enumerate();
        levels
            .filter(|(i, _)| *i != self.index)
            .filter_map(|(_, powers)| powers.get(band))
            .map(|power| f32::from_bits(power.load(Relaxed)))
            .fold(0.0, f32::max)
    }

    fn publish_around(&self, band: usize, power: f32) {
        let own = self.group.around.get(self.index);
        if let Some(own) = own.and_then(|powers| powers.get(band)) {
            own.store(power.to_bits(), Relaxed);
        }
    }

    fn publish(&self, power: f32) {
        if let Some(own) = self.group.power.get(self.index) {
            own.store(power.to_bits(), Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_channel_of_a_microphone_keeps_its_level() {
        let through = |mut audio: Vec<f32>| {
            assert_eq!(to_mono(&mut audio), 2);
            to_stereo(&mut audio);
            audio
        };
        assert_eq!(through(vec![0.5, 0.0, 0.2, 0.0]), [0.5, 0.5, 0.2, 0.2]);
        assert_eq!(
            through(vec![0.5, 0.25, 0.5, 0.0]),
            [0.375, 0.375, 0.25, 0.25]
        );
    }
}
