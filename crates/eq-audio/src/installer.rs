//! Installs Equalizer APO with its official installer.
//!
//! The installer runs without its own pages, but opens the tool that puts
//! Equalizer APO on devices. That one has no way to choose them for the user.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use eq_core::tr;
use windows::Win32::Foundation::{ERROR_CANCELLED, WAIT_TIMEOUT};
use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::SystemInformation::{IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, IsWow64Process2, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, Owned, PCWSTR, w};

use crate::InstallStep;
use crate::sync::{Task, lock};

const SERVER: PCWSTR = w!("downloads.sourceforge.net");
const PATH: PCWSTR = w!("/project/equalizerapo/1.4.2/EqualizerAPO-x64-1.4.2.exe");
const SIZE: usize = 11_980_366;
/// SHA-256 as SourceForge states it. A new version needs new values here.
const HASH: [u8; 32] = [
    0x74, 0x03, 0xbe, 0x74, 0x27, 0xbb, 0xe1, 0x93, 0x6a, 0x40, 0xdd, 0xed, 0x08, 0x28, 0x29, 0xb6,
    0xe2, 0x17, 0xfc, 0x4f, 0x59, 0x90, 0xfe, 0xe5, 0xcb, 0xa5, 0x01, 0xf0, 0xae, 0x05, 0x5a, 0xfa,
];
/// Everything here is deleted afterwards.
const FOLDER: &str = "rust-eq-setup";

/// An installation in the background. Dropping it stops the download, but not the
/// installer once that has started.
pub struct Installation {
    task: Option<Task>,
    step: Arc<Mutex<InstallStep>>,
}

impl Installation {
    pub fn start() -> io::Result<Self> {
        let step = Arc::new(Mutex::new(InstallStep::Downloading(0.0)));
        let task = Task::start("eq-install", {
            let step = step.clone();
            move |quit| install(quit, &step)
        })?;
        Ok(Self {
            task: Some(task),
            step,
        })
    }

    pub fn step(&self) -> InstallStep {
        *lock(&self.step)
    }

    pub fn is_finished(&self) -> bool {
        self.task.as_ref().is_none_or(Task::is_finished)
    }

    /// Waits for the end. The error is a message for the user.
    pub fn finish(mut self) -> Result<(), String> {
        self.task.take().map_or(Ok(()), Task::finish)
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        // The network can take seconds to answer, and nobody should wait for that.
        if let Some(task) = self.task.take() {
            task.abandon();
        }
    }
}

fn install(quit: &AtomicBool, step: &Mutex<InstallStep>) -> Result<(), String> {
    if !is_x64() {
        return Err(tr(
            "이 PC의 프로세서에 맞는 설치 파일은 직접 받아야 합니다.",
            "You have to download the installer for the processor of this PC yourself.",
        )
        .into());
    }
    let content = download(quit, |t| *lock(step) = InstallStep::Downloading(t)).map_err(|e| {
        tr!(
            "Equalizer APO를 받지 못했습니다: {}",
            "Couldn't download Equalizer APO: {}",
            e.to_string()
        )
    })?;
    if quit.load(Relaxed) {
        return Ok(());
    }
    let failed = |e: io::Error| {
        tr!(
            "설치 프로그램을 실행하지 못했습니다: {}",
            "Couldn't run the installer: {}",
            e.to_string()
        )
    };
    let folder = std::env::temp_dir().join(FOLDER);
    // What an earlier one has left. This fails while its installer is running.
    match fs::remove_dir_all(&folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(failed(e)),
        _ => fs::create_dir(&folder).map_err(failed)?,
    }
    let result = save_and_run(&folder, &content, quit, step).map_err(failed);
    let _ = fs::remove_dir_all(&folder);
    result?
}

/// The inner error is a message for the user.
fn save_and_run(
    folder: &Path,
    content: &[u8],
    quit: &AtomicBool,
    step: &Mutex<InstallStep>,
) -> io::Result<Result<(), String>> {
    let path = folder.join("EqualizerAPO.exe");
    fs::write(&path, content)?;
    // Until the installer has ended, nobody can replace what is checked here.
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&path)?;
    if !is_genuine(&mut file)? {
        return Ok(Err(tr(
            "받은 파일이 공식 파일과 다릅니다. 다시 시도하세요.",
            "The downloaded file differs from the official one. Try again.",
        )
        .into()));
    }
    if quit.load(Relaxed) {
        return Ok(Ok(()));
    }
    *lock(step) = InstallStep::ChoosingDevices;
    match run(&path, quit) {
        Ok(Some(0) | None) => Ok(Ok(())),
        Ok(Some(_)) => Ok(Err(tr(
            "설치가 끝나지 않았습니다. 다시 시도하세요.",
            "The installation didn't finish. Try again.",
        )
        .into())),
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(Err(tr(
            "관리자 권한을 허용해야 설치할 수 있습니다.",
            "Installing needs administrator access.",
        )
        .into())),
        Err(e) => Err(e.into()),
    }
}

/// The plugin of this app does not work with other processors either.
fn is_x64() -> bool {
    let (mut process, mut native) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    // SAFETY: both pointers are valid for the duration of the call.
    let result = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) };
    result.is_ok() && native == IMAGE_FILE_MACHINE_AMD64
}

fn is_genuine(file: &mut File) -> io::Result<bool> {
    let mut content = Vec::new();
    file.read_to_end(&mut content)?;
    let mut hash = [0; 32];
    // SAFETY: plain call, the handle is a constant of Windows.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &content, &mut hash) };
    status.ok()?;
    Ok(hash == HASH)
}

/// Runs the installer as administrator and returns its exit code, or `None` if it goes
/// on alone.
fn run(path: &Path, quit: &AtomicBool) -> windows::core::Result<Option<u32>> {
    let path = HSTRING::from(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(path.as_ptr()),
        // Without its own pages.
        lpParameters: w!("/S"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: all strings outlive the call, COM is balanced on this thread, and we own the
    // handle of the process.
    let process = unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = ShellExecuteExW(&mut info);
        CoUninitialize();
        result?;
        // Otherwise its window may open behind ours.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        Owned::new(info.hProcess)
    };
    // SAFETY: the handle is valid until the end of the function.
    unsafe {
        while WaitForSingleObject(*process, 200) == WAIT_TIMEOUT {
            if quit.load(Relaxed) {
                return Ok(None);
            }
        }
        let mut code = 0;
        GetExitCodeProcess(*process, &mut code)?;
        Ok(Some(code))
    }
}

/// A handle of WinHTTP.
struct Internet(*mut core::ffi::c_void);

impl Internet {
    fn new(handle: *mut core::ffi::c_void) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Reports the finished part, from 0 to 1. Returns early on `quit`.
fn download(quit: &AtomicBool, mut report: impl FnMut(f32)) -> io::Result<Vec<u8>> {
    const TIMEOUT_MS: i32 = 20_000;
    const OK: u32 = 200;
    // SAFETY: the strings are constants, the handles are closed after their last use in the
    // order that WinHTTP asks for, and the buffers are as long as stated.
    unsafe {
        let session = Internet::new(WinHttpOpen(
            w!("AmberEQ"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)?;
        let server = Internet::new(WinHttpConnect(
            session.0,
            SERVER,
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        // It follows redirections to mirrors, but never to an unencrypted one.
        let request = Internet::new(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            PATH,
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut())?;
        let mut status = 0u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut (size_of::<u32>() as u32),
            ptr::null_mut(),
        )?;
        if status != OK {
            return Err(io::Error::other(format!("HTTP {status}")));
        }
        let mut content = Vec::with_capacity(SIZE);
        let mut block = vec![0u8; 1 << 16];
        // Anything longer is not the right file.
        while !quit.load(Relaxed) && content.len() <= SIZE {
            let mut read = 0;
            let buffer = block.as_mut_ptr().cast();
            WinHttpReadData(request.0, buffer, block.len() as u32, &mut read)?;
            if read == 0 {
                break;
            }
            content.extend_from_slice(&block[..read as usize]);
            report(content.len() as f32 / SIZE as f32);
        }
        Ok(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Downloads the installer, but does not run it.
    #[test]
    #[ignore = "needs the internet"]
    fn the_official_installer_is_still_the_expected_one() {
        assert!(is_x64());
        let mut last = 0.0;
        let content = download(&AtomicBool::new(false), |t| {
            assert!(t > last && t <= 1.0);
            last = t;
        })
        .unwrap();
        assert_eq!((content.len(), last), (SIZE, 1.0));

        let path = std::env::temp_dir().join(format!("{FOLDER}-test-{}", std::process::id()));
        let check = |content: &[u8]| {
            fs::write(&path, content).unwrap();
            is_genuine(&mut File::open(&path).unwrap()).unwrap()
        };
        assert!(check(&content));
        assert!(!check(&content[1..]));
        fs::remove_file(&path).unwrap();

        // Nobody waits for the rest after a cancellation.
        assert!(download(&AtomicBool::new(true), |_| ()).unwrap().is_empty());
    }
}
