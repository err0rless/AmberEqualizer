//! Decides how long a stream waits for the app, and notices when that is too short.

/// The app is woken for every block, but its filter works in steps of 10 ms and needs
/// a few milliseconds for each. So it gets at least this part of a second.
const SHORTEST_WAIT: u32 = 100;
/// If more time would have saved sound twice within this time, the app gets it.
const PATIENCE_MS: u64 = 60_000;

pub struct Lateness {
    sample_rate: u32,
    /// Time the app has to return a block, in samples.
    delay: usize,
    /// It gets twice as much as usual.
    extended: bool,
    /// Whether the app has delivered since the stream started or went on.
    delivers: bool,
    gap: Gap,
    /// When more time would last have helped.
    last_miss: Option<u64>,
}

/// Whether the app is late.
#[derive(Clone, Copy)]
enum Gap {
    No,
    /// So far by less than the time it could still get. Holds the samples since the
    /// gap started or was last counted as a miss.
    Short(usize),
    /// It hangs or starts again. More time would not help.
    Long,
}

/// What a block has shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// Nothing new.
    Fine,
    /// The app is late from now on.
    NewGap,
    /// The delay has become longer, and with it the app is in time.
    MoreTime,
}

impl Lateness {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            delay: 0,
            extended: false,
            delivers: false,
            gap: Gap::No,
            last_miss: None,
        }
    }

    /// Samples between input and output.
    pub fn delay(&self) -> usize {
        self.delay
    }

    /// The delay that would come next.
    pub fn longer(&self, block: usize) -> usize {
        self.delay + self.wait(block)
    }

    /// The usual time for the app, in whole blocks. One is enough if it is not short.
    /// An empty block has none and must not get here.
    fn wait(&self, block: usize) -> usize {
        let shortest = self.sample_rate.div_ceil(SHORTEST_WAIT) as usize;
        shortest.div_ceil(block) * block
    }

    /// Waits at least as long as the app needs for blocks of this length. Never goes
    /// back: that would skip sound.
    pub fn allow(&mut self, block: usize) {
        let times = if self.extended { 2 } else { 1 };
        self.delay = self.delay.max(self.wait(block) * times);
    }

    /// The app has to deliver first before it can be late.
    pub fn expect_nothing(&mut self) {
        self.delivers = false;
        self.gap = Gap::No;
    }

    /// Call it after every block. `ready` tells whether the app is in time and
    /// `arrived` whether it would be with the [`longer`](Self::longer) delay.
    pub fn judge(&mut self, block: usize, ready: bool, arrived: bool, now: u64) -> Verdict {
        self.delivers |= ready;
        if !self.delivers {
            return Verdict::Fine;
        }
        let missed;
        (self.gap, missed) = match self.gap {
            before if ready => (Gap::No, matches!(before, Gap::Short(_))),
            Gap::No => {
                self.gap = Gap::Short(0);
                return Verdict::NewGap;
            }
            // Being late all the time counts again and again.
            Gap::Short(since) if arrived => match since + block {
                late if late >= self.wait(block) => (Gap::Short(0), true),
                late => (Gap::Short(late), false),
            },
            _ => (Gap::Long, false),
        };
        if !missed || self.extended {
            return Verdict::Fine;
        }
        let last = self.last_miss.replace(now);
        self.extended = last.is_some_and(|last| now.saturating_sub(last) < PATIENCE_MS);
        if !self.extended {
            return Verdict::Fine;
        }
        // Not less if earlier blocks were longer.
        self.delay = self.longer(block);
        self.gap = Gap::No;
        Verdict::MoreTime
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_gets_at_least_10_ms() {
        for (rate, block, delay) in [
            (48_000, 128, 512),
            (48_000, 240, 480),
            (48_000, 480, 480),
            (44_100, 441, 441),
            (48_000, 1024, 1024),
            (96_000, 480, 960),
        ] {
            let mut lateness = Lateness::new(rate);
            lateness.allow(block);
            assert_eq!(lateness.delay(), delay);
            assert_eq!(lateness.longer(block), delay * 2);
        }
    }

    #[test]
    fn two_misses_within_a_minute_earn_more_time() {
        let judge = |pause: u64| {
            let mut lateness = Lateness::new(48_000);
            lateness.allow(480);
            let mut verdicts = Vec::new();
            for now in [1000, 1000 + pause] {
                assert_eq!(lateness.judge(480, true, true, now), Verdict::Fine);
                assert_eq!(lateness.judge(480, false, false, now), Verdict::NewGap);
                verdicts.push(lateness.judge(480, true, true, now));
            }
            (verdicts[0], verdicts[1], lateness.delay())
        };
        assert_eq!(judge(PATIENCE_MS), (Verdict::Fine, Verdict::Fine, 480));
        let sooner = (Verdict::Fine, Verdict::MoreTime, 960);
        assert_eq!(judge(PATIENCE_MS - 1), sooner);
    }

    #[test]
    fn longer_blocks_before_do_not_take_the_time_away() {
        let mut lateness = Lateness::new(48_000);
        lateness.allow(1024);
        lateness.allow(480);
        lateness.judge(480, true, true, 1000);
        let verdicts = [(); 3].map(|()| lateness.judge(480, false, true, 1000));
        let expected = [Verdict::NewGap, Verdict::Fine, Verdict::MoreTime];
        assert_eq!(verdicts, expected);
        assert_eq!(lateness.delay(), 1024 + 480);
    }

    #[test]
    fn an_app_that_never_delivered_is_not_late() {
        let mut lateness = Lateness::new(48_000);
        lateness.allow(480);
        for _ in 0..10 {
            assert_eq!(lateness.judge(480, false, true, 1000), Verdict::Fine);
        }
        assert_eq!(lateness.delay(), 480);
    }
}
