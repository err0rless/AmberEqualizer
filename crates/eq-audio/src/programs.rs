//! Which programs are running and which devices they use.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

use eq_core::tr;
use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_FOUND};
use windows::Win32::Media::Audio::{
    AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired, EDataFlow,
    IAudioSessionControl2, IAudioSessionManager2, eCapture, eRender,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::core::{Interface, Result};

use crate::sync::Task;
use crate::wasapi::{Com, Enumerator, Recorder};
use crate::{RATE, Use};

/// A running program. The name is the one of its file, like `game.exe`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub id: u32,
    pub name: String,
}

/// Lists all programs. It only reads the list of Windows and never opens another
/// process, which protected games would not like.
pub fn running() -> Vec<Program> {
    let mut programs = Vec::new();
    // SAFETY: the entry has the size it claims, the snapshot is closed once.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return programs;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            let name = &entry.szExeFile;
            let length = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            programs.push(Program {
                id: entry.th32ProcessID,
                name: String::from_utf16_lossy(&name[..length]),
            });
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    programs
}

/// Other programs that are playing on any output and recording from any microphone.
pub(crate) fn using_audio(com: &Com) -> Result<[Vec<Use>; 2]> {
    let programs = running();
    let enumerator = Enumerator::new(com)?;
    Ok([
        uses(&enumerator, eRender, &programs)?,
        uses(&enumerator, eCapture, &programs)?,
    ])
}

/// Other programs that use a device of this kind.
pub(crate) fn uses(
    enumerator: &Enumerator,
    flow: EDataFlow,
    programs: &[Program],
) -> Result<Vec<Use>> {
    let mut uses = Vec::new();
    for device in enumerator.devices(flow)? {
        for id in players(enumerator, &device.id, |s| s == AudioSessionStateActive) {
            let Some(program) = programs.iter().find(|p| p.id == id) else {
                continue;
            };
            let found = Use {
                program: program.name.clone(),
                device: device.id.clone(),
            };
            if id != std::process::id() && !uses.contains(&found) {
                uses.push(found);
            }
        }
    }
    Ok(uses)
}

/// Records what a program plays, without other programs. This only asks the audio
/// service of Windows and never opens the program itself. `sink` gets interleaved
/// stereo at [`RATE`] every few milliseconds until it returns false, silence
/// included.
pub fn record(
    name: &str,
    mut sink: impl FnMut(&[f32]) -> bool + Send + 'static,
) -> std::io::Result<Task> {
    let name = name.to_owned();
    Task::start("eq-program", move |quit| {
        let result = record_until(&name, quit, &mut sink);
        result.map_err(|e| {
            if e.code() == ERROR_NOT_FOUND.to_hresult() {
                tr(
                    "게임이 실행 중이 아닙니다. 게임을 먼저 켜세요.",
                    "The game isn't running. Start it first.",
                )
                .into()
            } else {
                tr!(
                    "게임 소리를 녹음하지 못했습니다. Windows 10 버전 2004 이상이 필요합니다: {}",
                    "Couldn't record the game. This needs Windows 10 version 2004 or later: {}",
                    e.message()
                )
            }
        })
    })
}

fn record_until(
    name: &str,
    quit: &AtomicBool,
    sink: &mut impl FnMut(&[f32]) -> bool,
) -> Result<()> {
    let com = Com::init()?;
    let id = player(&Enumerator::new(&com)?, name)?.ok_or(ERROR_NOT_FOUND)?;
    let recorder = Recorder::program(&com, id, RATE)?;
    let mut gaps = Gaps::new(Instant::now());
    let mut samples = Vec::new();
    while !quit.load(Relaxed) {
        samples.clear();
        recorder.read(&mut samples)?;
        gaps.fill(&mut samples, Instant::now());
        if !sink(&samples) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Nothing arrives while a program is silent, but the recording should be as long as
/// the time that has passed.
struct Gaps {
    start: Instant,
    /// Stereo frames since then.
    delivered: usize,
}

impl Gaps {
    /// Audio may arrive this late. Longer gaps are silence.
    const SLACK: Duration = Duration::from_millis(200);
    /// The computer was asleep if there is more to fill.
    const LONGEST: Duration = Duration::from_secs(1);

    fn new(start: Instant) -> Self {
        Self {
            start,
            delivered: 0,
        }
    }

    /// Appends silence if less than expected has arrived until `now`.
    fn fill(&mut self, samples: &mut Vec<f32>, now: Instant) {
        self.delivered += samples.len() / 2;
        let arrived = Duration::from_secs_f64(self.delivered as f64 / RATE as f64);
        let missing = (now - self.start).saturating_sub(arrived + Self::SLACK);
        if missing > Self::LONGEST {
            *self = Self::new(now);
            return;
        }
        let missing = (missing.as_secs_f64() * RATE as f64) as usize;
        samples.resize(samples.len() + missing * 2, 0.0);
        self.delivered += missing;
    }
}

/// The process of a program that plays. Some games consist of several with the
/// same name.
fn player(enumerator: &Enumerator, name: &str) -> Result<Option<u32>> {
    let mut programs = running();
    programs.retain(|p| p.name.to_lowercase() == name.to_lowercase());
    for device in enumerator.devices(eRender)? {
        let ids = players(enumerator, &device.id, |s| s != AudioSessionStateExpired);
        if let Some(program) = programs.iter().find(|p| ids.contains(&p.id)) {
            return Ok(Some(program.id));
        }
    }
    Ok(programs.first().map(|p| p.id))
}

/// The sessions of a device. One that Windows cannot describe is left out.
pub(crate) fn sessions(
    enumerator: &Enumerator,
    device: &str,
) -> Result<Vec<IAudioSessionControl2>> {
    // SAFETY: plain COM calls, indices stay below `GetCount`.
    unsafe {
        let manager: IAudioSessionManager2 =
            enumerator.device(device)?.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        let all = (0..sessions.GetCount()?).map(|i| sessions.GetSession(i)?.cast());
        Ok(all.flatten().collect())
    }
}

/// Process ids of the sessions on a device, none if it has vanished. System sounds
/// have no id.
fn players(
    enumerator: &Enumerator,
    device: &str,
    wanted: impl Fn(AudioSessionState) -> bool,
) -> Vec<u32> {
    let sessions = sessions(enumerator, device).unwrap_or_default();
    // SAFETY: plain COM calls.
    let id = |session: &IAudioSessionControl2| unsafe {
        let state = session.GetState().ok()?;
        session
            .GetProcessId()
            .ok()
            .filter(|id| *id != 0 && wanted(state))
    };
    sessions.iter().filter_map(id).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::sync::lock;

    #[test]
    fn silence_fills_the_gaps_of_a_recording() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut gaps = Gaps::new(start);
        let mut frames = |arrived: usize, ms| {
            let mut samples = vec![0.5; arrived * 2];
            gaps.fill(&mut samples, at(ms));
            samples.len() / 2
        };
        assert_eq!(frames(0, 100), 0);
        assert_eq!(frames(4_800, 200), 4_800);
        // 700 ms are due, 100 of them have arrived.
        assert_eq!(frames(0, 900), 28_800);
        // A night asleep is not a part of the recording.
        assert_eq!(frames(480, 30_000_000), 480);
        assert_eq!(frames(0, 30_000_100), 0);
        assert_eq!(frames(0, 30_000_700), 24_000);
    }

    #[test]
    #[ignore = "plays a quiet tone on the default output"]
    fn only_the_sound_of_the_program_is_recorded() {
        let name = std::env::current_exe().unwrap();
        let name = name.file_name().unwrap().to_string_lossy().into_owned();
        let peak_of = |name: &str| {
            let audio = Arc::new(Mutex::new(Vec::new()));
            let sink = audio.clone();
            let task = record(name, move |samples: &[f32]| {
                let mut audio = lock(&sink);
                audio.extend_from_slice(samples);
                audio.len() < 2 * RATE as usize
            });
            let started = Instant::now();
            task.unwrap().finish().unwrap();
            // It takes as long as it claims to.
            assert!((0.8..2.5).contains(&started.elapsed().as_secs_f64()));
            lock(&audio).iter().fold(0.0f32, |p, x| p.max(x.abs()))
        };
        let tone = (0..3 * RATE).map(|i| (i as f32 * 0.06).sin() * 0.01);
        let playing = crate::play(Arc::new(tone.collect())).unwrap();
        thread::sleep(Duration::from_millis(300));
        let own = peak_of(&name.to_uppercase());
        println!("own peak {own}");
        assert!((own - 0.01).abs() < 0.003);
        assert!(peak_of("explorer.exe") < 0.001);
        drop(playing);
        let missing = record("no such program.exe", |_: &[f32]| true).unwrap();
        assert!(missing.finish().unwrap_err().contains("실행 중이 아닙니다"));
    }
}
