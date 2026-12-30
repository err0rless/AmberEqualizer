//! Drives the complete UI with simulated input.

mod background;
mod clicks;
mod games;
#[cfg(target_os = "linux")]
mod glass;
mod headphones;
mod keys;
mod language;
mod meanwhile;
mod microphone;
mod motion;
mod outputs;
#[cfg(target_os = "linux")]
mod pictures;
mod presets;
#[cfg(target_os = "linux")]
mod screen;
mod setup;
mod sound;
mod updates;
mod volume;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use eframe::egui::{
    Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Shape, Vec2, ViewportEvent,
    ViewportId, pos2, vec2,
};
use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, HarnessBuilder};
use eq_audio::{Facts, HotKey, InstallStep, Mode, Shortcut, Use};

use super::*;
use crate::backend::TrayCommand;
use crate::backend::demo::{DemoBackend, Log};
use crate::finding::Verdict;

struct Ui {
    harness: Harness<'static, App>,
    log: Rc<RefCell<Log>>,
    dir: PathBuf,
}

impl Ui {
    fn new(name: &str) -> Self {
        Self::with(name, |_| {})
    }

    fn with(name: &str, setup: impl FnOnce(&mut DemoBackend)) -> Self {
        let dir = std::env::temp_dir().join(format!("eq-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self::open(dir, setup)
    }

    fn open(dir: PathBuf, setup: impl FnOnce(&mut DemoBackend)) -> Self {
        Self::start(dir, setup, |harness| harness)
    }

    fn start(
        dir: PathBuf,
        setup: impl FnOnce(&mut DemoBackend),
        configure: impl FnOnce(HarnessBuilder<App>) -> HarnessBuilder<App>,
    ) -> Self {
        let mut backend = DemoBackend::new();
        setup(&mut backend);
        let log = backend.log.clone();
        let ctx = Context::default();
        let app = App::new(&ctx, &dir, Box::new(backend));
        let mut styled = false;
        let harness = Harness::builder()
            .with_size([1180.0, 760.0])
            .with_step_dt(1.0 / 60.0);
        let harness = configure(harness).build_state(
            move |ctx, app: &mut App| {
                if !std::mem::replace(&mut styled, true) {
                    theme::apply(ctx);
                    return;
                }
                app.show(ctx);
            },
            app,
        );
        let mut this = Self { harness, log, dir };
        this.run();
        this
    }

    /// Every page fits without scrolling.
    fn tall(mut self) -> Self {
        self.harness.set_size(vec2(1180.0, 1700.0));
        self.run();
        self
    }

    /// Lets about a third of a second pass. The app never stops repainting.
    fn run(&mut self) {
        self.harness.run_steps(20);
    }

    fn app(&mut self) -> &mut App {
        self.harness.state_mut()
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.run();
    }

    /// In points, unlike what the harness says.
    fn rect(&self, label: &str) -> Rect {
        self.harness.get_by_label(label).rect() / self.harness.ctx.pixels_per_point()
    }

    fn center(&self, label: &str) -> Pos2 {
        self.rect(label).center()
    }

    /// Where these words are painted, even if they can hardly be seen yet.
    fn places(&self, words: &str) -> Vec<Rect> {
        let shapes = self.harness.output().shapes.iter();
        let texts = shapes.filter(|clipped| match &clipped.shape {
            Shape::Text(text) => text.galley.text() == words,
            _ => false,
        });
        texts.map(|c| c.shape.visual_bounding_rect()).collect()
    }

    /// A row of the preset list, as opposed to the title of the same name.
    fn preset(&self, name: &str) -> Pos2 {
        let nodes = self.harness.get_all_by_label(name);
        let scale = self.harness.ctx.pixels_per_point();
        let mut rects = nodes.map(|n| n.rect() / scale);
        rects
            .find(|r| r.right() <= 256.0)
            .expect("the preset is listed")
            .center()
    }

    fn event(&mut self, event: Event) {
        self.harness.event(event);
        self.harness.step();
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    fn drag(&mut self, from: Pos2, by: Vec2) {
        self.event(Event::PointerMoved(from));
        self.button(from, true);
        for i in 1..=10 {
            self.event(Event::PointerMoved(from + by * (i as f32 / 10.0)));
        }
        self.button(from + by, false);
        self.run();
    }

    fn double_click(&mut self, at: Pos2) {
        self.event(Event::PointerMoved(at));
        for pressed in [true, false, true, false] {
            self.button(at, pressed);
        }
        self.run();
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.run();
    }

    fn wheel(&mut self, at: Pos2, notches: f32) {
        self.event(Event::PointerMoved(at));
        self.event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, notches),
            modifiers: Modifiers::NONE,
        });
        self.run();
    }

    /// Position of a band's node in the graph.
    fn node(&self, freq: f32, db: f32) -> Pos2 {
        let graph = self.rect("주파수 응답 그래프");
        let left = graph.left() + 46.0;
        let width = graph.width() - 76.0;
        let top = graph.top() + 4.0;
        let height = graph.height() - 28.0;
        pos2(
            left + (freq / 20.0).ln() / 1000f32.ln() * width,
            top + height / 2.0 - db / 18.0 * height / 2.0,
        )
    }

    /// The same for a band of the present preset.
    fn node_of(&mut self, index: usize) -> Pos2 {
        let band = self.app().model.session.profile.bands[index];
        self.node(band.freq, band.gain_db)
    }

    fn gains(&mut self) -> Vec<f32> {
        let bands = &self.app().model.session.profile.bands;
        bands.iter().map(|b| b.gain_db).collect()
    }
}

#[test]
fn controls_have_names_and_fit_the_smallest_window() {
    let mut ui = Ui::new("fit");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.run();
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -10.0));
    let (delete, add) = (ui.center("조절점 삭제 (Delete)"), ui.center("조절점 추가"));
    assert!(add.x - delete.x >= 32.0, "{delete:?} {add:?}");
    ui.click("소리에 따라");
    assert!(ui.harness.get_by_label("기준 크기").rect().width() > 120.0);
    for label in [
        "16k Hz 위 전체",
        "작은 소리 키우기",
        "기준 크기",
        "조절점 추가",
        "이퀄라이저",
    ] {
        for node in ui.harness.get_all_by_label(label) {
            let rect = node.rect();
            assert!(
                rect.right() <= 980.0 && rect.bottom() <= 640.0,
                "{label}: {rect:?}"
            );
        }
    }
}

/// A demo system on which the microphone is ready to use.
fn microphone_page(name: &str) -> Ui {
    let mut ui = Ui::with(name, |b| {
        b.microphones.iter_mut().for_each(|d| d.has_apo = true);
    });
    ui.click("마이크");
    ui
}

/// Waits for background threads.
/// Equalizer APO processes the default output.
fn has_apo(backend: &mut DemoBackend) {
    backend.devices[0].has_apo = true;
}

fn wait_until(ui: &mut Ui, what: &str, done: impl Fn(&mut App) -> bool) {
    for _ in 0..2000 {
        ui.harness.run_steps(2);
        if done(ui.app()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{what} did not happen");
}

#[test]
fn authors_of_the_networks_are_named() {
    let mut ui = Ui::new("credits").tall();
    ui.click("설정");
    ui.click("오픈 소스 정보");
    ui.harness.get_by_label("DPDFNet · 소음 제거");
    ui.click("닫기");
    assert!(ui.harness.query_by_label("DPDFNet · 소음 제거").is_none());
}

fn secondary_click(ui: &mut Ui, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    for pressed in [true, false] {
        ui.event(Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    ui.run();
}

fn command(ui: &mut Ui, command: TrayCommand) {
    ui.log.borrow_mut().commands.push(command);
    ui.run();
}

fn close_window(ui: &mut Ui) {
    let root = ui.harness.input_mut().viewports.entry(ViewportId::ROOT);
    root.or_default().events.push(ViewportEvent::Close);
    ui.harness.step();
    let root = ui.harness.input_mut().viewports.get_mut(&ViewportId::ROOT);
    root.unwrap().events.clear();
    ui.run();
}

fn run_programs(ui: &mut Ui, programs: &[&str]) {
    ui.log.borrow_mut().running = programs.iter().map(|p| p.to_string()).collect();
    ui.harness.run_steps(600);
}

fn selected(ui: &mut Ui) -> String {
    ui.app().model.session.preset_id.clone().unwrap()
}

fn volume_of(ui: &Ui, program: &str) -> eq_audio::Level {
    let log = ui.log.borrow();
    let mut channels = log.mixer.channels.iter();
    channels.find(|c| c.program == program).unwrap().level
}

#[test]
fn the_logo_can_be_chosen() {
    let mut ui = Ui::new("logo").tall();
    ui.app().page = Page::Settings;
    ui.run();
    assert_eq!(ui.log.borrow().logo, Logo::Gem);
    ui.click("곡선 로고");
    assert_eq!(ui.log.borrow().logo, Logo::Split);
    assert_eq!(ui.app().model.session.logo, Logo::Split);
}

#[test]
fn long_names_leave_room_for_the_rest() {
    let name = "SteelSeries Sonar - Gaming(SteelSeries Sonar Virtual Audio Device)";
    let mut ui = Ui::with("long", |b| {
        b.devices[0].name = name.into();
        b.devices[0].has_apo = true;
        b.microphones[0].name = name.into();
    });
    ui.harness.set_size(vec2(980.0, 640.0));
    for page in [Page::Sound, Page::Microphone] {
        ui.app().page = page;
        ui.run();
        let tabs = ui.rect("소리").union(ui.rect("설정"));
        let devices = ui.harness.get_all_by_label(name).map(|n| n.rect());
        let devices: Vec<Rect> = devices.collect();
        // The microphone is on the left and the output on the right.
        assert_eq!(devices.len(), 2);
        for device in devices {
            assert!(!device.intersects(tabs), "{device:?} {tabs:?}");
            assert!(ui.harness.ctx.content_rect().contains_rect(device));
            assert!(device.width() > 100.0 && device.height() < 60.0);
        }
    }
    ui.app().page = Page::Sound;
    let model = &mut ui.app().model;
    model
        .save_as("오버워치 경쟁전용 발소리 강조 새 헤드폰 버전")
        .unwrap();
    model.session.profile.bands[0].gain_db = 3.0;
    ui.run();
    let note = ui.harness.get_by_label("수정됨").rect();
    assert!(note.width() > 30.0, "{note:?}");

    // A dialog does not grow with the name in it.
    ui.app().dialog = Some(Dialog::Output);
    ui.run();
    let (close, wide) = (ui.rect("닫기"), ui.rect("소리 설정 열기"));
    assert!(
        (close.right() - wide.right()).abs() < 1.0,
        "{close:?} {wide:?}"
    );
}

#[test]
fn leaving_a_page_ends_what_belongs_to_it() {
    let mut ui = Ui::with("leave", has_apo);
    ui.click("록");
    ui.click("이퀄라이저");
    ui.click("설정");
    ui.click("점검");
    wait_until(&mut ui, "check", |app| matches!(app.check, Check::Done(_)));
    ui.click("소리");
    ui.click("설정");
    let finding = ui.harness.query_by_label("이퀄라이저가 꺼져 있습니다");
    assert!(finding.is_none());

    ui.click("마이크");
    ui.click("녹음 시작");
    assert!(ui.app().mic.test.is_active());
    ui.click("소리");
    assert!(!ui.app().mic.test.is_active());
}
