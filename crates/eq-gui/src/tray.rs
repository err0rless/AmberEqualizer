//! The icon in the notification area, on a thread of its own.
//!
//! Windows does not let a hidden window paint, and eframe only runs the app when
//! the window paints. So this thread also keeps the app going meanwhile.

use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eq_core::tr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCSTR, PCWSTR, Result, w};

use crate::backend::{TrayCommand, TrayMenu};
use crate::lock;
use crate::logo::Logo;
use crate::platform::{MainWindow, icon};

/// From the icon, with the mouse message.
const WM_ICON: u32 = WM_APP;
/// The tooltip has changed.
const WM_UPDATE: u32 = WM_APP + 1;
const WM_EXPLAIN: u32 = WM_APP + 2;
/// With the position in `Logo::ALL`.
const WM_LOGO: u32 = WM_APP + 3;
const ICON_ID: u32 = 1;
/// Time between two updates of the app while its window is hidden.
const PULSE_MS: u32 = 500;
/// Windows allows five seconds for the end of a program when it shuts down.
const TIME_TO_END: Duration = Duration::from_secs(4);

pub struct Tray {
    window: Handle,
    menu: Arc<Mutex<TrayMenu>>,
    commands: Receiver<TrayCommand>,
    /// Disconnected once the thread has ended.
    alive: Receiver<()>,
}

#[derive(Clone, Copy)]
struct Handle(HWND);
// SAFETY: messages can be posted to a window from every thread.
unsafe impl Send for Handle {}

impl Tray {
    pub fn start(app: MainWindow) -> std::io::Result<Self> {
        let menu = Arc::new(Mutex::new(TrayMenu::default()));
        let (send, commands) = mpsc::channel();
        let (ready, window) = mpsc::channel();
        let (running, alive) = mpsc::channel();
        let shared = menu.clone();
        thread::Builder::new()
            .name("eq-tray".into())
            .spawn(move || {
                let _running: Sender<()> = running;
                run(app, shared, send, &ready);
            })?;
        let window = window
            .recv()
            .unwrap_or_else(|_| Err(windows::core::Error::empty()))?;
        Ok(Self {
            window,
            menu,
            commands,
            alive,
        })
    }

    pub fn command(&self) -> Option<TrayCommand> {
        self.commands.try_recv().ok()
    }

    pub fn set_menu(&self, menu: TrayMenu) {
        let mut current = lock(&self.menu);
        let renamed = current.title != menu.title;
        *current = menu;
        drop(current);
        if renamed {
            self.post(WM_UPDATE);
        }
    }

    /// Tells the user where the app has gone.
    pub fn explain(&self) {
        self.post(WM_EXPLAIN);
    }

    pub fn set_logo(&self, logo: Logo) {
        self.post_with(WM_LOGO, logo as usize);
    }

    fn post(&self, message: u32) {
        self.post_with(message, 0);
    }

    fn post_with(&self, message: u32, value: usize) {
        // SAFETY: plain call, a window that is gone is an error.
        let _ = unsafe { PostMessageW(Some(self.window.0), message, WPARAM(value), LPARAM(0)) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.post(WM_CLOSE);
        // Otherwise the icon can outlive the app. The thread may be waiting for
        // this one, so there has to be a limit.
        let _ = self.alive.recv_timeout(Duration::from_millis(200));
    }
}

struct State {
    app: MainWindow,
    menu: Arc<Mutex<TrayMenu>>,
    commands: Sender<TrayCommand>,
    icon: Cell<HICON>,
    /// While Windows starts there may be no place for the icon yet.
    is_added: Cell<bool>,
    /// Sent to all windows when the taskbar has been restarted.
    taskbar_created: u32,
}

fn run(
    app: MainWindow,
    menu: Arc<Mutex<TrayMenu>>,
    commands: Sender<TrayCommand>,
    ready: &Sender<Result<Handle>>,
) {
    use_dark_menus();
    // SAFETY: `state` outlives the window, which only this thread uses.
    unsafe {
        let state = State {
            app,
            menu,
            commands,
            icon: Cell::new(tray_icon(Logo::default())),
            is_added: Cell::new(false),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        let window = match create_window(&state) {
            Ok(window) => window,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        state.add(window);
        SetTimer(Some(window), 1, PULSE_MS, None);
        let _ = ready.send(Ok(Handle(window)));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
        let _ = DestroyIcon(state.icon.get());
    }
}

fn tray_icon(logo: Logo) -> HICON {
    // SAFETY: plain call.
    icon(logo, unsafe { GetSystemMetrics(SM_CXSMICON) }).unwrap_or_default()
}

/// # Safety
/// `state` must outlive the window.
unsafe fn create_window(state: &State) -> Result<HWND> {
    const CLASS: PCWSTR = w!("rust-eq-tray");
    // SAFETY: valid strings and a window procedure that knows about the pointer.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        });
        // Message-only windows do not hear about a new taskbar.
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            CLASS,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        SetWindowLongPtrW(window, GWLP_USERDATA, &raw const *state as isize);
        Ok(window)
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer is null or from `create_window`.
    unsafe {
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *const State;
        if let Some(state) = state.as_ref()
            && state.handle(window, message, wparam, lparam)
        {
            return LRESULT(0);
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

impl State {
    /// Returns whether the message needs nothing else.
    fn handle(&self, window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
        match message {
            WM_ICON => match lparam.0 as u32 {
                WM_LBUTTONUP => self.app.reveal(),
                WM_RBUTTONUP => self.show_menu(window),
                _ => {}
            },
            WM_UPDATE => {
                self.notify(NIM_MODIFY, &self.data(window));
            }
            WM_LOGO => {
                let Some(logo) = Logo::ALL.get(wparam.0) else {
                    return true;
                };
                let old = self.icon.replace(tray_icon(*logo));
                self.notify(NIM_MODIFY, &self.data(window));
                // SAFETY: made by `tray_icon`, and nobody shows it any more.
                let _ = unsafe { DestroyIcon(old) };
            }
            WM_EXPLAIN => {
                let mut data = self.data(window);
                data.uFlags |= NIF_INFO;
                data.dwInfoFlags = NIIF_NONE;
                copy(
                    &mut data.szInfoTitle,
                    tr("계속 동작하고 있습니다", "Still running"),
                );
                copy(
                    &mut data.szInfo,
                    tr(
                        "이 아이콘을 누르면 창이 다시 열립니다. 완전히 끄려면 우클릭 후 종료를 누르세요.",
                        "Click this icon to open the window again. To quit completely, right-click it and choose Quit.",
                    ),
                );
                self.notify(NIM_MODIFY, &data);
            }
            WM_TIMER => {
                if !self.is_added.get() {
                    self.add(window);
                }
                if self.app.is_hidden() {
                    self.app.pulse();
                }
            }
            WM_ENDSESSION if wparam.0 != 0 => {
                // The process is gone as soon as this returns, but it has to save
                // and to restore the volumes of other programs first.
                // That takes more than one update, and the timer of this thread
                // does not run meanwhile.
                let _ = self.commands.send(TrayCommand::EndNow);
                let start = Instant::now();
                while start.elapsed() < TIME_TO_END {
                    self.app.pulse();
                    thread::sleep(Duration::from_millis(50));
                }
            }
            WM_DESTROY => {
                self.notify(NIM_DELETE, &self.data(window));
                // SAFETY: plain call.
                unsafe { PostQuitMessage(0) };
            }
            _ if message == self.taskbar_created => self.add(window),
            _ => return false,
        }
        true
    }

    fn data(&self, window: HWND) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_ICON,
            hIcon: self.icon.get(),
            ..Default::default()
        };
        copy(&mut data.szTip, &lock(&self.menu).title);
        data
    }

    fn add(&self, window: HWND) {
        let data = self.data(window);
        // Adding can report a failure although the icon is there.
        self.is_added
            .set(self.notify(NIM_ADD, &data) || self.notify(NIM_MODIFY, &data));
    }

    /// Returns whether it worked, which needs a taskbar.
    fn notify(
        &self,
        what: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE,
        data: &NOTIFYICONDATAW,
    ) -> bool {
        // SAFETY: the structure is complete.
        unsafe { Shell_NotifyIconW(what, data) }.as_bool()
    }

    fn show_menu(&self, window: HWND) {
        let menu = lock(&self.menu).clone();
        match pick(window, &menu) {
            Ok(Some(Choice::Open)) => self.app.reveal(),
            Ok(Some(Choice::Command(command))) => {
                let _ = self.commands.send(command);
                self.app.pulse();
            }
            Ok(None) | Err(_) => {}
        }
    }
}

enum Choice {
    Open,
    Command(TrayCommand),
}

/// Shows the menu at the cursor until the user has decided.
fn pick(window: HWND, content: &TrayMenu) -> Result<Option<Choice>> {
    let mut choices = Vec::new();
    // SAFETY: the menus live until `DestroyMenu`, which includes the submenu.
    unsafe {
        let menu = CreatePopupMenu()?;
        let mut add = |menu: HMENU, text: &str, checked: bool, choice: Choice| {
            choices.push(choice);
            let flags = if checked { MF_CHECKED } else { MF_UNCHECKED };
            // An ampersand would underline the next letter.
            let text = HSTRING::from(text.replace('&', "&&"));
            AppendMenuW(menu, MF_STRING | flags, choices.len(), &text)
        };
        let line = |menu| AppendMenuW(menu, MF_SEPARATOR, 0, None);
        add(menu, tr("열기", "Open"), false, Choice::Open)?;
        SetMenuDefaultItem(menu, 0, 1)?;
        line(menu)?;
        for (text, on, command) in [
            (
                tr("이퀄라이저", "Equalizer"),
                content.equalizer,
                TrayCommand::Equalizer,
            ),
            (
                tr("마이크 소음 제거", "Microphone noise removal"),
                content.microphone,
                TrayCommand::Microphone,
            ),
        ] {
            add(menu, text, on, Choice::Command(command))?;
        }
        let presets = CreatePopupMenu()?;
        for (i, group) in content.presets.iter().enumerate() {
            if i > 0 {
                line(presets)?;
            }
            for (id, name) in group {
                let current = content.preset.as_ref() == Some(id);
                let command = TrayCommand::Preset(id.clone());
                add(presets, name, current, Choice::Command(command))?;
            }
        }
        let title = HSTRING::from(tr("프리셋", "Presets"));
        AppendMenuW(menu, MF_POPUP, presets.0 as usize, &title)?;
        line(menu)?;
        add(
            menu,
            tr("종료", "Quit"),
            false,
            Choice::Command(TrayCommand::Quit),
        )?;

        let mut at = POINT::default();
        GetCursorPos(&mut at)?;
        // Otherwise a click elsewhere would not close it.
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let picked = TrackPopupMenu(menu, flags, at.x, at.y, None, window, None).0 as usize;
        DestroyMenu(menu)?;
        Ok(picked
            .checked_sub(1)
            .map(|index| choices.swap_remove(index)))
    }
}

/// Copies as much as fits, with the terminating zero.
fn copy(target: &mut [u16], text: &str) {
    let mut used = 0;
    for c in text.chars() {
        let mut units = [0; 2];
        let units = c.encode_utf16(&mut units);
        if used + units.len() >= target.len() {
            break;
        }
        target[used..used + units.len()].copy_from_slice(units);
        used += units.len();
    }
    target[used..].fill(0);
}

/// Menus are light otherwise, whatever the theme is. Windows has no documented
/// way for that, the usual one is missing in old versions.
fn use_dark_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FORCE_DARK: i32 = 2;
    // SAFETY: the function has had this number and signature since Windows 10
    // 1903, and before that it took a BOOL, which is as large.
    unsafe {
        let Ok(library) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        else {
            return;
        };
        if let Some(function) = GetProcAddress(library, PCSTR(SET_PREFERRED_APP_MODE as *const u8))
        {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(function);
            set(FORCE_DARK);
        }
    }
}
