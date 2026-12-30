//! Names, pictures and windows of programs.

use std::path::Path;

use eframe::egui::ColorImage;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, GetIconInfo, GetWindowTextW, GetWindowThreadProcessId, HICON,
    ICONINFO, IsWindowVisible, PrivateExtractIconsW,
};
use windows::core::{BOOL, HSTRING};

use super::pixels;
use crate::backend::{Look, OpenProgram};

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
