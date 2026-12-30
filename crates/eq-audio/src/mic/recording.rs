//! Records the microphone.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

use eq_core::tr;
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_NOT_FOUND, ERROR_TIMEOUT};
use windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED;
use windows::core::{Error, Result};

use super::service::Shared;
use crate::RATE;
use crate::sync::lock;
use crate::wasapi::{Com, Enumerator, Recorder};

/// Records unprocessed mono audio at 48 kHz until `sink` returns false. It is
/// called every few milliseconds with the audio since the last call.
///
/// While the engine filters this microphone, Windows only delivers the result.
/// The original then comes from the engine, which may start or stop at any time.
pub(super) fn record(
    shared: &Shared,
    device: &str,
    quit: &AtomicBool,
    sink: &mut impl FnMut(&[f32]) -> bool,
) -> Result<()> {
    /// Time for the engine to pick up the stream and to start a filter.
    const SETTLE: Duration = Duration::from_millis(1500);
    const SILENT: Duration = Duration::from_secs(2);
    let tap = shared.tap();
    let com = Com::init()?;
    let recorder = Recorder::microphone(&Enumerator::new(&com)?, device, RATE)?;
    let mut last_audio = Instant::now();
    // Since when the engine should deliver audio but does not, if it should.
    let mut waiting: Option<Instant> = None;
    let (mut stereo, mut mono, mut original) = (Vec::new(), Vec::new(), Vec::new());
    while !quit.load(Relaxed) {
        stereo.clear();
        recorder.read(&mut stereo)?;
        if !stereo.is_empty() {
            last_audio = Instant::now();
        } else if last_audio.elapsed() > SILENT {
            return Err(ERROR_TIMEOUT.into());
        }
        mono.extend(stereo.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
        original.clear();
        original.append(&mut lock(&tap));
        let more = if !original.is_empty() {
            waiting = None;
            mono.clear();
            sink(&original)
        } else if shared.is_filtering()
            && waiting.get_or_insert_with(Instant::now).elapsed() < SETTLE
        {
            // Keep what Windows delivers until it is clear whether it is needed.
            true
        } else {
            let more = sink(&mono);
            mono.clear();
            more
        };
        if !more {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// What the user can do about a failed recording.
pub(super) fn explain(error: Error) -> String {
    let code = error.code();
    if code == E_ACCESSDENIED {
        tr(
            "Windows가 마이크 사용을 막고 있습니다. 설정 > 개인 정보 및 보안 > 마이크에서 허용하세요.",
            "Windows is blocking the microphone. Allow it in Settings > Privacy & security > Microphone.",
        )
    } else if code == ERROR_TIMEOUT.to_hresult() {
        tr(
            "마이크에서 소리가 오지 않습니다. 음소거 버튼과 연결을 확인하세요.",
            "No sound is coming from the microphone. Check its mute button and connection.",
        )
    } else if code == ERROR_NOT_FOUND.to_hresult() || code == AUDCLNT_E_DEVICE_INVALIDATED {
        tr(
            "마이크를 찾을 수 없습니다. 연결을 확인하세요.",
            "Microphone not found. Check its connection.",
        )
    } else {
        return tr!("마이크를 열지 못했습니다: {}", "Couldn't open the microphone: {}", error.message());
    }
    .into()
}
