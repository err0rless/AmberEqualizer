//! Window integration that eframe does not cover.

mod menu;
mod programs;

use std::io;
use std::path::{Path, PathBuf};

use eframe::egui::ColorImage;
use eq_core::{Language, tr};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_CLOAK, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, HBITMAP, ReleaseDC,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{ITaskbarList3, ShellExecuteW, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, FindWindowW, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL, IsIconic,
    IsWindowVisible, MB_ICONERROR, MessageBoxW, PostMessageW, SM_CXICON, SM_CXSMICON,
    SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetForegroundWindow, ShowWindow,
    SystemParametersInfoW, WM_PAINT, WM_SETICON,
};
use windows::core::{BOOL, HSTRING, Owned, PCWSTR, w};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};

use crate::logo::Logo;
use crate::mute;
use crate::theme;

pub use menu::MenuWindow;
pub use programs::{look_at, open_programs};

/// Of the windows that winit makes.
const WINDOW_CLASS: PCWSTR = w!("Window Class");

/// Held until the app has ended.
pub struct SingleInstance(#[expect(dead_code)] Owned<HANDLE>);

impl SingleInstance {
    /// Returns `None` and brings the other window to the front if the app is
    /// already running. Two instances would overwrite each other's settings.
    pub fn acquire(title: &str) -> Option<Self> {
        // SAFETY: plain calls with valid strings.
        unsafe {
            let Ok(mutex) = CreateMutexW(None, false, w!("Local\\rust-eq-instance")) else {
                // Windows also keeps us from showing the window of that one.
                show_error(
                    title,
                    tr(
                        "이미 관리자 권한으로 실행 중입니다. 작업 표시줄 오른쪽의 아이콘을 눌러 여세요.",
                        "It is already running as administrator. Open it with its icon at the right end of the taskbar.",
                    ),
                );
                return None;
            };
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(Self(Owned::new(mutex)));
            }
            // A folder window may have our title.
            if let Ok(window) = FindWindowW(WINDOW_CLASS, &HSTRING::from(title)) {
                MainWindow(window).reveal();
            }
            None
        }
    }
}

/// The one that Windows itself is shown in, or English if there is no version for it.
pub fn language() -> Language {
    const PRIMARY: u16 = 0x3ff;
    const KOREAN: u16 = 0x12;
    // SAFETY: plain call.
    match unsafe { GetUserDefaultUILanguage() } & PRIMARY {
        KOREAN => Language::Korean,
        _ => Language::English,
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

/// Whether the user wants to see animations, as set in Windows.
pub fn has_animations() -> bool {
    let mut on = BOOL(1);
    // SAFETY: the pointer is valid for the duration of the call.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    result.is_err() || on.as_bool()
}

/// Opens a program, a website or a page of the Windows settings. A program starts in
/// its own folder: the tools of Equalizer APO look for their files in the current one.
pub fn shell_open(target: &str) -> io::Result<()> {
    let path = Path::new(target);
    let folder = path.parent().filter(|_| path.is_absolute());
    let folder = folder.map(HSTRING::from);
    let folder = folder
        .as_ref()
        .map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
    let target = HSTRING::from(target);
    // SAFETY: all pointers are valid for the duration of the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &target,
            PCWSTR::null(),
            folder,
            SW_SHOWNORMAL,
        )
    };
    // Documented quirk: values above 32 mean success.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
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

/// The name of the program file up to version 2.
const OLD_FILE: &str = "rust-eq.exe";

/// The place of the file with the old name that this one has come after.
pub fn predecessor(program: &Path) -> PathBuf {
    program.with_file_name(OLD_FILE)
}

/// Whether an entry starts the file with the old name although this one has taken its
/// place: next to it, or because it is gone.
fn is_outdated(entry: &str, program: &Path, exists: impl Fn(&Path) -> bool) -> bool {
    let path = entry
        .strip_prefix('"')
        .and_then(|rest| rest.split_once('"'));
    let Some((path, _)) = path else { return false };
    let is_same = |path: &str, other: &Path| path.eq_ignore_ascii_case(&other.to_string_lossy());
    let old = Path::new(path);
    let is_old = old
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(OLD_FILE));
    is_old && (is_same(path, &predecessor(program)) || !exists(old))
}

/// Keeps the app starting with Windows after its file got another name. Whether the user
/// has switched that off in the task manager stays as it is.
pub fn adopt_autostart() -> io::Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let key = user.open_subkey_with_flags(RUN_KEY, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
    let entry: String = key.get_value(crate::ID)?;
    if is_outdated(&entry, &std::env::current_exe()?, Path::exists) {
        key.set_value(crate::ID, &autostart_command()?)?;
    }
    Ok(())
}

/// Whether this program starts when the user signs in. An entry for a copy
/// somewhere else does not count.
pub fn autostart() -> bool {
    let entry = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>(crate::ID));
    let switched_off = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(APPROVED_KEY)
        .and_then(|key| key.get_raw_value(crate::ID))
        .is_ok_and(|value| value.bytes.first().is_some_and(|flags| flags % 2 == 1));
    !switched_off && matches!((entry, autostart_command()), (Ok(entry), Ok(own)) if entry == own)
}

pub fn set_autostart(on: bool) -> io::Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = user.create_subkey(RUN_KEY)?;
    let delete = |key: &RegKey| match key.delete_value(crate::ID) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    if !on {
        return delete(&key);
    }
    if let Ok(approved) = user.open_subkey_with_flags(APPROVED_KEY, KEY_SET_VALUE) {
        delete(&approved)?;
    }
    key.set_value(crate::ID, &autostart_command()?)
}

/// The window of the app, usable from every thread.
#[derive(Clone, Copy)]
pub struct MainWindow(HWND);
// SAFETY: all calls below may come from any thread.
unsafe impl Send for MainWindow {}
// SAFETY: as above.
unsafe impl Sync for MainWindow {}

impl MainWindow {
    pub fn new(window: &impl HasWindowHandle) -> Option<Self> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(Self(HWND(handle.hwnd.get() as _))),
            _ => None,
        }
    }

    /// Makes the title bar part of the app surface (Windows 11).
    pub fn style_title_bar(self) {
        let [r, g, b, _] = theme::CANVAS.to_array();
        self.set_attribute(DWMWA_CAPTION_COLOR, u32::from_le_bytes([r, g, b, 0]));
    }

    /// Shows a logo in the title bar and the taskbar.
    pub fn set_logo(self, logo: Logo) {
        for (kind, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            // SAFETY: plain calls. The window belongs to this thread and only has icons
            // from here, so nobody else uses the one that it returns.
            unsafe {
                let Ok(new) = icon(logo, GetSystemMetrics(size), false) else {
                    continue;
                };
                let (kind, new) = (WPARAM(kind as usize), LPARAM(new.0 as isize));
                let old = SendMessageW(self.0, WM_SETICON, Some(kind), Some(new));
                if old.0 != 0 {
                    let _ = DestroyIcon(HICON(old.0 as _));
                }
            }
        }
    }

    /// Puts a red dot on the button in the taskbar, or takes it away. The button is gone
    /// while the window is hidden, and loses its dot then.
    pub fn set_badge(self, is_muted: bool) -> windows::core::Result<()> {
        let words = HSTRING::from(if is_muted {
            tr("마이크 음소거됨", "Microphone muted")
        } else {
            ""
        });
        // SAFETY: winit has initialized COM in the thread of the window, which this is.
        // Windows copies the icon.
        unsafe {
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            list.HrInit()?;
            if !is_muted {
                return list.SetOverlayIcon(self.0, HICON::default(), &words);
            }
            let size = GetSystemMetrics(SM_CXSMICON).max(16) as usize;
            let icon = icon_of(mute::badge(size), size)?;
            let result = list.SetOverlayIcon(self.0, icon, &words);
            let _ = DestroyIcon(icon);
            result
        }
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

/// A logo as an icon, to be destroyed by the caller. It can show that the microphone is
/// muted.
pub fn icon(logo: Logo, size: i32, is_muted: bool) -> windows::core::Result<HICON> {
    let size = size.max(16) as usize;
    let mut pixels = logo.paint(size);
    if is_muted {
        mute::mark(&mut pixels, size);
    }
    icon_of(pixels, size)
}

/// From RGBA pixels, to be destroyed by the caller.
fn icon_of(mut pixels: Vec<u8>, size: usize) -> windows::core::Result<HICON> {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    // The alpha channel decides, so the mask is empty. Its rows are words.
    let mask = vec![0u8; size.div_ceil(16) * 2 * size];
    // SAFETY: both bitmaps have the size that belongs to these dimensions.
    unsafe {
        CreateIcon(
            None,
            size as i32,
            size as i32,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr(),
        )
    }
}

/// # Safety
/// The bitmap has to be valid or null.
unsafe fn pixels(bitmap: HBITMAP, [width, height]: [usize; 2]) -> Option<ColorImage> {
    if bitmap.is_invalid() {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // From top to bottom.
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bytes = vec![0u8; width * height * 4];
    // SAFETY: the buffer has the size that the header describes.
    let lines = unsafe {
        let screen = GetDC(None);
        let buffer = Some(bytes.as_mut_ptr().cast());
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            buffer,
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        lines
    };
    if lines != height as i32 {
        return None;
    }
    // Old icons have no transparency in the colours.
    let is_opaque = bytes.chunks_exact(4).all(|p| p[3] == 0);
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        if is_opaque {
            pixel[3] = 255;
        }
    }
    Some(ColorImage::from_rgba_unmultiplied([width, height], &bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "opens a console window for a moment"]
    fn a_program_starts_in_its_own_folder() {
        let folder = std::env::temp_dir().join("amber-eq open test");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let program = folder.join("tool.cmd");
        std::fs::write(&program, "@echo off\r\necho here> started\r\n").unwrap();
        shell_open(&program.to_string_lossy()).unwrap();
        // The name in the script is relative.
        let started = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            folder.join("started").exists()
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(&folder);
        assert!(started);
    }

    #[test]
    fn automatic_start_follows_the_new_name_of_the_file() {
        let new = Path::new(r"C:\Apps\amber-eq.exe");
        let outdated = |entry: &str, is_there: bool| is_outdated(entry, new, |_| is_there);
        assert!(outdated(r#""C:\Apps\rust-eq.exe" --minimized"#, true));
        assert!(outdated(r#""D:\Old\rust-eq.exe" --minimized"#, false));
        // Another copy that the user still has, and the present file.
        assert!(!outdated(r#""D:\Old\rust-eq.exe" --minimized"#, true));
        assert!(!outdated(r#""C:\Apps\amber-eq.exe" --minimized"#, false));
        assert!(!outdated("something else", false));
    }
}
