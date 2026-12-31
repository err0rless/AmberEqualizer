//! Pictures of the UI and the time it takes to draw it. Not checked by a test, but
//! a look at any state without a window: see `docs/development/build-and-test.md`.

use std::path::Path;
use std::time::Instant;

use super::screen::Screen;
use super::updates::{LATER, release};
use super::*;
use crate::ui::glass::Glass;

pub const PAGES: [(&str, Page); 5] = [
    ("소리", Page::Sound),
    ("음량", Page::Volume),
    ("마이크", Page::Microphone),
    ("게임", Page::Games),
    ("설정", Page::Settings),
];

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The state of the system for a list of words.
fn system(words: &str) -> impl FnOnce(&mut DemoBackend) + use<'_> {
    move |b| {
        for word in words.split(',') {
            match word.trim() {
                "" => {}
                // Equalizer APO works.
                "apo" => {
                    let devices = b.devices.iter_mut().chain(&mut b.microphones);
                    devices.for_each(|d| d.has_apo = true);
                }
                "muted" => b.log.borrow_mut().key_status.is_muted = true,
                "update" => b.log.borrow_mut().latest_version = Some(release(LATER)),
                // What 'Update' leads to.
                "fetching" => b.log.borrow_mut().update_done = Some(0.4),
                "unfetched" => {
                    let problem = "새 버전을 받지 못했습니다: HTTP 404";
                    b.log.borrow_mut().update_error = Some(problem.into());
                }
                "missing" => b.apo_installed = false,
                // These show once 'Install' was clicked.
                "downloading" => {
                    b.log.borrow_mut().install_step = Some(InstallStep::Downloading(0.4));
                }
                "choosing" => b.log.borrow_mut().install_step = Some(InstallStep::ChoosingDevices),
                "english" => {}
                "broken" => b.log.borrow_mut().broken = true,
                "long" => {
                    let name = "SteelSeries Sonar - Gaming(SteelSeries Sonar Virtual Audio Device)";
                    b.devices[0].name = name.into();
                    b.microphones[0].name = name.into();
                }
                "many" => {
                    let device = b.devices[1].clone();
                    b.devices.extend((1..8).map(|i| eq_audio::Device {
                        id: format!("more {i}"),
                        name: format!("{} {i}", device.name),
                        ..device.clone()
                    }));
                }
                "empty" => b.log.borrow_mut().mixer.channels.clear(),
                "call" => b.log.borrow_mut().mixer.recording = vec!["Discord.exe".into()],
                "game" => b.log.borrow_mut().running = vec!["Overwatch.exe".into()],
                other => panic!("unknown system: {other}"),
            }
        }
    }
}

impl Ui {
    fn picture_of(&mut self, screen: &Screen, path: &Path) {
        screen.save(&self.harness.ctx, self.harness.output(), path);
    }

    /// Runs commands that are separated by `;`.
    fn play(&mut self, script: &str, screen: &Screen, folder: &Path) {
        for command in script.split(';').map(str::trim).filter(|c| !c.is_empty()) {
            let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
            let rest = rest.trim();
            let numbers: Vec<f32> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
            let at = |i: usize| pos2(numbers[i], numbers[i + 1]);
            match name {
                "page" => {
                    let page = PAGES.iter().find(|(name, _)| *name == rest);
                    self.app().page = page.expect("a page").1;
                    self.run();
                }
                "click" => {
                    let at = self.center(rest);
                    self.event(Event::PointerMoved(at));
                    self.button(at, true);
                    self.button(at, false);
                }
                "hover" => self.event(Event::PointerMoved(self.center(rest))),
                "focus" => {
                    self.harness.get_by_label(rest).focus();
                    self.run();
                }
                "preset" => {
                    let at = self.preset(rest);
                    self.event(Event::PointerMoved(at));
                    self.button(at, true);
                    self.button(at, false);
                }
                "menu" => {
                    let preset = rest.strip_prefix("preset ");
                    let at = preset.map(|name| self.preset(name));
                    secondary_click(self, at.unwrap_or_else(|| self.center(rest)));
                }
                "move" => self.event(Event::PointerMoved(at(0))),
                "press" => {
                    self.event(Event::PointerMoved(at(0)));
                    self.button(at(0), true);
                }
                "release" => self.button(at(0), false),
                "drag" => self.drag(at(0), at(2) - at(0)),
                "double" => self.double_click(at(0)),
                "wheel" => self.event(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0.0, numbers[0]),
                    modifiers: Modifiers::NONE,
                }),
                "tray" => super::command(self, TrayCommand::Menu([0, 0])),
                "say" => {
                    let ctx = self.harness.ctx.clone();
                    let (title, detail) = rest.split_once('/').unwrap_or((rest, ""));
                    let toast = match title.strip_prefix('!') {
                        Some(problem) => Toast::problem(problem),
                        None => Toast::done(title),
                    };
                    self.app().notify(&ctx, toast.detail(detail));
                }
                "text" => self.event(Event::Text(rest.into())),
                "key" => self.key(Modifiers::NONE, Key::from_name(rest).expect("a key")),
                "gone" => self.event(Event::PointerGone),
                "close" => close_window(self),
                "run" => self.harness.run_steps(numbers[0] as usize),
                "wait" => std::thread::sleep(Duration::from_millis(numbers[0] as u64)),
                "shot" => self.picture_of(screen, &folder.join(format!("{rest}.png"))),
                other => panic!("unknown command: {other}"),
            }
        }
    }
}

/// The app on such a screen. `None` if the system has none.
pub fn launch(
    name: &str,
    [width, height]: [f32; 2],
    scale: f32,
    words: &str,
) -> Option<(Ui, Screen)> {
    let pixels = [width * scale, height * scale].map(|n| n.round() as u32);
    let screen = Screen::new(pixels)?;
    let dir = std::env::temp_dir().join(format!("eq-app-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // Before anything has a name.
    if words.split(',').any(|word| word.trim() == "english") {
        eq_core::set_own_language(eq_core::Language::English);
    }
    let ui = Ui::start(dir, system(words), |harness| {
        harness
            .with_size([width, height])
            .with_pixels_per_point(scale)
            .renderer(screen.clone())
    });
    let glass = Glass::install(&ui.harness.ctx, ViewportId::ROOT, &screen.gl());
    glass.expect("shaders that work");
    Some((ui, screen))
}

/// `RUST_EQ_SHOTS` is the folder, `RUST_EQ_SCRIPT` what to do.
#[test]
#[ignore = "writes pictures, for people"]
fn pictures() {
    let folder = PathBuf::from(variable("RUST_EQ_SHOTS").expect("RUST_EQ_SHOTS"));
    std::fs::create_dir_all(&folder).unwrap();
    let script = variable("RUST_EQ_SCRIPT").expect("RUST_EQ_SCRIPT");
    let size = variable("RUST_EQ_SIZE").unwrap_or("1180x780".into());
    let size = size.split_once('x').expect("WIDTHxHEIGHT");
    let size = [size.0, size.1].map(|n| n.parse().unwrap());
    let scale = variable("RUST_EQ_SCALE").map_or(1.5, |s| s.parse().unwrap());
    let words = variable("RUST_EQ_SYSTEM").unwrap_or_default();
    let (mut ui, screen) = launch("pictures", size, scale, &words).expect("no EGL");
    ui.play(&script, &screen, &folder);
}

/// Time of the processor for a frame with everything that egui does.
#[test]
#[ignore = "a measurement"]
fn time_for_a_frame() {
    const FRAMES: u32 = 600;
    for (name, page) in PAGES {
        let mut ui = Ui::new("frame");
        ui.app().page = page;
        ui.harness.run_steps(60);
        let start = Instant::now();
        let mut vertices = 0;
        for _ in 0..FRAMES {
            ui.harness.step();
            let output = ui.harness.output();
            let shapes = ui.harness.ctx.tessellate(output.shapes.clone(), 1.5);
            vertices = shapes.iter().fold(0, |sum, shape| match &shape.primitive {
                egui::epaint::Primitive::Mesh(mesh) => sum + mesh.vertices.len(),
                egui::epaint::Primitive::Callback(_) => sum,
            });
        }
        let time = start.elapsed() / FRAMES;
        println!("{name}: {time:?} for a frame, {vertices} vertices");
    }
}
