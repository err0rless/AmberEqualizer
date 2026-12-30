//! Memory layout shared by the plugin and the app.
//!
//! Every slot carries one microphone stream as two single-producer
//! single-consumer rings. Positions count samples since the slot was claimed.
//! `done` also carries the claim, so late results for a previous stream in the
//! same slot are never mistaken for current ones.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};

pub const SLOTS: usize = 4;
pub const RING: usize = 1 << 15;
/// A side that has been silent for this long is considered gone.
pub const TIMEOUT_MS: u64 = 500;

const COUNT_BITS: u32 = 40;
const COUNT_MASK: u64 = (1 << COUNT_BITS) - 1;

/// Belongs to the layout below and to its meaning: raise it with every change. It
/// is part of the name of the memory, so that different versions never meet.
pub const VERSION: u32 = 3;

/// Zeroed memory is a valid empty section.
#[repr(C)]
pub struct Section {
    /// Last sign of life of the app, zero while it does not process audio.
    app_beat: AtomicU64,
    claims: AtomicU64,
    /// When an output last passed by that was asked to prove it.
    checked: AtomicU64,
    /// How often the app was too late for a block, of all streams so far.
    gaps: AtomicU64,
    slots: [Slot; SLOTS],
}

#[repr(C)]
struct Slot {
    /// Identifies the current stream, zero if the slot is free.
    claim: AtomicU64,
    beat: AtomicU64,
    sample_rate: AtomicU64,
    sent: AtomicU64,
    done: AtomicU64,
    /// Samples between input and output, without those that the app adds.
    delay: AtomicU64,
    input: [AtomicU32; RING],
    output: [AtomicU32; RING],
}

fn alive(beat: &AtomicU64, now: u64) -> bool {
    let beat = beat.load(Acquire);
    beat != 0 && now.saturating_sub(beat) < TIMEOUT_MS
}

fn write(ring: &[AtomicU32; RING], at: u64, samples: &[f32]) {
    for (i, x) in samples.iter().enumerate() {
        ring[(at as usize + i) % RING].store(x.to_bits(), Relaxed);
    }
}

fn read(ring: &[AtomicU32; RING], at: u64, samples: &mut [f32]) {
    for (i, x) in samples.iter_mut().enumerate() {
        *x = f32::from_bits(ring[(at as usize + i) % RING].load(Relaxed));
    }
}

/// Clears the output that nobody will calculate, as the ring still holds
/// older audio there. The plugin never looks back further than this.
fn silence(slot: &Slot, from: u64, to: u64) {
    for at in from.max(to.saturating_sub(RING as u64 / 4))..to {
        slot.output[at as usize % RING].store(0, Relaxed);
    }
}

impl Section {
    /// An empty section on the heap.
    #[cfg(test)]
    pub fn boxed() -> Box<Self> {
        let layout = std::alloc::Layout::new::<Self>();
        // SAFETY: the layout is not empty and matches `Box<Self>`. All fields
        // are atomics, for which zero is valid.
        unsafe { Box::from_raw(std::alloc::alloc_zeroed(layout).cast()) }
    }

    pub fn app_alive(&self, now: u64) -> bool {
        alive(&self.app_beat, now)
    }

    pub fn beat_app(&self, now: u64) {
        self.app_beat.store(now.max(1), Release);
    }

    /// Announces that the app stops processing, so that the plugin switches to
    /// the unprocessed signal without waiting for the timeout.
    pub fn retire_app(&self) {
        self.app_beat.store(0, Release);
    }

    pub fn count_gap(&self) {
        self.gaps.fetch_add(1, Relaxed);
    }

    pub fn gaps(&self) -> u64 {
        self.gaps.load(Relaxed)
    }

    pub fn mark_checked(&self, now: u64) {
        self.checked.store(now, Relaxed);
    }

    /// The last [`mark_checked`](Self::mark_checked), or zero.
    pub fn last_check(&self) -> u64 {
        self.checked.load(Relaxed)
    }
}

/// The plugin's end of a slot.
#[derive(Clone, Copy)]
pub struct Sender {
    slot: usize,
    claim: u64,
    sent: u64,
}

impl Sender {
    /// Takes a slot that is free or whose owner disappeared.
    pub fn claim(section: &Section, sample_rate: u32, now: u64) -> Option<Self> {
        for (index, slot) in section.slots.iter().enumerate() {
            let old = slot.claim.load(Acquire);
            if old != 0 && alive(&slot.beat, now) {
                continue;
            }
            // 24 bits fit next to the count in `done`; zero means free.
            let claim = section.claims.fetch_add(1, AcqRel) % ((1 << 24) - 1) + 1;
            if slot
                .claim
                .compare_exchange(old, claim, AcqRel, Relaxed)
                .is_err()
            {
                continue;
            }
            // The slot is ours now. The app ignores it until the rate is set.
            slot.sample_rate.store(0, Release);
            slot.sent.store(0, Release);
            slot.beat.store(now, Release);
            slot.sample_rate.store(sample_rate as u64, Release);
            return Some(Self {
                slot: index,
                claim,
                sent: 0,
            });
        }
        None
    }

    /// False if another stream took the slot because this one paused.
    pub fn owns(&self, section: &Section) -> bool {
        section.slots[self.slot].claim.load(Acquire) == self.claim
    }

    pub fn send(&mut self, section: &Section, samples: &[f32], now: u64) {
        let slot = &section.slots[self.slot];
        write(&slot.input, self.sent, samples);
        self.sent += samples.len() as u64;
        slot.beat.store(now, Release);
        slot.sent.store(self.sent, Release);
    }

    /// Tells the app about the delay of the output.
    pub fn announce_delay(&self, section: &Section, delay: u64) {
        section.slots[self.slot].delay.store(delay, Relaxed);
    }

    /// Reads the unprocessed samples that end `delay` before the newest one.
    pub fn original(&self, section: &Section, delay: u64, out: &mut [f32]) {
        self.read(&section.slots[self.slot].input, delay, out);
    }

    /// Like `original` for the processed signal. Returns false if the app has
    /// not finished it yet.
    pub fn processed(&self, section: &Section, delay: u64, out: &mut [f32]) -> bool {
        let ready = self.is_ready(section, delay);
        if ready {
            self.read(&section.slots[self.slot].output, delay, out);
        }
        ready
    }

    /// Whether the app has finished everything that is older than `delay`.
    pub fn is_ready(&self, section: &Section, delay: u64) -> bool {
        let done = section.slots[self.slot].done.load(Acquire);
        done >> COUNT_BITS == self.claim && (done & COUNT_MASK) + delay >= self.sent
    }

    fn read(&self, ring: &[AtomicU32; RING], delay: u64, out: &mut [f32]) {
        let missing = (delay + out.len() as u64).saturating_sub(self.sent) as usize;
        let missing = missing.min(out.len());
        let (before, available) = out.split_at_mut(missing);
        before.fill(0.0);
        if !available.is_empty() {
            read(ring, self.sent - delay - available.len() as u64, available);
        }
    }

    pub fn release(self, section: &Section) {
        if !self.owns(section) {
            return;
        }
        let slot = &section.slots[self.slot];
        // The next owner must not look alive before it has set up the slot.
        slot.beat.store(0, Release);
        let _ = slot.claim.compare_exchange(self.claim, 0, AcqRel, Relaxed);
    }
}

/// The app's end of a slot.
pub struct Receiver {
    slot: usize,
    claim: u64,
    sample_rate: u32,
    received: u64,
    returned: u64,
}

impl Receiver {
    /// Looks for a stream in `slot` that is alive.
    pub fn open(section: &Section, slot: usize, now: u64) -> Option<Self> {
        let index = slot;
        let slot = &section.slots[index];
        let claim = slot.claim.load(Acquire);
        let sample_rate = slot.sample_rate.load(Acquire) as u32;
        if claim == 0 || sample_rate == 0 || !alive(&slot.beat, now) {
            return None;
        }
        // Start with the newest audio, older parts are already overdue.
        let sent = slot.sent.load(Acquire);
        if slot.sample_rate.load(Acquire) as u32 != sample_rate {
            // Another stream is just taking the slot.
            return None;
        }
        let done = slot.done.load(Acquire);
        let done = if done >> COUNT_BITS == claim {
            done & COUNT_MASK
        } else {
            0
        };
        silence(slot, done, sent);
        Some(Self {
            slot: index,
            claim,
            sample_rate,
            received: sent,
            returned: sent,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The delay that the exchange adds, in seconds.
    pub fn delay(&self, section: &Section) -> f32 {
        section.slots[self.slot].delay.load(Relaxed) as f32 / self.sample_rate as f32
    }

    pub fn is_alive(&self, section: &Section, now: u64) -> bool {
        let slot = &section.slots[self.slot];
        slot.claim.load(Acquire) == self.claim && alive(&slot.beat, now)
    }

    /// Appends new microphone samples. After a long stall the backlog is
    /// skipped; the return value is then false and the stream restarts.
    pub fn receive(&mut self, section: &Section, samples: &mut Vec<f32>) -> bool {
        let slot = &section.slots[self.slot];
        let sent = slot.sent.load(Acquire);
        let Some(new) = sent.checked_sub(self.received) else {
            // Opened while the slot changed its owner. Start again.
            self.received = sent;
            self.returned = sent;
            return false;
        };
        if new > RING as u64 / 4 {
            silence(slot, self.returned, sent);
            self.received = sent;
            self.returned = sent;
            return false;
        }
        let start = samples.len();
        samples.resize(start + new as usize, 0.0);
        read(&slot.input, self.received, &mut samples[start..]);
        self.received = sent;
        true
    }

    /// Hands back processed samples, in order and one for one.
    pub fn send_back(&mut self, section: &Section, samples: &[f32]) {
        let slot = &section.slots[self.slot];
        write(&slot.output, self.returned, samples);
        self.returned += samples.len() as u64;
        slot.done.store(
            self.claim << COUNT_BITS | (self.returned & COUNT_MASK),
            Release,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_belongs_to_the_version() {
        let layout = (VERSION, SLOTS, RING, size_of::<Section>());
        assert_eq!(layout, (3, 4, 32_768, 1_048_800));
    }

    #[test]
    fn audio_makes_the_round_trip() {
        let section = Section::boxed();
        let mut tx = Sender::claim(&section, 48_000, 10).unwrap();
        let mut rx = Receiver::open(&section, 0, 10).unwrap();
        let mut heard = Vec::new();
        for block in 0..500u32 {
            let input: Vec<f32> = (0..480).map(|i| (block * 480 + i) as f32).collect();
            tx.send(&section, &input, 10);
            let mut audio = Vec::new();
            assert!(rx.receive(&section, &mut audio));
            audio.iter_mut().for_each(|x| *x = -*x);
            rx.send_back(&section, &audio);
            let mut out = [0.0; 480];
            assert!(tx.processed(&section, 480, &mut out));
            heard.extend(out);
        }
        for (i, x) in heard.iter().enumerate() {
            assert_eq!(*x, -(i.saturating_sub(480) as f32));
        }
    }

    #[test]
    fn slots_are_reused_only_when_abandoned() {
        let section = Section::boxed();
        let first: Vec<Sender> = (0..SLOTS)
            .map(|_| Sender::claim(&section, 48_000, 1).unwrap())
            .collect();
        assert!(Sender::claim(&section, 48_000, 2).is_none());
        let old = Receiver::open(&section, 1, 2).unwrap();
        first[1].release(&section);
        let new = Sender::claim(&section, 44_100, 2).unwrap();
        assert_eq!(new.slot, 1);
        assert!(!old.is_alive(&section, 2));
        assert!(Sender::claim(&section, 48_000, 2 + TIMEOUT_MS).is_some());
    }

    #[test]
    fn results_of_a_previous_stream_are_ignored() {
        let section = Section::boxed();
        let mut a = Sender::claim(&section, 48_000, 1).unwrap();
        let mut rx = Receiver::open(&section, 0, 1).unwrap();
        a.send(&section, &[1.0; 100], 1);
        a.release(&section);
        let mut b = Sender::claim(&section, 48_000, 1).unwrap();
        b.send(&section, &[2.0; 100], 1);
        rx.send_back(&section, &[9.0; 100]);
        assert!(!b.processed(&section, 0, &mut [0.0; 100]));
    }

    #[test]
    fn a_long_stall_skips_the_backlog() {
        let section = Section::boxed();
        let mut tx = Sender::claim(&section, 48_000, 1).unwrap();
        let mut rx = Receiver::open(&section, 0, 1).unwrap();
        for _ in 0..100 {
            tx.send(&section, &[1.0; 480], 1);
        }
        let mut audio = Vec::new();
        assert!(!rx.receive(&section, &mut audio));
        assert!(audio.is_empty());
        tx.send(&section, &[1.0; 480], 1);
        assert!(rx.receive(&section, &mut audio));
        assert_eq!(audio.len(), 480);
    }

    #[test]
    fn a_restarted_filter_never_returns_old_audio() {
        let section = Section::boxed();
        section.slots[0]
            .output
            .iter()
            .for_each(|x| x.store(9f32.to_bits(), Relaxed));
        let mut tx = Sender::claim(&section, 48_000, 1).unwrap();
        for _ in 0..50 {
            tx.send(&section, &[1.0; 480], 1);
        }
        let mut rx = Receiver::open(&section, 0, 1).unwrap();
        for _ in 0..5 {
            tx.send(&section, &[1.0; 480], 1);
            let mut audio = Vec::new();
            rx.receive(&section, &mut audio);
            rx.send_back(&section, &audio);
            let mut out = [0.0; 480];
            assert!(tx.processed(&section, 960, &mut out));
            assert!(out.iter().all(|x| *x == 0.0 || *x == 1.0));
        }
    }

    #[test]
    fn a_receiver_opened_too_early_recovers() {
        let section = Section::boxed();
        let mut tx = Sender::claim(&section, 48_000, 1).unwrap();
        let mut rx = Receiver::open(&section, 0, 1).unwrap();
        rx.received = 5000;
        tx.send(&section, &[1.0; 480], 1);
        assert!(!rx.receive(&section, &mut Vec::new()));
        tx.send(&section, &[1.0; 480], 1);
        let mut audio = Vec::new();
        assert!(rx.receive(&section, &mut audio));
        assert_eq!(audio.len(), 480);
    }
}
