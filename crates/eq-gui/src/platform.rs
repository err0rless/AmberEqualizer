//! Window integration that eframe does not cover.

use std::io;
use std::path::Path;

use eframe::egui::{ColorImage, Vec2};
use eq_core::{Language, tr};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_CLOAK, DWMWA_CLOAKED, DWMWINDOWATTRIBUTE, DwmFlush,
    DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateRoundRectRgn, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    HBITMAP, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC, SRCCOPY,
    SelectObject, SetWindowRgn,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, EnumWindows, FindWindowExW, FindWindowW, GWL_EXSTYLE, GetIconInfo,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, HICON,
    HWND_TOPMOST, ICON_BIG, ICON_SMALL, ICONINFO, IsIconic, IsWindowVisible, MB_ICONERROR,
    MessageBoxW, PostMessageW, PrivateExtractIconsW, SM_CXICON, SM_CXSMICON,
    SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, USER_DEFAULT_SCREEN_DPI,
    WM_NCACTIVATE, WM_PAINT, WM_SETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

use crate::backend::{Edge, Look, MENU_TITLE, OpenProgram};
use crate::logo::Logo;
use crate::theme;

/// Of the windows that winit makes.
const WINDOW_CLASS: PCWSTR = w!("Window Class");

/// Held for the lifetime of the process.
pub struct SingleInstance(#[expect(dead_code)] HANDLE);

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
                return Some(Self(mutex));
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

/// Opens a program, a website or a page of the Windows settings.
pub fn shell_open(target: &str) -> io::Result<()> {
    let target = HSTRING::from(target);
    // SAFETY: all pointers are valid for the duration of the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &target,
            PCWSTR::null(),
            PCWSTR::null(),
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
                let Ok(new) = icon(logo, GetSystemMetrics(size)) else {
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

/// The window of the menu in the notification area. eframe makes it, but it can neither
/// place it on a screen with another scale nor see what lies behind it.
pub struct MenuWindow(HWND);

impl MenuWindow {
    /// The one of this process.
    pub fn find() -> Option<Self> {
        let title = HSTRING::from(MENU_TITLE);
        let mut last = None;
        loop {
            // SAFETY: plain calls with valid strings.
            unsafe {
                let window = FindWindowExW(None, last, WINDOW_CLASS, &title).ok()?;
                let mut id = 0;
                GetWindowThreadProcessId(window, Some(&mut id));
                if id == std::process::id() {
                    return Some(Self(window));
                }
                last = Some(window);
            }
        }
    }

    /// Puts it next to a place on the screen and lets it paint without being seen. Returns
    /// what lies behind it. With that its edge looks as if one could see through. A window
    /// that is really transparent depends on the graphics driver.
    pub fn place(&self, at: [i32; 2], size: Vec2, edge: Edge) -> windows::core::Result<ColorImage> {
        // SAFETY: plain calls with structures of the right size.
        unsafe {
            let at = POINT { x: at[0], y: at[1] };
            let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok()?;
            let (mut dpi, mut same) = (0, 0);
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same)?;
            let scale = dpi as f32 / USER_DEFAULT_SCREEN_DPI as f32;
            let [width, height] = [size.x, size.y].map(|n| (n * scale).round() as i32);
            let around = (edge.width * scale).round() as i32;
            let place = menu_place([at.x, at.y], [width, height], info.rcWork, scale);
            let [left, top] = place.map(|start| start - around);
            let [width, height] = [width, height].map(|length| length + 2 * around);

            self.set_attribute(DWMWA_CLOAK, 1);
            if IsWindowVisible(self.0).as_bool() {
                // It must not see itself.
                let _ = DwmFlush();
            }
            let behind = screen([left, top], [width, height]);
            // Not in the taskbar.
            let style = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            let style = style & !(WS_EX_APPWINDOW.0 as isize) | WS_EX_TOOLWINDOW.0 as isize;
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, style);
            let _ = SetWindowSubclass(self.0, Some(without_title), 0, 0);
            // On a screen with another scale it changes its size by itself first.
            for _ in 0..2 {
                let (above, how) = (Some(HWND_TOPMOST), SWP_NOACTIVATE);
                SetWindowPos(self.0, above, left, top, width, height, how)?;
            }
            let round = (2.0 * edge.radius * scale).round() as i32;
            let shape = CreateRoundRectRgn(0, 0, width + 1, height + 1, round, round);
            // From now on it belongs to the window.
            SetWindowRgn(self.0, Some(shape), true);
            let _ = ShowWindow(self.0, SW_SHOWNOACTIVATE);
            Ok(behind.unwrap_or_else(|| ColorImage::filled([1, 1], theme::CANVAS)))
        }
    }

    /// Lets the user see it. It gets the keyboard, and closes when that goes elsewhere.
    pub fn show(&self) {
        self.set_attribute(DWMWA_CLOAK, 0);
        // SAFETY: plain call.
        let _ = unsafe { SetForegroundWindow(self.0) };
    }

    fn set_attribute(&self, attribute: DWMWINDOWATTRIBUTE, value: u32) {
        MainWindow(self.0).set_attribute(attribute, value);
    }
}

/// Windows paints an old title bar over a window with a shape when that gets or loses the
/// keyboard, although winit has hidden the bar.
unsafe extern "system" fn without_title(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // By this value Windows knows that it must not paint.
    let is_title = message == WM_NCACTIVATE;
    let lparam = if is_title { LPARAM(-1) } else { lparam };
    // SAFETY: only hands on what Windows has sent.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// What the screen shows at this place.
fn screen(at: [i32; 2], size: [i32; 2]) -> Option<ColorImage> {
    let [width, height] = size;
    // SAFETY: everything is freed once, and the bitmap is no longer in use when it is read.
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let [x, y] = at;
        let result = BitBlt(memory, 0, 0, width, height, Some(screen), x, y, SRCCOPY);
        SelectObject(memory, old);
        let image = pixels(bitmap, size.map(|length| length as usize));
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        let mut image = image.filter(|_| result.is_ok())?;
        for pixel in &mut image.pixels {
            *pixel = pixel.to_opaque();
        }
        Some(image)
    }
}

/// Above the pointer and centred on it, as far as the screen has room besides the taskbar.
fn menu_place(at: [i32; 2], size: [i32; 2], room: RECT, scale: f32) -> [i32; 2] {
    let gap = (12.0 * scale).round() as i32;
    let fit = |place: i32, size: i32, from: i32, to: i32| {
        // The start is what counts if it does not fit at all.
        place.min(to - gap - size).max(from + gap)
    };
    [
        fit(at[0] - size[0] / 2, size[0], room.left, room.right),
        fit(at[1] - gap - size[1], size[1], room.top, room.bottom),
    ]
}

/// A logo as an icon, to be destroyed by the caller.
pub fn icon(logo: Logo, size: i32) -> windows::core::Result<HICON> {
    let size = size.max(16) as usize;
    let mut pixels = logo.paint(size);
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

/// Reads name and icon from the file of a program. The program is not touched.
pub fn look_at(path: &Path) -> Look {
    Look {
        name: description(path).filter(|name| !name.is_empty()),
        icon: file_icon(path),
    }
}

/// The description that the task manager shows, too.
fn description(path: &Path) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: the buffer has the size that Windows asked for. The values lie inside
    // of it and are read with the length that belongs to them.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut info = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, info.as_mut_ptr().cast()).ok()?;
        let query = |key: &str| {
            let mut value = std::ptr::null_mut();
            let mut length = 0;
            let found = VerQueryValueW(
                info.as_ptr().cast(),
                &HSTRING::from(key),
                &mut value,
                &mut length,
            );
            (found.as_bool() && length > 0).then_some((value.cast::<u16>(), length as usize))
        };
        let (language, bytes) = query("\\VarFileInfo\\Translation")?;
        if bytes < 4 {
            return None;
        }
        let (language, code_page) = (language.read_unaligned(), language.add(1).read_unaligned());
        let key = format!("\\StringFileInfo\\{language:04x}{code_page:04x}\\FileDescription");
        let (text, length) = query(&key)?;
        let text: Vec<u16> = (0..length)
            .map(|i| text.add(i).read_unaligned())
            .take_while(|c| *c != 0)
            .collect();
        Some(String::from_utf16_lossy(&text).trim().to_string())
    }
}

fn file_icon(path: &Path) -> Option<ColorImage> {
    /// Enough for screens with a scale of 200 %.
    const SIZE: usize = 48;
    let mut name = [0u16; 260];
    let text = HSTRING::from(path);
    if text.len() >= name.len() {
        return None;
    }
    name[..text.len()].copy_from_slice(&text);
    let mut icons = [HICON::default()];
    let size = SIZE as i32;
    // SAFETY: all handles are checked and freed once, the pixels fit the header.
    unsafe {
        PrivateExtractIconsW(&name, 0, size, size, Some(&mut icons), None, 0);
        let icon = icons[0];
        if icon.is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let result = GetIconInfo(icon, &mut info);
        let _ = DestroyIcon(icon);
        result.ok()?;
        let image = pixels(info.hbmColor, [SIZE; 2]);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        image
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_stays_on_the_screen() {
        let room = RECT {
            left: 1920,
            top: 0,
            right: 3840,
            bottom: 1040,
        };
        let place = |x, y| menu_place([x, y], [300, 500], room, 1.0);
        assert_eq!(place(2500, 1060), [2350, 528]);
        assert_eq!(place(3800, 1000), [3528, 488]);
        // The taskbar is at the top.
        assert_eq!(place(1930, 10), [1932, 12]);
    }

    #[test]
    fn programs_have_a_name_and_an_icon() {
        let look = look_at(Path::new(r"C:\Windows\explorer.exe"));
        assert!(
            look.name
                .is_some_and(|name| name.contains("Explorer") || name.contains("탐색기"))
        );
        let icon = look.icon.unwrap();
        assert_eq!(icon.size, [48, 48]);
        let clear = icon.pixels.iter().filter(|p| p.a() == 0).count();
        let solid = icon.pixels.iter().filter(|p| p.a() == 255).count();
        assert!(clear > 100 && solid > 500, "{clear} {solid}");
        if let Some(path) = std::env::var_os("RUST_EQ_ICON") {
            std::fs::write(path, icon.as_raw()).unwrap();
        }
        let missing = look_at(Path::new(r"C:\no such program.exe"));
        assert!(missing.name.is_none() && missing.icon.is_none());
    }
}
