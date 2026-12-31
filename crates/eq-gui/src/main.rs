// Do not open a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backend;
mod finding;
mod games;
mod headphones;
mod logo;
mod measuring;
mod mixer;
mod model;
mod mute;
mod outputs;
#[cfg(windows)]
mod platform;
#[cfg(windows)]
mod shortcut;
mod sounds;
mod theme;
#[cfg(windows)]
mod tray;
mod ui;
mod updates;
mod voice;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use eframe::egui::{IconData, ViewportBuilder, ViewportId};
use ui::glass::Glass;

/// Where the settings and the autostart are found. It stays when the app gets another name.
const ID: &str = "rust-eq";
/// Argument for starting in the background.
const MINIMIZED: &str = "--minimized";

fn main() -> eframe::Result {
    #[cfg(windows)]
    eq_core::set_language(platform::language());
    #[cfg(windows)]
    let instance = if is_separate() {
        None
    } else {
        match platform::SingleInstance::acquire(logo::NAME) {
            None => return Ok(()),
            instance => {
                // Most users have no such entry.
                let _ = platform::adopt_autostart();
                instance
            }
        }
    };
    // What a download has left that did not end.
    #[cfg(windows)]
    updates::discard();
    let result = run();
    #[cfg(windows)]
    if let Err(e) = &result {
        platform::show_error(
            logo::NAME,
            &eq_core::tr!("시작하지 못했습니다: {e}", "Couldn't start: {e}"),
        );
    }
    #[cfg(windows)]
    {
        // The next version could not start otherwise.
        drop(instance);
        updates::restart();
    }
    result
}

fn run() -> eframe::Result {
    let has = |argument| std::env::args().any(|arg| arg == argument);
    let in_background = has(MINIMIZED);
    let outcome = match (has(updates::UPDATED), has(updates::RESTORED)) {
        (true, _) => Some(app::AfterUpdate::Updated),
        (_, true) => Some(app::AfterUpdate::Restored),
        _ => None,
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(logo::NAME)
            // Without this it would be the one of egui. The backend sets ours.
            .with_icon(IconData::default())
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([980.0, 640.0]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        logo::NAME,
        options,
        Box::new(|cc| {
            #[cfg(windows)]
            let backend = {
                let window = platform::MainWindow::new(cc).ok_or("no window")?;
                window.style_title_bar();
                if in_background {
                    window.conceal();
                }
                backend::SystemBackend::new(window)?
            };
            #[cfg(not(windows))]
            let backend = backend::demo::DemoBackend::new();
            let mut app = app::App::new(&cc.egui_ctx, &data_dir(), Box::new(backend));
            for window in [ViewportId::ROOT, app::menu_window()] {
                let gl = cc.gl.as_ref();
                let glass = gl.map(|gl| Glass::install(&cc.egui_ctx, window, gl));
                if let Some(Ok(glass)) = glass {
                    app.use_glass(glass);
                }
            }
            if in_background {
                app.start_hidden();
            }
            if let Some(outcome) = outcome {
                app.start_after_update(outcome);
            }
            Ok(Box::new(app))
        }),
    )
}

/// Overrides where the settings are, for test runs.
const DATA: &str = "RUST_EQ_DATA";

/// A test run must not touch what the installed app is doing.
#[cfg(windows)]
fn is_separate() -> bool {
    std::env::var_os(DATA).is_some()
}

fn data_dir() -> PathBuf {
    std::env::var_os(DATA)
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join(ID)))
        .unwrap_or_else(|| std::env::temp_dir().join(ID))
}

/// A thread that has panicked leaves nothing behind that would be worse than old.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
