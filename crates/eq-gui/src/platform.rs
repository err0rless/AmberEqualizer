//! Window integration that eframe does not cover.

use std::io;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, MB_ICONERROR, MessageBoxW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{HSTRING, w};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

use crate::theme;

/// Held for the lifetime of the process.
pub struct SingleInstance(#[expect(dead_code)] HANDLE);

impl SingleInstance {
    /// Returns `None` and brings the other window to the front if the app is
    /// already running. Two instances would overwrite each other's settings.
    pub fn acquire(title: &str) -> Option<Self> {
        // SAFETY: plain calls with valid strings.
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\rust-eq-instance")).ok()?;
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(Self(mutex));
            }
            // The class of winit windows. A folder window may have our title.
            if let Ok(window) = FindWindowW(w!("Window Class"), &HSTRING::from(title)) {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
            None
        }
    }
}

/// There is no console and maybe no window that could tell it.
pub fn show_error(title: &str, text: &str) {
    // SAFETY: plain call with valid strings.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(title),
            MB_ICONERROR,
        );
    }
}

/// Where the task manager keeps which entries of `RUN_KEY` it has switched off.
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn autostart_command() -> io::Result<String> {
    let program = std::env::current_exe()?;
    Ok(format!("\"{}\" {}", program.display(), crate::MINIMIZED))
}

/// Whether this program starts when the user signs in. An entry for a copy
/// somewhere else does not count.
pub fn autostart() -> bool {
    let entry = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>(crate::TITLE));
    let switched_off = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(APPROVED_KEY)
        .and_then(|key| key.get_raw_value(crate::TITLE))
        .is_ok_and(|value| value.bytes.first().is_some_and(|flags| flags % 2 == 1));
    !switched_off && matches!((entry, autostart_command()), (Ok(entry), Ok(own)) if entry == own)
}

pub fn set_autostart(on: bool) -> io::Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = user.create_subkey(RUN_KEY)?;
    let delete = |key: &RegKey| match key.delete_value(crate::TITLE) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    if !on {
        return delete(&key);
    }
    if let Ok(approved) = user.open_subkey_with_flags(APPROVED_KEY, KEY_SET_VALUE) {
        delete(&approved)?;
    }
    key.set_value(crate::TITLE, &autostart_command()?)
}

/// Makes the title bar part of the app surface (Windows 11).
pub fn style_title_bar(window: &impl HasWindowHandle) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let [r, g, b, _] = theme::SIDEBAR.to_array();
    let color = u32::from_le_bytes([r, g, b, 0]);
    // SAFETY: the window is alive and the attribute is a COLORREF. Older
    // versions of Windows reject it, which is fine.
    unsafe {
        let _ = DwmSetWindowAttribute(
            HWND(handle.hwnd.get() as _),
            DWMWA_CAPTION_COLOR,
            (&raw const color).cast(),
            size_of::<u32>() as u32,
        );
    }
}
