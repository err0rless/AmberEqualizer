//! Window integration that eframe does not cover.

use std::io;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_CLOAK, DWMWA_CLOAKED, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
    DwmSetWindowAttribute,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, EnumWindows, FindWindowW, GetWindowTextW, GetWindowThreadProcessId, HICON,
    IsIconic, IsWindowVisible, MB_ICONERROR, MessageBoxW, PostMessageW, SW_HIDE, SW_RESTORE,
    SW_SHOW, SetForegroundWindow, ShowWindow, WM_PAINT,
};
use windows::core::{BOOL, HSTRING, w};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

use crate::backend::OpenProgram;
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
                MainWindow(window).reveal();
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

/// The window of the app, usable from every thread.
#[derive(Clone, Copy)]
pub struct MainWindow(HWND);
// SAFETY: all calls below may come from any thread.
unsafe impl Send for MainWindow {}

impl MainWindow {
    pub fn new(window: &impl HasWindowHandle) -> Option<Self> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(Self(HWND(handle.hwnd.get() as _))),
            _ => None,
        }
    }

    /// Makes the title bar part of the app surface (Windows 11).
    pub fn style_title_bar(self) {
        let [r, g, b, _] = theme::SIDEBAR.to_array();
        self.set_attribute(DWMWA_CAPTION_COLOR, u32::from_le_bytes([r, g, b, 0]));
    }

    fn set_attribute(self, attribute: DWMWINDOWATTRIBUTE, value: u32) {
        // SAFETY: the attributes used here are 32 bits. Older versions of
        // Windows reject some, which is fine.
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.0,
                attribute,
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            );
        }
    }

    /// Keeps the window from appearing, although eframe shows it after the first
    /// frame, until [`hide`](Self::hide).
    pub fn conceal(self) {
        self.set_attribute(DWMWA_CLOAK, 1);
    }

    pub fn hide(self) {
        // SAFETY: plain call.
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
        self.set_attribute(DWMWA_CLOAK, 0);
    }

    pub fn is_hidden(self) -> bool {
        // SAFETY: plain call.
        unsafe { !IsWindowVisible(self.0).as_bool() }
    }

    /// Shows the window in front of the others.
    pub fn reveal(self) {
        // SAFETY: plain calls.
        unsafe {
            let how = if IsIconic(self.0).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindow(self.0, how);
            let _ = SetForegroundWindow(self.0);
        }
    }

    /// Runs the app once although its window is hidden.
    pub fn pulse(self) {
        // SAFETY: plain call. The window handles this like a request to paint
        // from Windows, which does not send any to hidden windows.
        let _ = unsafe { PostMessageW(Some(self.0), WM_PAINT, WPARAM(0), LPARAM(0)) };
    }
}

/// The app icon, to be destroyed by the caller.
pub fn icon(size: i32) -> windows::core::Result<HICON> {
    let mut pixels = crate::icon(size.max(16) as usize);
    for pixel in pixels.rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    // The alpha channel decides, so the mask is empty. Its rows are words.
    let mask = vec![0u8; pixels.width.div_ceil(16) as usize * 2 * pixels.height as usize];
    // SAFETY: both bitmaps have the size that belongs to these dimensions.
    unsafe {
        CreateIcon(
            None,
            pixels.width as i32,
            pixels.height as i32,
            1,
            32,
            mask.as_ptr(),
            pixels.rgba.as_ptr(),
        )
    }
}

/// Programs with a window on the desktop, for choosing a game.
pub fn open_programs() -> Vec<OpenProgram> {
    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, nothing else uses it meanwhile.
        let list = unsafe { &mut *(list.0 as *mut Vec<(u32, String)>) };
        let mut title = [0; 200];
        let mut id = 0;
        let mut cloaked = 0u32;
        // SAFETY: plain calls with buffers of the given size.
        unsafe {
            // Suspended store apps keep an invisible window.
            let _ = DwmGetWindowAttribute(
                window,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            );
            let length = GetWindowTextW(window, &mut title) as usize;
            GetWindowThreadProcessId(window, Some(&mut id));
            if IsWindowVisible(window).as_bool() && cloaked == 0 && length > 0 {
                list.push((id, String::from_utf16_lossy(&title[..length])));
            }
        }
        true.into()
    }
    /// Parts of Windows.
    const SYSTEM: [&str; 3] = [
        "explorer.exe",
        "TextInputHost.exe",
        "ApplicationFrameHost.exe",
    ];
    let mut windows: Vec<(u32, String)> = Vec::new();
    // SAFETY: the callback only runs during the call.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    let running = eq_audio::programs::running();
    let mut programs: Vec<OpenProgram> = Vec::new();
    for (id, title) in windows {
        let Some(program) = running.iter().find(|p| p.id == id) else {
            continue;
        };
        let name = &program.name;
        if id != std::process::id()
            && !SYSTEM.contains(&name.as_str())
            && programs.iter().all(|p| p.name != *name)
        {
            programs.push(OpenProgram {
                title,
                name: name.clone(),
            });
        }
    }
    programs
}
