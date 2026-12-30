//! The icon that is pinned to the taskbar. Windows takes it from a shortcut, also while
//! the app is running, and not from the window.

use std::path::{Path, PathBuf};
use std::{fs, ptr, thread};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile, STGM_READWRITE,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHChangeNotify, ShellLink,
};
use windows::core::{HSTRING, Interface, Result};

use crate::logo::Logo;

const PINNED: &str = r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar";

/// Gives the pinned icon of this program another logo, if there is one, and the present
/// name of the file. Nothing depends on it, so failures are ignored.
pub fn show(logo: Logo) {
    let work = move || {
        // SAFETY: balanced below, on the same thread.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok() {
            let _ = update(logo);
            // SAFETY: see above.
            unsafe { CoUninitialize() };
        }
    };
    // The files may be slow.
    let _ = thread::Builder::new()
        .name("eq-shortcut".into())
        .spawn(work);
}

fn update(logo: Logo) -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let Some(settings) = std::env::var_os("APPDATA") else {
        return Ok(());
    };
    for entry in fs::read_dir(PathBuf::from(settings).join(PINNED))? {
        let path = entry?.path();
        if path.extension().is_some_and(|kind| kind == "lnk") {
            // One that cannot be read belongs to something else.
            let _ = set_icon(&path, &program, logo as i32);
        }
    }
    Ok(())
}

/// `index` is the position of the icon in the program file.
fn set_icon(shortcut: &Path, program: &Path, index: i32) -> Result<()> {
    let old = crate::platform::predecessor(program);
    let read = |path: &[u16]| {
        let length = path.iter().position(|&unit| unit == 0);
        String::from_utf16_lossy(&path[..length.unwrap_or(path.len())])
    };
    let is = |path: &str, file: &Path| path.eq_ignore_ascii_case(&file.to_string_lossy());
    let file = HSTRING::from(shortcut);
    // SAFETY: COM is initialised, and all buffers and strings outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let stored: IPersistFile = link.cast()?;
        stored.Load(&file, STGM_READWRITE)?;
        let mut path = [0; 1024];
        link.GetPath(&mut path, ptr::null_mut(), 0)?;
        let path = read(&path);
        let is_old = is(&path, &old);
        if !is_old && !is(&path, program) {
            return Ok(());
        }
        let (mut path, mut current) = ([0; 1024], 0);
        link.GetIconLocation(&mut path, &mut current)?;
        let path = read(&path);
        // An icon from elsewhere was chosen by the user.
        let is_ours = path.is_empty() || is(&path, program) || is(&path, &old);
        if !is_old && (current == index || !is_ours) {
            return Ok(());
        }
        if is_old {
            link.SetPath(&HSTRING::from(program))?;
        }
        if is_ours {
            link.SetIconLocation(&HSTRING::from(program), index)?;
        }
        stored.Save(&file, true)?;
        let flags = SHCNF_PATHW | SHCNF_FLUSHNOWAIT;
        SHChangeNotify(SHCNE_UPDATEITEM, flags, Some(file.as_ptr().cast()), None);
    }
    Ok(())
}
