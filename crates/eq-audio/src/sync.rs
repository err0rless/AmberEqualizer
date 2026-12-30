//! Small helpers for what several threads share.

use eq_core::tr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Highest value since the last reset.
#[derive(Default)]
pub(crate) struct Meter(AtomicU32);

impl Meter {
    pub(crate) fn record(&self, value: f32) {
        // Bit patterns of non negative floats order like the floats.
        self.0.fetch_max(value.max(0.0).to_bits(), Relaxed);
    }

    pub(crate) fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Relaxed))
    }
}

/// Work that runs in the background until it ends by itself. Dropping it stops it.
pub struct Task {
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), String>>>,
}

impl Task {
    /// `run` has to end soon after its argument becomes true.
    pub(crate) fn start(
        name: &str,
        run: impl FnOnce(&AtomicBool) -> Result<(), String> + Send + 'static,
    ) -> std::io::Result<Self> {
        let quit = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new().name(name.into()).spawn({
            let quit = quit.clone();
            move || run(&quit)
        })?;
        Ok(Self {
            quit,
            thread: Some(thread),
        })
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Waits for the end. The error is a message for the user.
    pub fn finish(mut self) -> Result<(), String> {
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(tr("예기치 않게 중단됐습니다.", "It stopped unexpectedly.").into()),
            None => Ok(()),
        }
    }

    /// Stops it like dropping does, but does not wait until it has ended.
    pub(crate) fn abandon(mut self) {
        self.thread = None;
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
