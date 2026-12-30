//! Finds out whether there is a newer version. The user installs it by hand.

use std::sync::mpsc::{Receiver, TryRecvError};

use super::*;

/// Seconds. The start has more important things to do.
const FIRST: f64 = 10.0;
const INTERVAL: f64 = 24.0 * 3600.0;
/// The PC may have been offline.
const RETRY: f64 = 3600.0;

pub(super) struct Updates {
    /// The answer that is on its way, without a number if it has failed.
    asked: Option<Receiver<Option<u32>>>,
    ask_at: f64,
    /// The latest one that is known.
    latest: Option<u32>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            asked: None,
            ask_at: FIRST,
            latest: None,
        }
    }
}

impl App {
    pub(super) fn look_for_updates(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let updates = &mut self.updates;
        if !self.model.session.looks_for_updates {
            // It asks at once when it is turned on again.
            *updates = Updates {
                ask_at: updates.ask_at.min(FIRST),
                ..Updates::default()
            };
            return;
        }
        if let Some(asked) = &updates.asked {
            let answer = match asked.try_recv() {
                Err(TryRecvError::Empty) => return,
                answer => answer.ok().flatten(),
            };
            updates.asked = None;
            updates.latest = answer.or(updates.latest);
            let wait = if answer.is_some() { INTERVAL } else { RETRY };
            updates.ask_at = now + wait;
        } else if now >= updates.ask_at {
            updates.asked = Some(self.backend.ask_for_version());
        }
    }

    /// The number of a version that the user doesn't have yet.
    pub(super) fn update(&self) -> Option<u32> {
        let own = crate::updates::own_version();
        self.updates.latest.filter(|latest| *latest > own)
    }
}
