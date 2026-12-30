//! Which programs are running and which devices they use.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, EDataFlow, IAudioSessionControl2, IAudioSessionManager2, eCapture,
    eRender,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::core::{Interface, Result};

use crate::Use;
use crate::wasapi::{Com, Enumerator};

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
        let Ok(ids) = active_sessions(enumerator, &device.id) else {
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

/// Process ids of the active sessions on a device. System sounds have none.
fn active_sessions(enumerator: &Enumerator, device: &str) -> Result<Vec<u32>> {
    let mut ids = Vec::new();
    // SAFETY: plain COM calls, indices stay below `GetCount`.
    unsafe {
        let manager: IAudioSessionManager2 =
            enumerator.device(device)?.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for i in 0..sessions.GetCount()? {
            let session = sessions.GetSession(i)?;
            if session.GetState()? != AudioSessionStateActive {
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
