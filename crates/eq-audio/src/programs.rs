//! Which programs are running and which devices they use.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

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

use crate::Use;
use crate::sync::Task;
use crate::wasapi::{Com, Enumerator, Recorder};

/// Rate of recordings in Hz.
pub const RATE: u32 = 48_000;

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

fn uses(enumerator: &Enumerator, flow: EDataFlow, programs: &[Program]) -> Result<Vec<Use>> {
    let mut uses = Vec::new();
    for device in enumerator.devices(flow)? {
        // A device may vanish at any time.
        let Ok(ids) = sessions(enumerator, &device.id, |s| s == AudioSessionStateActive) else {
            continue;
        };
        for id in ids {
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
/// service of Windows and never opens the program itself. `sink` gets interleaved stereo at [`RATE`] every few milliseconds
/// until it returns false, silence included.
pub fn record(
    name: &str,
    mut sink: Box<dyn FnMut(&[f32]) -> bool + Send>,
) -> std::io::Result<Task> {
    let name = name.to_owned();
    Task::start("eq-program", move |quit| {
        let result = record_until(&name, quit, &mut sink);
        result.map_err(|e| {
            if e.code() == ERROR_NOT_FOUND.to_hresult() {
                "게임이 실행 중이 아닙니다. 게임을 먼저 켜세요.".into()
            } else {
                format!(
                    "게임 소리를 녹음하지 못했습니다. Windows 10 버전 2004 이상이 필요합니다: {}",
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
    /// Audio may arrive this late. Longer gaps are silence.
    const SLACK: f64 = 0.2;
    let com = Com::init()?;
    let id = player(&Enumerator::new(&com)?, name)?.ok_or(ERROR_NOT_FOUND)?;
    let recorder = Recorder::program(&com, id, RATE)?;
    let start = Instant::now();
    let mut delivered = 0;
    let mut samples = Vec::new();
    while !quit.load(Relaxed) {
        samples.clear();
        recorder.read(&mut samples)?;
        let due = ((start.elapsed().as_secs_f64() - SLACK).max(0.0) * RATE as f64) as usize;
        let frames = (delivered + samples.len() / 2).max(due) - delivered;
        samples.resize(frames * 2, 0.0);
        delivered += frames;
        if !sink(&samples) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// The process of a program that plays. Some games consist of several with the
/// same name.
fn player(enumerator: &Enumerator, name: &str) -> Result<Option<u32>> {
    let mut programs = running();
    programs.retain(|p| p.name.to_lowercase() == name.to_lowercase());
    for device in enumerator.devices(eRender)? {
        let ids = sessions(enumerator, &device.id, |s| s != AudioSessionStateExpired);
        let ids = ids.unwrap_or_default();
        if let Some(program) = programs.iter().find(|p| ids.contains(&p.id)) {
            return Ok(Some(program.id));
        }
    }
    Ok(programs.first().map(|p| p.id))
}

/// Process ids of the sessions on a device. System sounds have none.
fn sessions(
    enumerator: &Enumerator,
    device: &str,
    wanted: impl Fn(AudioSessionState) -> bool,
) -> Result<Vec<u32>> {
    let mut ids = Vec::new();
    // SAFETY: plain COM calls, indices stay below `GetCount`.
    unsafe {
        let manager: IAudioSessionManager2 =
            enumerator.device(device)?.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for i in 0..sessions.GetCount()? {
            let session = sessions.GetSession(i)?;
            if !wanted(session.GetState()?) {
                continue;
            }
            let session: IAudioSessionControl2 = session.cast()?;
            if let Ok(id @ 1..) = session.GetProcessId() {
                ids.push(id);
            }
        }
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::sync::lock;

    #[test]
    #[ignore = "plays a quiet tone on the default output"]
    fn only_the_sound_of_the_program_is_recorded() {
        let name = std::env::current_exe().unwrap();
        let name = name.file_name().unwrap().to_string_lossy().into_owned();
        let peak_of = |name: &str| {
            let audio = Arc::new(Mutex::new(Vec::new()));
            let sink = audio.clone();
            let task = record(
                name,
                Box::new(move |samples| {
                    let mut audio = lock(&sink);
                    audio.extend_from_slice(samples);
                    audio.len() < 2 * RATE as usize
                }),
            );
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
        let missing = record("no such program.exe", Box::new(|_| true)).unwrap();
        assert!(missing.finish().unwrap_err().contains("실행 중이 아닙니다"));
    }
}
