//! Plays sounds of the app.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread;
use std::time::Duration;

use eq_core::tr;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, ERROR_TIMEOUT};
use windows::Win32::Media::Audio::{eConsole, eRender};
use windows::core::Result;

use crate::RATE;
use crate::sync::Task;
use crate::wasapi::{Com, Enumerator, Playback};

/// Plays mono 48 kHz audio on the default output in the background.
pub fn play(audio: Arc<Vec<f32>>) -> std::io::Result<Task> {
    Task::start("eq-player", move |quit| {
        play_until(&audio, quit).map_err(|e| {
            if e.code() == ERROR_NOT_FOUND.to_hresult() {
                tr(
                    "소리를 재생할 장치가 없습니다.",
                    "There is no device to play sound on.",
                )
                .into()
            } else {
                tr!(
                    "재생하지 못했습니다: {}",
                    "Couldn't play it: {}",
                    e.message()
                )
            }
        })
    })
}

fn play_until(audio: &[f32], quit: &AtomicBool) -> Result<()> {
    let com = Com::init()?;
    let enumerator = Enumerator::new(&com)?;
    let output = enumerator
        .default(eRender, eConsole)?
        .ok_or(ERROR_NOT_FOUND)?;
    let playback = Playback::open(&enumerator, &output, RATE)?;
    let mut rest = audio;
    let mut timeouts = 0;
    while !rest.is_empty() && !quit.load(Relaxed) {
        if playback.wait(200) {
            timeouts = 0;
        } else {
            timeouts += 1;
            if timeouts > 5 {
                // The device stopped without reporting an error.
                return Err(ERROR_TIMEOUT.into());
            }
        }
        playback.write(|out| {
            let frames = rest.len().min(out.len() / 2);
            for (frame, x) in out.chunks_exact_mut(2).zip(rest) {
                frame.fill(*x);
            }
            rest = &rest[frames..];
        })?;
    }
    // Let the buffer run out.
    thread::sleep(Duration::from_millis(50));
    Ok(())
}
