//! Finds out whether there is a newer version, and installs it when the user wants it.

use std::sync::mpsc::{Receiver, TryRecvError};

use super::*;
use crate::backend::Update;
use crate::ui::settings::{Offer, OfferStep, Search};
use crate::updates::{Release, own_version};

/// Seconds. The start has more important things to do.
const FIRST: f64 = 10.0;
const INTERVAL: f64 = 24.0 * 3600.0;
/// The PC may have been offline.
const RETRY: f64 = 3600.0;
/// Frames of a new version until it counts as working.
const PROOF: u8 = 3;

pub(super) struct Updates {
    /// The answer that is on its way, empty if it has failed.
    asked: Option<Receiver<Option<Release>>>,
    ask_at: f64,
    /// The user wants to know now, even if the app does not look by itself.
    by_hand: bool,
    /// That didn't work.
    has_failed: bool,
    /// The latest one that is known.
    latest: Option<Release>,
    step: Step,
    /// Frames until the version before this one hears that this one works.
    proof: Option<u8>,
}

#[derive(Default)]
enum Step {
    #[default]
    Idle,
    Fetching(Box<dyn Update>),
    /// It waits until the user has finished something.
    Fetched,
    Failed(String),
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            asked: None,
            ask_at: FIRST,
            by_hand: false,
            has_failed: false,
            latest: None,
            step: Step::Idle,
            proof: None,
        }
    }
}

impl Updates {
    /// A version that the user doesn't have yet.
    fn newer(&self) -> Option<Release> {
        self.latest.filter(|l| l.version > own_version())
    }

    /// What is known about a newer version.
    pub(super) fn search(&self) -> Search {
        if self.asked.is_some() {
            Search::Running
        } else if self.has_failed {
            Search::Failed
        } else if self.latest.is_some() && self.newer().is_none() {
            Search::Nothing
        } else {
            Search::Idle
        }
    }

    /// What the settings show about it. `is_heard` says that a restart would be noticed.
    pub(super) fn offer(&self, is_playing: bool, is_heard: bool) -> Option<Offer<'_>> {
        let release = self.newer()?;
        Some(Offer {
            version: release.version,
            size: release.size,
            step: match &self.step {
                Step::Idle => OfferStep::New,
                Step::Fetching(fetching) => OfferStep::Downloading(fetching.done()),
                Step::Fetched => OfferStep::Waiting,
                Step::Failed(problem) => OfferStep::Failed(problem),
            },
            is_playing,
            is_heard,
        })
    }
}

/// How the last update went.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AfterUpdate {
    /// This is the new version.
    Updated,
    /// This is the old one again.
    Restored,
}

impl App {
    /// Tells the user, and later the version before this one, that the app has started.
    pub fn start_after_update(&mut self, outcome: AfterUpdate) {
        if outcome == AfterUpdate::Updated {
            self.updates.proof = Some(PROOF);
        }
        // Problems with the files of the user are more important.
        self.toast.get_or_insert_with(|| {
            let own = own_version();
            match outcome {
                AfterUpdate::Updated => {
                    let title = tr("업데이트했습니다", "Updated");
                    Toast::done(title).detail(tr!("지금 버전 v{own}", "Now v{own}"))
                }
                AfterUpdate::Restored => {
                    let title = tr(
                        "새 버전이 시작되지 않았습니다",
                        "The new version didn't start",
                    );
                    Toast::problem(title)
                        .detail(tr!("이전 버전으로 되돌렸습니다 (v{own})", "v{own} is back"))
                }
            }
        });
    }

    pub(super) fn follow_updates(&mut self, ctx: &Context) {
        self.updates.proof = match self.updates.proof {
            Some(0) => {
                self.backend.confirm_start();
                None
            }
            Some(frames) => {
                ctx.request_repaint();
                Some(frames - 1)
            }
            None => None,
        };
        self.look_for_updates(ctx);
        self.follow_download(ctx);
    }

    fn look_for_updates(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let is_automatic = self.model.session.looks_for_updates;
        if !is_automatic && !self.updates.by_hand {
            self.cancel_update();
            // It asks at once when it is turned on again.
            let updates = &mut self.updates;
            updates.ask_at = updates.ask_at.min(FIRST);
            (updates.asked, updates.latest) = (None, None);
            updates.has_failed = false;
            return;
        }
        let updates = &mut self.updates;
        if let Some(asked) = &updates.asked {
            let answer = match asked.try_recv() {
                Err(TryRecvError::Empty) => return,
                answer => answer.ok().flatten(),
            };
            updates.asked = None;
            updates.latest = answer.or(updates.latest);
            // Nobody has to know that it didn't work by itself. It tries again.
            updates.has_failed = updates.by_hand && answer.is_none();
            let wait = if answer.is_some() { INTERVAL } else { RETRY };
            updates.ask_at = now + wait;
            // What was found by hand stays, unless the switch is turned off after that.
            updates.by_hand &= !is_automatic;
        } else if is_automatic
            && now >= updates.ask_at
            && matches!(updates.step, Step::Idle | Step::Failed(_))
        {
            updates.asked = Some(self.backend.ask_for_version());
        }
    }

    pub(super) fn ask_for_version(&mut self) {
        self.updates.by_hand = true;
        self.updates.asked = Some(self.backend.ask_for_version());
    }

    /// A version that the user doesn't have yet.
    pub(super) fn update(&self) -> Option<Release> {
        self.updates.newer()
    }

    pub(super) fn start_update(&mut self) {
        // The answer could be about another one.
        self.updates.asked = None;
        let Some(release) = self.update() else {
            return;
        };
        self.updates.step = match self.backend.fetch_update(release) {
            Ok(fetching) => Step::Fetching(fetching),
            Err(e) => Step::Failed(e.to_string()),
        };
    }

    pub(super) fn cancel_update(&mut self) {
        if let Step::Fetched = std::mem::take(&mut self.updates.step) {
            self.backend.discard_update();
        }
    }

    fn follow_download(&mut self, ctx: &Context) {
        let step = &mut self.updates.step;
        if matches!(step, Step::Fetching(fetching) if fetching.is_finished())
            && let Step::Fetching(fetching) = std::mem::take(step)
        {
            *step = match fetching.finish() {
                Ok(()) => Step::Fetched,
                Err(problem) => Step::Failed(problem),
            };
        }
        if !matches!(step, Step::Fetched) || self.closing || self.is_busy() {
            return;
        }
        // A window that nobody sees must not appear by itself.
        match self.backend.install_update(!self.visible) {
            Ok(()) => self.quit(ctx),
            Err(e) => {
                self.backend.discard_update();
                let text = tr!(
                    "파일을 바꾸지 못했습니다: {}",
                    "Couldn't replace the file: {}",
                    e.to_string()
                );
                self.updates.step = Step::Failed(text);
            }
        }
    }

    /// The user is doing something that a restart would interrupt.
    fn is_busy(&self) -> bool {
        self.is_playing()
            || self.dialog.is_some()
            || self.measuring.is_some()
            || self.mic.test.is_active()
            || self.keys.recording().is_some()
    }
}
