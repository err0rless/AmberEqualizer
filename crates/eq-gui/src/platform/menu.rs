//! The window of the menu of the tray.

use eframe::egui::{ColorImage, Vec2};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DWMWINDOWATTRIBUTE, DwmFlush};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateRoundRectRgn, DeleteDC, DeleteObject,
    GetDC, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC,
    SRCCOPY, SelectObject, SetWindowRgn,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId, HWND_TOPMOST,
    IsWindowVisible, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, USER_DEFAULT_SCREEN_DPI, WM_NCACTIVATE, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};
use windows::core::HSTRING;

use super::{MainWindow, WINDOW_CLASS, pixels};
use crate::backend::{Edge, MENU_TITLE};
use crate::theme;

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
}
