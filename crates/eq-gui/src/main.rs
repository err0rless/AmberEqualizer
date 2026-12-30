// Do not open a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backend;
mod finding;
mod games;
mod measuring;
mod mixer;
mod model;
mod outputs;
#[cfg(windows)]
mod platform;
mod theme;
#[cfg(windows)]
mod tray;
mod ui;
mod voice;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use eframe::egui::{IconData, ViewportBuilder};
use ui::glass::Glass;

const TITLE: &str = "rust-eq";
/// Argument for starting in the background.
const MINIMIZED: &str = "--minimized";
/// Vertical extent of the logo's bars, relative to its size.
const LOGO_BARS: [(f32, f32); 3] = [(0.35, 0.85), (0.1, 0.9), (0.25, 0.65)];

fn main() -> eframe::Result {
    #[cfg(windows)]
    let _instance = if is_separate() {
        None
    } else {
        match platform::SingleInstance::acquire(TITLE) {
            None => return Ok(()),
            instance => instance,
        }
    };
    let result = run();
    #[cfg(windows)]
    if let Err(e) = &result {
        platform::show_error(TITLE, &format!("시작하지 못했습니다: {e}"));
    }
    result
}

fn run() -> eframe::Result {
    let in_background = std::env::args().any(|arg| arg == MINIMIZED);
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(icon(64))
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([980.0, 640.0]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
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
            let glass = cc.gl.as_ref().map(|gl| Glass::install(&cc.egui_ctx, gl));
            if let Some(Ok(glass)) = glass {
                app.use_glass(glass);
            }
            if in_background {
                app.start_hidden();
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
        .or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join(TITLE)))
        .unwrap_or_else(|| std::env::temp_dir().join(TITLE))
}

/// A thread that has panicked leaves nothing behind that would be worse than old.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The logo on a rounded square.
fn icon(size: usize) -> IconData {
    /// Points per pixel and direction, for smooth edges.
    const FINE: usize = 4;
    let color_at = |x: f32, y: f32| {
        let radius = 0.22;
        let dx = (radius - x).max(x - (1.0 - radius)).max(0.0);
        let dy = (radius - y).max(y - (1.0 - radius)).max(0.0);
        if dx.hypot(dy) > radius {
            return None;
        }
        let on_bar = LOGO_BARS.iter().enumerate().any(|(i, (top, bottom))| {
            let center = 0.27 + 0.23 * i as f32;
            (x - center).abs() <= 0.0625 && (*top..=*bottom).contains(&y)
        });
        Some(if on_bar { theme::ACCENT } else { theme::RAISED })
    };
    let at = |pixel: usize, part: usize| {
        (pixel as f32 + (part as f32 + 0.5) / FINE as f32) / size as f32
    };
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let parts = (0..FINE * FINE).filter_map(|i| color_at(at(x, i % FINE), at(y, i / FINE)));
            let (mut sum, mut count) = ([0; 3], 0);
            for color in parts {
                let [r, g, b, _] = color.to_array();
                for (sum, part) in sum.iter_mut().zip([r, g, b]) {
                    *sum += part as usize;
                }
                count += 1;
            }
            rgba.extend(sum.map(|sum| (sum / count.max(1)) as u8));
            rgba.push((count * 255 / (FINE * FINE)) as u8);
        }
    }
    IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}
