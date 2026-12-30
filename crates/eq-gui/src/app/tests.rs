//! Drives the complete UI with simulated input.

mod clicks;
#[cfg(target_os = "linux")]
mod glass;
mod language;
mod meanwhile;
mod motion;
#[cfg(target_os = "linux")]
mod pictures;
#[cfg(target_os = "linux")]
mod screen;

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
use eq_audio::{Facts, Mode, Use};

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
fn choosing_a_preset_reaches_equalizer_apo() {
    let mut ui = Ui::new("preset");
    ui.click("발소리 강조");
    let expected = ui.app().model.library().get("factory.fps").unwrap();
    let expected = expected.profile.clone();
    assert_eq!(ui.log.borrow().apo, Some(Some(expected)));

    ui.click("이퀄라이저");
    assert_eq!(ui.log.borrow().apo, Some(None));
    ui.key(Modifiers::NONE, Key::Space);
    assert!(matches!(ui.log.borrow().apo, Some(Some(_))));
}

#[test]
fn dragging_a_node_is_one_undo_step() {
    let mut ui = Ui::new("drag");
    let from = ui.node(1000.0, 0.0);
    let to = ui.node(2000.0, 6.0);
    ui.drag(from, to - from);
    let band = ui.app().model.session.profile.bands[5];
    assert!((band.freq - 2000.0).abs() <= 50.0, "{band:?}");
    assert!((band.gain_db - 6.0).abs() <= 0.1, "{band:?}");
    assert_eq!(ui.app().model.selected_band, Some(5));
    ui.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(ui.gains(), [0.0; 10]);
    assert!(!ui.app().model.can_undo());
    ui.key(Modifiers::COMMAND, Key::Y);
    assert!((ui.gains()[5] - 6.0).abs() <= 0.1);
}

#[test]
fn sliders_react_to_drag_wheel_and_double_click() {
    let mut ui = Ui::new("slider");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -60.0));
    let dragged = ui.gains()[3];
    assert!(dragged > 5.0 && dragged < 10.0, "{dragged}");
    assert_eq!(ui.app().model.session.profile.bands[3].freq, 250.0);

    // The node is further up, this is its line.
    ui.wheel(at, 2.0);
    assert!((ui.gains()[3] - dragged - 1.0).abs() < 1e-4);
    ui.double_click(at);
    assert_eq!(ui.gains()[3], 0.0);
}

#[test]
fn the_wheel_on_a_node_changes_its_width() {
    let mut ui = Ui::new("width");
    let node = ui.node(250.0, 0.0);
    let q = |ui: &mut Ui| ui.app().model.session.profile.bands[3].q;
    let before = q(&mut ui);
    ui.wheel(node, 2.0);
    assert!(q(&mut ui) < 0.9 * before);
    ui.wheel(node, -2.0);
    assert!((q(&mut ui) - before).abs() < 0.02);
    assert_eq!(ui.gains(), [0.0; 10]);
}

#[test]
fn quick_clicks_on_two_nodes_only_select() {
    let mut ui = Ui::new("two-nodes");
    ui.app().model.select_preset("factory.rock");
    ui.run();
    let before = ui.gains();
    let nodes = [ui.node_of(1), ui.node_of(2)];
    for (i, at) in nodes.into_iter().enumerate() {
        ui.event(Event::PointerMoved(at));
        ui.button(at, true);
        ui.button(at, false);
        assert_eq!(ui.app().model.selected_band, Some(i + 1));
    }
    assert_eq!(ui.gains(), before);
}

#[test]
fn leveling_is_part_of_the_preset() {
    let mut ui = Ui::new("leveling");
    let at = ui.center("작은 소리 키우기");
    ui.drag(at, vec2(100.0, 0.0));
    let leveling = ui.app().model.session.profile.leveling;
    assert!(leveling > 0.2 && leveling < 0.6, "{leveling}");
    let sent = ui.log.borrow().apo.clone().unwrap().unwrap();
    assert_eq!(sent.leveling, leveling);
    ui.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(ui.app().model.session.profile.leveling, 0.0);
}

#[test]
fn bands_can_be_added_and_removed() {
    let mut ui = Ui::new("bands");
    let at = ui.node(700.0, 5.0);
    ui.double_click(at);
    assert_eq!(ui.gains().len(), 11);
    let band = ui.app().model.session.profile.bands[5];
    assert!((band.freq - 700.0).abs() < 10.0 && (band.gain_db - 5.0).abs() < 0.2);
    ui.key(Modifiers::NONE, Key::Delete);
    assert_eq!(ui.gains().len(), 10);
    ui.click("조절점 추가");
    assert_eq!(ui.gains().len(), 11);
}

#[test]
fn a_new_preset_is_saved_renamed_and_deleted() {
    let mut ui = Ui::new("save");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    ui.click("새 프리셋으로 저장");
    // The suggested name is selected, so typing replaces it.
    ui.event(Event::Text("내 게임".into()));
    ui.key(Modifiers::NONE, Key::Enter);
    let id = ui.app().model.session.preset_id.clone().unwrap();
    assert_eq!(ui.app().model.preset().unwrap().name, "내 게임");
    assert!(!ui.app().model.is_modified());

    let row = ui.preset("내 게임");
    ui.event(Event::PointerMoved(row));
    ui.run();
    ui.click("내 게임 메뉴");
    ui.click("이름 변경");
    ui.event(Event::Text("랭크".into()));
    ui.click("저장");
    assert_eq!(ui.app().model.library().get(&id).unwrap().name, "랭크");

    let row = ui.preset("랭크");
    ui.event(Event::PointerMoved(row));
    ui.run();
    ui.click("랭크 메뉴");
    ui.click("삭제");
    assert!(ui.app().model.library().get(&id).is_none());
    ui.click("실행 취소");
    assert!(ui.app().model.library().get(&id).is_some());
}

#[test]
fn switching_presets_can_bring_edits_back() {
    let mut ui = Ui::new("switch");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let edited = ui.gains();
    ui.click("록");
    assert_ne!(ui.gains(), edited);
    ui.click("실행 취소");
    assert_eq!(ui.gains(), edited);
}

#[test]
fn setup_explains_itself_and_opens_the_tool() {
    let mut ui = Ui::new("setup");
    ui.click("설정하기");
    ui.click("설정 시작");
    assert_eq!(ui.log.borrow().opened, ["device selector"]);
}

#[test]
fn relay_asks_for_another_default_device() {
    let mut ui = Ui::new("relay");
    ui.click("설정하기");
    ui.click("설정 없이 임시로 써 보기 (출력 장치 2개 필요, 소리가 조금 늦음)");
    ui.click("헤드폰(FiiO K11) (현재 기본 출력)");
    assert_eq!(
        ui.log.borrow().mode,
        Mode::Relay {
            output: Some("a".into())
        }
    );
    let dialog_and_banner = ui.harness.get_all_by_label("소리 설정 열기").count();
    assert_eq!(dialog_and_banner, 2);
}

#[test]
fn a_long_name_does_not_hide_which_output_is_the_default() {
    let name = "SteelSeries Sonar - Gaming(SteelSeries Sonar Virtual Audio Device)";
    let mut ui = Ui::with("relay-long", |b| b.devices[0].name = name.into());
    ui.click("설정하기");
    ui.click("설정 없이 임시로 써 보기 (출력 장치 2개 필요, 소리가 조금 늦음)");
    let row = ui.rect(&format!("{name} (현재 기본 출력)"));
    let notes = ui.places("현재 기본 출력");
    assert_eq!(notes.len(), 1);
    assert!(row.contains_rect(notes[0]), "{row:?} {notes:?}");
}

#[test]
fn missing_apo_leads_to_the_download() {
    let mut ui = Ui::with("missing", |b| b.apo_installed = false);
    ui.click("다운로드 페이지");
    assert_eq!(ui.log.borrow().opened, ["website"]);
}

#[test]
fn a_band_can_depend_on_the_sound() {
    let mut ui = Ui::new("dynamic");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, 25.0));
    let gain = ui.gains()[3];
    assert!(gain < -2.0);
    ui.click("소리에 따라");
    let sent = |ui: &Ui| ui.log.borrow().apo.clone().unwrap().unwrap().bands[3];
    assert_eq!(sent(&ui).threshold_db, Some(-30.0));

    // It works while the sound is louder than the threshold.
    let share = |ui: &mut Ui| ui.app().follower.as_ref().unwrap().share(3);
    let slider = ui.harness.get_by_label("기준 크기").rect();
    ui.drag(slider.center(), vec2(slider.width(), 0.0));
    assert_eq!(sent(&ui).threshold_db, Some(0.0));
    ui.run();
    assert_eq!(share(&mut ui), 0.0);
    ui.drag(
        slider.right_center() - vec2(4.0, 0.0),
        vec2(-slider.width(), 0.0),
    );
    assert_eq!(sent(&ui).threshold_db, Some(-60.0));
    ui.run();
    assert!(share(&mut ui) > 0.9);

    ui.click("항상");
    assert_eq!(sent(&ui).threshold_db, None);
    assert_eq!(ui.gains()[3], gain);
}

#[test]
fn everything_is_restored_after_a_restart() {
    let mut ui = Ui::new("restart");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let gains = ui.gains();
    ui.harness.run_steps(80);
    let mut again = Ui::open(ui.dir.clone(), |_| {});
    assert_eq!(again.gains(), gains);
}

#[test]
fn autoeq_files_can_be_imported() {
    let file = std::env::temp_dir().join(format!("eq-app-{}-HD 600.txt", std::process::id()));
    std::fs::write(
        &file,
        "Preamp: -3 dB\nFilter 1: ON PK Fc 100 Hz Gain 3 dB Q 1\n",
    )
    .unwrap();
    let mut ui = Ui::with("import", |b| b.import = Some(file.clone()));
    ui.click("가져오기 (Equalizer APO, AutoEq)");
    assert_eq!(ui.gains(), [3.0]);
    let name = ui.app().model.preset().unwrap().name.clone();
    assert!(name.ends_with("HD 600"), "{name}");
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
fn the_microphone_is_filtered_independently_of_the_equalizer() {
    let mut ui = microphone_page("mic");
    assert_eq!(ui.log.borrow().voice, None);
    ui.click("마이크 소음 제거");
    assert_eq!(ui.log.borrow().voice, Some(VoiceConfig::default()));
    assert_eq!(ui.log.borrow().microphone.as_deref(), Some("{mic}"));

    // Neither switching the equalizer off nor the relay may disable it.
    ui.click("소리");
    ui.click("이퀄라이저");
    assert_eq!(ui.log.borrow().apo, Some(None));
    ui.app().model.session.method = OutputMethod::Relay;
    ui.run();
    assert_eq!(ui.log.borrow().microphone.as_deref(), Some("{mic}"));

    ui.click("마이크");
    ui.key(Modifiers::NONE, Key::Space);
    assert_eq!(ui.log.borrow().voice, None);
    assert_eq!(ui.log.borrow().microphone, None);
}

#[test]
fn another_microphone_can_be_chosen() {
    let mut ui = microphone_page("mic-choice");
    ui.click("마이크 소음 제거");
    ui.click("마이크(fifine Microphone)");
    ui.click("마이크(HD Webcam)");
    assert_eq!(ui.log.borrow().microphone.as_deref(), Some("{cam}"));
}

#[test]
fn enrolling_locks_the_microphone_to_the_user() {
    let mut ui = microphone_page("enroll");
    ui.click("내 목소리 등록");
    ui.click("읽기 시작");
    wait_until(&mut ui, "enrolment", |app| {
        app.model.session.microphone.voice.print.is_some()
    });
    ui.run();
    assert!(ui.app().dialog.is_none());
    assert!(ui.app().model.session.microphone.voice.lock);
    assert!(ui.app().model.session.microphone.enabled);
    ui.click("다른 사람 목소리 막기 사용");
    assert!(!ui.app().model.session.microphone.voice.lock);
}

#[test]
fn a_test_recording_plays_the_result_with_current_settings() {
    let mut ui = microphone_page("mic-test");
    ui.click("녹음 시작");
    let log = ui.log.clone();
    wait_until(&mut ui, "playback", |_| log.borrow().played == 1);
    ui.run();
    assert!(
        ui.harness
            .query_by_label_contains("음량이 적당합니다")
            .is_some()
    );
    ui.click("처리 전");
    assert_eq!(ui.log.borrow().played, 2);
    ui.run();
    ui.app().model.session.microphone.voice.suppression = 0.3;
    ui.click("처리 후");
    let log = ui.log.clone();
    wait_until(&mut ui, "second playback", |_| log.borrow().played == 3);
}

#[test]
fn tone_and_volume_are_sent_to_the_microphone() {
    let mut ui = microphone_page("tone");
    ui.click("마이크 소음 제거");
    let middle = pos2(590.0, 300.0);
    ui.wheel(middle, -20.0);
    ui.click("또렷하게");
    ui.click("음량 자동 맞춤 사용");
    let wanted = VoiceConfig {
        tone: eq_voice::Tone::Clear,
        leveling: true,
        ..VoiceConfig::default()
    };
    assert_eq!(ui.log.borrow().voice, Some(wanted));
}

#[test]
fn microphone_setup_opens_the_tool() {
    let mut ui = Ui::new("mic-setup");
    ui.click("마이크");
    assert!(ui.harness.query_by_label("설정하기").is_none());
    ui.click("마이크 소음 제거");
    ui.click("설정하기");
    ui.click("설정 시작");
    assert_eq!(ui.log.borrow().opened, ["device selector"]);
}

#[test]
fn starting_with_windows_is_optional() {
    let mut ui = microphone_page("autostart");
    assert!(!ui.log.borrow().autostart);
    ui.click("설정");
    ui.click("PC를 켤 때 자동으로 시작 사용");
    assert!(ui.log.borrow().autostart);
}

#[test]
fn a_deleted_preset_survives_choosing_another_one() {
    let mut ui = Ui::new("delete-select");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let id = {
        let model = &mut ui.app().model;
        model.save_as("랭크").unwrap();
        model.session.preset_id.clone().unwrap()
    };
    let ctx = ui.harness.ctx.clone();
    ui.app().preset_action(&ctx, Action::Delete(id.clone()));
    ui.run();
    ui.click("록");
    ui.click("실행 취소");
    assert!(ui.app().model.library().get(&id).is_some());
    assert_eq!(
        ui.app().model.session.preset_id.as_deref(),
        Some("factory.rock")
    );
}

#[test]
fn the_relay_is_not_offered_while_the_equalizer_works() {
    let mut ui = Ui::with("no-relay", |b| b.devices[0].has_apo = true);
    ui.click("헤드폰(FiiO K11)");
    ui.click("소리 설정 열기");
    let link = ui.harness.query_by_label_contains("임시로 써 보기");
    assert!(link.is_none());
}

#[test]
fn failed_setup_stays_visible_until_it_works() {
    let mut ui = Ui::with("broken", |b| {
        b.devices[0].has_apo = true;
        b.log.borrow_mut().broken = true;
    });
    ui.harness.run_steps(60 * 10);
    assert!(ui.harness.query_by_label("다시 시도").is_some());
    ui.log.borrow_mut().broken = false;
    ui.click("다시 시도");
    assert!(ui.harness.query_by_label("다시 시도").is_none());
    assert!(matches!(ui.log.borrow().apo, Some(Some(_))));
}

#[test]
fn holding_the_button_plays_the_original_as_loud() {
    let mut ui = Ui::new("compare");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.run();
    let original = ui.log.borrow().apo.clone().unwrap().unwrap();
    assert!(original.bands.is_empty());
    assert_eq!(original.effective_preamp_db(), normal.effective_preamp_db());
    ui.button(at, false);
    ui.run();
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn a_click_beside_the_dialog_keeps_the_name() {
    let mut ui = Ui::new("beside");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    ui.click("새 프리셋으로 저장");
    let beside = pos2(1100.0, 700.0);
    ui.event(Event::PointerMoved(beside));
    ui.button(beside, true);
    ui.button(beside, false);
    ui.run();
    assert!(matches!(ui.app().dialog, Some(Dialog::SaveAs(..))));
    ui.key(Modifiers::NONE, Key::Escape);
    assert!(ui.app().dialog.is_none());
}

#[test]
fn a_low_manual_preamp_stays_as_it_is() {
    let mut ui = Ui::new("preamp-range");
    let profile = Profile {
        preamp_db: -22.0,
        auto_preamp: false,
        ..Profile::flat()
    };
    ui.app().model.add_preset("조용히", profile).1.unwrap();
    ui.run();
    assert_eq!(ui.app().model.session.profile.preamp_db, -22.0);
    assert!(!ui.app().model.is_modified());
}

#[test]
fn closing_while_comparing_restores_the_profile() {
    let mut ui = Ui::new("compare-close");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.run();
    assert_ne!(ui.log.borrow().apo, Some(Some(normal.clone())));
    eframe::App::on_exit(ui.app(), None);
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn authors_of_the_networks_are_named() {
    let mut ui = Ui::new("credits");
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

#[test]
fn bands_can_be_deleted_from_both_menus() {
    let mut ui = Ui::new("menus");
    let line = ui.center("250 Hz 주변만") + vec2(0.0, 60.0);
    secondary_click(&mut ui, line);
    ui.click("삭제");
    assert_eq!(ui.gains().len(), 9);
    let node = ui.node(1000.0, 0.0);
    secondary_click(&mut ui, node);
    ui.click("삭제");
    assert_eq!(ui.gains().len(), 8);
}

#[test]
fn deleting_a_dragged_band_leaves_the_others_alone() {
    let mut ui = Ui::new("drag-delete");
    let from = ui.node(1000.0, 0.0);
    ui.event(Event::PointerMoved(from));
    ui.button(from, true);
    ui.event(Event::PointerMoved(from + vec2(5.0, -20.0)));
    ui.event(Event::PointerMoved(from + vec2(5.0, -30.0)));
    ui.key(Modifiers::NONE, Key::Delete);
    ui.event(Event::PointerMoved(from + vec2(5.0, -31.0)));
    assert_eq!(ui.app().model.session.profile.bands[5].freq, 2000.0);
}

#[test]
fn space_switches_once_and_only_without_modifiers() {
    let mut ui = Ui::new("space");
    ui.key(Modifiers::ALT, Key::Space);
    assert!(ui.app().model.session.enabled);
    for _ in 0..5 {
        ui.event(Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        assert!(!ui.app().model.session.enabled);
    }
}

#[test]
fn a_toast_never_undoes_a_later_edit() {
    let mut ui = Ui::new("toast");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let edited = ui.gains();
    ui.click("록");
    ui.click("실행 취소");
    assert_eq!(ui.gains(), edited);

    ui.click("록");
    let node = ui.node_of(2);
    ui.drag(node, vec2(0.0, -30.0));
    assert!(ui.app().model.is_modified());
    assert!(ui.harness.query_by_label("실행 취소").is_none());
}

#[test]
fn leveling_can_be_set_with_the_keyboard() {
    let mut ui = Ui::new("leveling-keys");
    ui.harness.get_by_label("작은 소리 키우기").focus();
    ui.run();
    ui.key(Modifiers::NONE, Key::ArrowUp);
    assert_eq!(ui.app().model.session.profile.leveling, 0.05);
}

#[test]
fn the_wheel_scrolls_the_microphone_page() {
    let mut ui = microphone_page("wheel");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.run();
    let at = ui.center("소음 제거 강도");
    ui.wheel(at, -3.0);
    let voice = &ui.app().model.session.microphone.voice;
    assert_eq!(voice.suppression, 1.0);
    assert!(ui.center("소음 제거 강도").y < at.y - 20.0);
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

/// The menu lies in the main window here, which has no others.
#[test]
fn the_tray_has_a_menu() {
    let mut ui = Ui::new("tray-menu");
    close_window(&mut ui);
    command(&mut ui, TrayCommand::Menu([0, 0]));
    assert!(!ui.app().model.session.microphone.enabled);
    ui.click("마이크 소음 제거");
    assert!(ui.app().model.session.microphone.enabled);
    ui.click("이퀄라이저");
    assert!(!ui.app().model.session.enabled);
    assert_eq!(ui.places("이퀄라이저 꺼짐").len(), 1);
    ui.click("이퀄라이저");
    ui.click("발소리 강조");
    assert_eq!(
        ui.app().model.session.preset_id.as_deref(),
        Some("factory.fps")
    );
    // It stays for the next one.
    assert_eq!(ui.places("발소리 강조").len(), 2);
    assert!(ui.log.borrow().hidden);

    ui.key(Modifiers::NONE, Key::Escape);
    ui.run();
    assert!(ui.app().tray.is_none() && ui.places("발소리 강조").is_empty());
    command(&mut ui, TrayCommand::Menu([0, 0]));
    ui.event(Event::PointerMoved(pos2(20.0, 20.0)));
    ui.button(pos2(20.0, 20.0), true);
    ui.button(pos2(20.0, 20.0), false);
    ui.run();
    assert!(ui.app().tray.is_none());
    command(&mut ui, TrayCommand::Menu([0, 0]));
    ui.click("열기");
    assert!(ui.app().tray.is_none() && !ui.log.borrow().hidden);
}

#[test]
fn closing_the_window_leaves_the_app_running() {
    let mut ui = Ui::new("tray");
    close_window(&mut ui);
    assert!(ui.log.borrow().hidden);
    assert_eq!(ui.log.borrow().tray_explained, 1);
    assert_eq!(ui.log.borrow().mode, Mode::Idle);

    command(&mut ui, TrayCommand::Preset("factory.rock".into()));
    let rock = ui.app().model.library().get("factory.rock").unwrap();
    let rock = rock.profile.clone();
    assert_eq!(ui.log.borrow().apo, Some(Some(rock)));
    assert_eq!(ui.log.borrow().tray, "AmberEQ · 록");
    command(&mut ui, TrayCommand::Equalizer);
    assert_eq!(ui.log.borrow().apo, Some(None));
    assert_eq!(ui.log.borrow().tray, "AmberEQ · 이퀄라이저 꺼짐");

    ui.log.borrow_mut().hidden = false;
    ui.run();
    assert_eq!(ui.log.borrow().mode, Mode::Monitor);
    close_window(&mut ui);
    assert_eq!(ui.log.borrow().tray_explained, 1);
    command(&mut ui, TrayCommand::Quit);
    assert!(ui.app().closing);
}

#[test]
fn a_shutdown_ends_the_app_without_a_question() {
    let mut ui = microphone_page("shutdown");
    ui.click("마이크 소음 제거");
    ui.log.borrow_mut().hidden = true;
    command(&mut ui, TrayCommand::EndNow);
    assert!(ui.app().closing && ui.app().dialog.is_none());
}

#[test]
fn the_setup_is_watched_while_it_is_in_use() {
    let mut ui = Ui::new("watch");
    ui.harness.run_steps(200);
    let verified = ui.log.borrow().verified;
    assert!((1..20).contains(&verified), "{verified}");
    ui.app().model.session.enabled = false;
    ui.harness.run_steps(10);
    let verified = ui.log.borrow().verified;
    ui.harness.run_steps(200);
    assert_eq!(ui.log.borrow().verified, verified);
}

#[test]
fn quitting_asks_while_the_microphone_is_in_use() {
    let mut ui = microphone_page("quit");
    ui.click("마이크 소음 제거");
    close_window(&mut ui);
    assert!(ui.app().dialog.is_none());
    command(&mut ui, TrayCommand::Quit);
    assert!(!ui.log.borrow().hidden && !ui.app().closing);
    ui.click("창만 닫기");
    assert!(ui.log.borrow().hidden && ui.app().dialog.is_none());

    ui.log.borrow_mut().hidden = false;
    ui.app().model.session.close_to_tray = false;
    close_window(&mut ui);
    assert!(!ui.log.borrow().hidden && !ui.app().closing);
    ui.click("종료");
    assert!(ui.app().closing);
}

#[test]
fn a_running_game_changes_the_preset() {
    let mut ui = Ui::new("game");
    ui.click("록");
    ui.log.borrow_mut().hidden = true;
    ui.log.borrow_mut().running = vec!["Discord.exe".into(), "Overwatch.exe".into()];
    ui.harness.run_steps(200);
    let preset = |ui: &mut Ui| ui.app().model.session.preset_id.clone().unwrap();
    assert_eq!(preset(&mut ui), "factory.fps");
    ui.log.borrow_mut().hidden = false;
    ui.app().page = Page::Games;
    ui.run();
    ui.harness.get_by_label("오버워치 실행 중");

    // It is remembered over a restart of the app.
    ui.app().model.save_session().unwrap();
    let mut ui = Ui::open(ui.dir.clone(), |_| {});
    ui.harness.run_steps(200);
    assert_eq!(preset(&mut ui), "factory.rock");
}

fn run_programs(ui: &mut Ui, programs: &[&str]) {
    ui.log.borrow_mut().running = programs.iter().map(|p| p.to_string()).collect();
    ui.harness.run_steps(600);
}

fn selected(ui: &mut Ui) -> String {
    ui.app().model.session.preset_id.clone().unwrap()
}

#[test]
fn a_game_does_not_undo_what_the_user_does_meanwhile() {
    let mut ui = Ui::new("game-choice");
    // Another preset stays.
    ui.click("록");
    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.app().model.select_preset("factory.pop");
    ui.app().model.session.profile.preamp_db = -7.0;
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), "factory.pop");
    assert_eq!(ui.app().model.session.profile.preamp_db, -7.0);

    // A preset that was saved anew during the game comes back like that.
    ui.app().model.save_as("내 것").unwrap();
    let own = selected(&mut ui);
    run_programs(&mut ui, &["Overwatch.exe"]);
    let model = &mut ui.app().model;
    model.select_preset(&own);
    model.session.profile.preamp_db = -9.0;
    model.save().unwrap();
    model.select_preset("factory.fps");
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), own);
    assert_eq!(ui.app().model.session.profile.preamp_db, -9.0);
    assert!(!ui.app().model.is_modified());
}

#[test]
fn a_new_preset_gets_the_sound_that_the_user_wanted_to_save() {
    let mut ui = Ui::new("game-save");
    ui.app().model.session.profile.preamp_db = -5.0;
    ui.app().ask_for_name();
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(selected(&mut ui), "factory.fps");
    ui.click("저장");
    // The game has nothing to do with it and keeps its sound.
    assert_eq!(selected(&mut ui), "factory.fps");
    assert_eq!(preset_of(&mut ui, "Overwatch.exe"), "factory.fps");
    run_programs(&mut ui, &[]);
    let model = &ui.app().model;
    assert!(model.preset().unwrap().is_user() && !model.is_modified());
    assert_eq!(model.session.profile.preamp_db, -5.0);
}

fn preset_of(ui: &mut Ui, program: &str) -> String {
    let games = &ui.app().model.session.games;
    games.find(program).unwrap().preset.clone()
}

#[test]
fn the_sound_of_a_game_is_saved_for_the_game_even_after_it() {
    for ends in [false, true] {
        let mut ui = Ui::new(&format!("game-save-{ends}"));
        ui.click("록");
        run_programs(&mut ui, &["Overwatch.exe"]);
        ui.app().model.session.profile.preamp_db = -5.0;
        ui.app().ask_for_name();
        if ends {
            run_programs(&mut ui, &[]);
        }
        ui.run();
        ui.click("저장");
        let id = preset_of(&mut ui, "Overwatch.exe");
        let saved = ui.app().model.library().get(&id).unwrap();
        assert!(saved.is_user());
        assert_eq!(saved.profile.preamp_db, -5.0);
        let now = selected(&mut ui);
        assert_eq!(now, if ends { "factory.rock" } else { &id });
    }
}

#[test]
fn closing_the_window_ends_what_only_a_held_button_does() {
    let mut ui = Ui::new("compare-hide");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.run();
    assert_ne!(ui.log.borrow().apo, Some(Some(normal.clone())));
    // The release never arrives.
    close_window(&mut ui);
    assert!(ui.app().model.session.close_to_tray && ui.log.borrow().hidden);
    ui.harness.run_steps(200);
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
    command(&mut ui, TrayCommand::Preset("factory.rock".into()));
    ui.harness.run_steps(200);
    let (saved, _) = Model::load(&ui.dir);
    assert_eq!(saved.session.preset_id.as_deref(), Some("factory.rock"));
}

#[test]
fn a_game_can_be_measured() {
    let mut ui = Ui::new("measure");
    ui.click("록");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    ui.app().page = Page::Games;
    ui.run();

    // It has to be running.
    ui.click("오버워치 소리 측정");
    ui.click("측정 시작");
    wait_until(&mut ui, "failure", |app| !app.is_measuring());
    ui.run();
    ui.harness.get_by_label("측정하지 못했습니다");
    ui.click("닫기");

    ui.app().model.session.games.list[0].preset = "factory.flat".into();
    ui.log.borrow_mut().running = vec!["Overwatch.exe".into()];
    ui.click("오버워치 소리 측정");
    ui.harness.get_by_label("측정 시작").click();
    ui.harness.run_steps(2);
    if ui.app().is_measuring() {
        // Without the equalizer.
        let during = ui.log.borrow().apo.clone().unwrap().unwrap();
        assert!(during.bands.is_empty());
    }
    wait_until(&mut ui, "measurement", |app| !app.is_measuring());
    ui.run();
    ui.harness
        .get_by_label("발소리를 더 잘 들리게 할 수 있습니다");
    ui.click("저장하고 사용");
    ui.harness.run_steps(200);
    let model = &ui.app().model;
    let preset = model.preset().unwrap();
    assert_eq!(preset.name, "오버워치 측정");
    assert_eq!(model.session.games.list[0].preset, preset.id);
    let gain = |freq: f32| {
        let bands = &model.session.profile.bands;
        bands.iter().find(|b| b.freq == freq).unwrap().gain_db
    };
    assert!(gain(2000.0) > gain(250.0));

    // Afterwards the usual sound is back.
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), "factory.rock");
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn quitting_while_measuring_restores_the_profile() {
    let with_apo = |b: &mut DemoBackend| b.devices.iter_mut().for_each(|d| d.has_apo = true);
    let mut ui = Ui::with("measure-quit", with_apo);
    ui.click("헤드폰(FiiO K11)");
    ui.click("이 장치만 따로 설정 사용");
    ui.click("닫기");
    ui.click("베이스 부스트");
    let own = ui.log.borrow().own.clone();
    assert_eq!(own.len(), 1);
    let normal = ui.log.borrow().apo.clone();
    ui.app().model.session.games.enabled = false;
    ui.log.borrow_mut().running = vec!["Overwatch.exe".into()];
    ui.app().measuring = Some(Measuring::new("Overwatch.exe".into()));
    let app = ui.app();
    app.measuring
        .as_mut()
        .unwrap()
        .start(&mut *app.backend)
        .unwrap();
    let wanted = app.wanted();
    assert!(wanted.profile.bands.is_empty());
    app.apply(wanted).unwrap();
    assert_ne!(ui.log.borrow().apo, normal);
    // The game may play on any output.
    assert!(ui.log.borrow().own.is_empty());
    eframe::App::on_exit(ui.app(), None);
    assert_eq!(ui.log.borrow().apo, normal);
    assert_eq!(ui.log.borrow().own, own);
}

#[test]
fn a_measurement_ends_with_its_game() {
    let mut ui = Ui::new("measure-end");
    ui.app().page = Page::Games;
    ui.run();
    ui.click("배틀그라운드 소리 측정");
    ui.harness.get_by_label("게임 소리 측정");
    ui.click("배틀그라운드 빼기");
    assert!(ui.app().measuring.is_none());
}

#[test]
fn games_can_be_added_and_removed() {
    let mut ui = Ui::new("games");
    ui.app().page = Page::Games;
    ui.run();
    ui.click("게임 추가");
    ui.click("새 게임  (NewGame.exe)");
    ui.log.borrow_mut().running = vec!["newgame.exe".into()];
    ui.harness.run_steps(200);
    let session = &ui.app().model.session;
    assert_eq!(session.preset_id.as_deref(), Some("factory.fps"));
    ui.click("새 게임 빼기");
    ui.harness.run_steps(200);
    let session = &ui.app().model.session;
    assert_eq!(session.preset_id.as_deref(), Some("factory.flat"));
    assert_eq!(session.games.list.len(), 2);
}

fn titles(ui: &mut Ui) -> Vec<(Verdict, String)> {
    let Check::Done(findings) = &ui.app().check else {
        panic!("the check has not finished");
    };
    findings
        .iter()
        .map(|f| (f.verdict, f.title.clone()))
        .collect()
}

#[test]
fn the_check_names_the_reason() {
    let mut ui = Ui::with("check", |b| {
        b.devices[0].has_apo = true;
        b.log.borrow_mut().facts.playing = vec![Use {
            program: "Discord.exe".into(),
            device: "b".into(),
        }];
    });
    ui.click("록");
    ui.click("설정");
    ui.click("점검");
    let found = titles(&mut ui);
    assert_eq!(found[1].0, Verdict::Good, "{found:?}");
    let discord = "Discord의 소리가 다른 장치로 나갑니다: 스피커(Realtek(R) Audio)";
    assert_eq!(found[2], (Verdict::Bad, discord.into()));
    assert_eq!(found.len(), 3);
    // The proof is only needed for a moment.
    assert_eq!(ui.log.borrow().check, None);

    ui.log.borrow_mut().facts = Facts {
        effects_off: vec!["a".into()],
        ..Facts::default()
    };
    ui.click("다시 점검");
    assert!(titles(&mut ui)[1].1.contains("오디오 향상이 꺼져"));

    ui.log.borrow_mut().facts = Facts::default();
    ui.log.borrow_mut().needs_reboot = true;
    ui.click("다시 점검");
    wait_until(&mut ui, "check", |app| matches!(app.check, Check::Done(_)));
    assert_eq!(titles(&mut ui)[1].0, Verdict::Bad);

    ui.app().model.session.enabled = false;
    ui.click("다시 점검");
    wait_until(&mut ui, "check", |app| matches!(app.check, Check::Done(_)));
    ui.run();
    ui.click("켜기");
    assert!(ui.app().model.session.enabled);
}

fn volume_of(ui: &Ui, program: &str) -> eq_audio::Level {
    let log = ui.log.borrow();
    let mut channels = log.mixer.channels.iter();
    channels.find(|c| c.program == program).unwrap().level
}

#[test]
fn volumes_belong_to_the_running_game() {
    let mut ui = Ui::new("volume");
    assert_eq!(ui.log.borrow().pace, eq_audio::Pace::Off);
    ui.app().page = Page::Volume;
    ui.run();
    assert_eq!(ui.log.borrow().pace, eq_audio::Pace::Fast);
    let slider = ui.harness.get_by_label("Spotify 음량").rect();
    let at = |t: f32| {
        pos2(
            slider.left() + 14.0 + (slider.width() - 28.0) * t,
            slider.center().y,
        )
    };
    ui.drag(at(0.5), vec2(0.0, 0.0) + (at(0.6) - at(0.5)));
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.6);

    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.drag(at(0.6), at(0.2) - at(0.6));
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
    ui.click("Discord 음소거");
    assert!(volume_of(&ui, "Discord.exe").muted);

    // It also ends while nobody looks.
    ui.app().page = Page::Sound;
    run_programs(&mut ui, &[]);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.6);
    assert!(!volume_of(&ui, "Discord.exe").muted);
    assert_eq!(ui.log.borrow().pace, eq_audio::Pace::Off);

    // The next time it is the same, until the user drops it.
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
    ui.app().page = Page::Volume;
    ui.run();
    ui.click("평소 음량으로");
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.6);
    assert!(!volume_of(&ui, "Discord.exe").muted);
}

#[test]
fn the_volume_of_windows_can_be_changed() {
    let mut ui = Ui::new("master");
    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.app().page = Page::Volume;
    ui.run();
    let level = |ui: &Ui| ui.log.borrow().mixer.master.clone().unwrap().level;
    let slider = ui.harness.get_by_label("Windows 전체 음량").rect();
    let from = slider.center();
    ui.drag(from, vec2((slider.width() - 28.0) * 0.2, 0.0));
    assert_eq!(level(&ui).volume, 0.7);
    ui.click("Windows 전체 음소거");
    assert!(level(&ui).muted);
    ui.click("Windows 전체 음소거 해제");
    assert!(!level(&ui).muted);
    // It is no volume of the game, which would be taken back.
    run_programs(&mut ui, &[]);
    assert_eq!(level(&ui).volume, 0.7);

    // The keyboard changes it as well.
    ui.log
        .borrow_mut()
        .mixer
        .master
        .as_mut()
        .unwrap()
        .level
        .volume = 0.3;
    ui.run();
    assert!(ui.harness.query_by_label("Windows 음량").is_some());
    ui.log.borrow_mut().mixer.master = None;
    ui.run();
    assert!(ui.harness.query_by_label("Windows 음량").is_none());
}

#[test]
fn a_volume_can_be_typed() {
    let mut ui = Ui::new("typed");
    ui.app().page = Page::Volume;
    ui.run();
    let level = |ui: &Ui| ui.log.borrow().mixer.master.clone().unwrap().level;
    let enter = |ui: &mut Ui, text: &str, key: Key| {
        ui.click("Windows 전체 퍼센트");
        ui.event(Event::Text(text.into()));
        ui.key(Modifiers::NONE, key);
    };
    enter(&mut ui, "37", Key::Enter);
    assert_eq!(level(&ui).volume, 0.37);
    enter(&mut ui, "64%", Key::Enter);
    assert_eq!(level(&ui).volume, 0.64);
    enter(&mut ui, "250", Key::Enter);
    assert_eq!(level(&ui).volume, 1.0);
    for nonsense in ["", "abc", "NaN"] {
        enter(&mut ui, nonsense, Key::Enter);
        assert_eq!(level(&ui).volume, 1.0);
    }
    enter(&mut ui, "5", Key::Escape);
    assert_eq!(level(&ui).volume, 1.0);

    // Who types a number wants to hear something, even if it is the same one.
    ui.click("Windows 전체 음소거");
    enter(&mut ui, "", Key::Enter);
    assert!(level(&ui).muted);
    enter(&mut ui, "100", Key::Enter);
    assert!(!level(&ui).muted);

    ui.click("Spotify 퍼센트");
    ui.event(Event::Text("45".into()));
    ui.key(Modifiers::NONE, Key::Enter);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.45);
}

#[test]
fn the_output_of_windows_can_be_chosen() {
    let mut ui = Ui::with("choose-output", |b| b.devices[0].has_apo = true);
    ui.app().page = Page::Volume;
    ui.run();
    ui.click("Windows 출력 장치");
    ui.click("스피커(Realtek(R) Audio) (이퀄라이저 없음)");
    assert_eq!(ui.log.borrow().default_output.as_deref(), Some("b"));
    assert_eq!(ui.app().output().unwrap().id, "b");
    assert!(ui.app().chosen_output.is_none());

    ui.log.borrow_mut().broken = true;
    ui.click("Windows 출력 장치");
    ui.click("헤드폰(FiiO K11)");
    assert_eq!(ui.app().output().unwrap().id, "b");
    assert!(ui.app().chosen_output.is_none());

    // The relay listens to the default output, so another one would only confuse.
    ui.app().model.session.method = OutputMethod::Relay;
    ui.run();
    assert!(ui.harness.query_by_label("Windows 출력 장치").is_none());
}

#[test]
fn the_microphone_of_windows_can_be_chosen() {
    let mut ui = Ui::new("choose-input");
    ui.app().page = Page::Volume;
    ui.run();
    let microphones = ui.app().mic.devices.clone();
    let other = microphones.iter().find(|d| !d.is_default).unwrap();
    // The filter goes along, even if it was meant for a certain one.
    let first = microphones.iter().find(|d| d.is_default).unwrap();
    ui.app().model.session.microphone.device = Some(first.id.clone());
    ui.click("Windows 입력 장치");
    ui.click(&other.name);
    let id = Some(&*other.id);
    assert_eq!(ui.log.borrow().default_microphone.as_deref(), id);
    assert_eq!(ui.app().microphone().map(|d| &*d.id), id);
    assert!(ui.log.borrow().default_output.is_none());

    // If Windows refuses, everything stays.
    ui.log.borrow_mut().broken = true;
    ui.click("Windows 입력 장치");
    ui.click(&first.name);
    assert_eq!(ui.app().microphone().map(|d| &*d.id), id);
}

#[test]
fn the_logo_can_be_chosen() {
    let mut ui = Ui::new("logo");
    ui.app().page = Page::Settings;
    ui.run();
    assert_eq!(ui.log.borrow().logo, Logo::Gem);
    ui.click("곡선 로고");
    assert_eq!(ui.log.borrow().logo, Logo::Split);
    assert_eq!(ui.app().model.session.logo, Logo::Split);
}

#[test]
fn music_gets_quieter_during_calls() {
    let mut ui = Ui::new("call");
    ui.app().page = Page::Volume;
    ui.run();
    // It is below the bar at the bottom.
    ui.wheel(ui.center("Spotify 음량"), -20.0);
    ui.click("통화할 때 Spotify 줄이기");
    ui.app().page = Page::Sound;
    ui.run();
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.5);
    ui.log.borrow_mut().mixer.recording = vec!["Discord.exe".into()];
    ui.run();
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
    assert_eq!(volume_of(&ui, "chrome.exe").volume, 0.7);

    // Quitting changes it back.
    eframe::App::on_exit(ui.app(), None);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.5);
    let (saved, _) = Model::load(&ui.dir);
    assert_eq!(saved.session.mixer, ui.app().model.session.mixer);
}

#[test]
fn the_volume_page_fits_the_smallest_window() {
    let mut ui = Ui::new("volume-fit");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.app().page = Page::Volume;
    ui.run();
    for label in ["Discord 음량", "Discord 음소거", "설정"] {
        let rect = ui.harness.get_by_label(label).rect();
        assert!(
            rect.width() > 20.0 && rect.right() <= 980.0,
            "{label}: {rect:?}"
        );
    }
    assert!(ui.harness.get_by_label("Discord 음량").rect().width() > 200.0);
}

#[test]
fn comparing_ends_with_the_page() {
    let mut ui = Ui::new("compare-page");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    assert!(ui.app().comparing);
    // A finished measurement does that.
    ui.app().page = Page::Games;
    ui.run();
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn a_preset_tuned_in_a_game_stays_with_it() {
    let mut ui = Ui::new("tuned");
    ui.click("록");
    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.app().model.session.profile.bands[2].gain_db = -9.0;
    ui.run();
    ui.click("새 프리셋으로 저장");
    ui.click("저장");
    let own = selected(&mut ui);
    let text = ui.app().toast.as_ref().unwrap().text.clone();
    assert!(text.contains("오버워치에 지정"), "{text}");
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), "factory.rock");
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(selected(&mut ui), own);
    assert_eq!(ui.app().model.session.profile.bands[2].gain_db, -9.0);
}

#[test]
fn volumes_of_a_game_do_not_need_its_preset() {
    let mut ui = Ui::new("no-preset");
    let level = eq_audio::Level {
        volume: 0.2,
        muted: false,
    };
    let game = &mut ui.app().model.session.games.list[0];
    game.volumes.insert("Spotify.exe".into(), level);
    game.preset = "user.99".into();
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
}

fn minimise(ui: &mut Ui, on: bool) {
    let root = ui.harness.input_mut().viewports.entry(ViewportId::ROOT);
    root.or_default().minimized = Some(on);
    ui.harness.input_mut().focused = !on;
    ui.run();
}

#[test]
fn a_minimised_window_rests_and_keeps_its_messages() {
    let mut ui = microphone_page("minimised");
    ui.click("마이크 소음 제거");
    ui.app().model.select_preset("factory.rock");
    minimise(&mut ui, true);
    let delay = ui.harness.output().viewport_output[&ViewportId::ROOT].repaint_delay;
    assert!(delay >= Duration::from_millis(200), "{delay:?}");
    run_programs(&mut ui, &["Overwatch.exe"]);
    minimise(&mut ui, false);
    assert!(ui.app().toast.is_some());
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
    let mut ui = Ui::with("leave", |b| b.devices[0].has_apo = true);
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

#[test]
fn a_deletion_is_undone_only_once() {
    let mut ui = Ui::new("delete-twice");
    ui.app().model.session.profile.bands[0].gain_db = 3.0;
    ui.app().model.save_as("랭크").unwrap();
    let id = selected(&mut ui);
    let ctx = ui.harness.ctx.clone();
    ui.app().preset_action(&ctx, Action::Delete(id.clone()));
    ui.run();
    assert!(ui.harness.query_by_label("실행 취소").is_some());
    ui.key(Modifiers::COMMAND, Key::Z);
    assert!(ui.app().model.library().get(&id).is_some());
    assert!(ui.harness.query_by_label("실행 취소").is_none());
}

#[test]
fn a_restart_is_only_asked_for_the_tested_microphone() {
    let mut ui = microphone_page("other-mic");
    let app = ui.app();
    app.model.session.microphone.enabled = true;
    app.mic.unreached = app.microphone().map(|d| d.id.clone());
    app.mic.status.streams = 0;
    assert!(app.needs_reboot());
    let other = app.mic.devices.iter().find(|d| !d.is_default).unwrap();
    app.model.session.microphone.device = Some(other.id.clone());
    assert!(!app.needs_reboot());
}

/// Makes another device the default one in Windows.
fn listen_to(ui: &mut Ui, id: &str) {
    ui.log.borrow_mut().default_output = Some(id.into());
    ui.run();
}

#[test]
fn an_output_can_have_its_own_sound() {
    let with_apo = |b: &mut DemoBackend| b.devices.iter_mut().for_each(|d| d.has_apo = true);
    let mut ui = Ui::with("outputs", with_apo);
    ui.click("록");
    listen_to(&mut ui, "b");
    assert_eq!(ui.app().model.preset().unwrap().name, "록");
    ui.click("스피커(Realtek(R) Audio)");
    ui.click("이 장치만 따로 설정 사용");
    ui.click("닫기");
    ui.click("발소리 강조");
    let library = ui.app().model.library();
    let profile = |id: &str| library.get(id).unwrap().profile.clone();
    let (rock, steps) = (profile("factory.rock"), profile("factory.fps"));
    assert_eq!(ui.log.borrow().apo, Some(Some(rock.clone())));
    assert_eq!(ui.log.borrow().own, [("b".into(), steps.clone())]);

    // Both keep their sound, whichever is in use.
    listen_to(&mut ui, "a");
    assert_eq!(ui.app().model.session.profile, rock);
    assert_eq!(ui.log.borrow().apo, Some(Some(rock.clone())));
    assert_eq!(ui.log.borrow().own, [("b".into(), steps.clone())]);
    listen_to(&mut ui, "b");
    assert_eq!(ui.app().model.session.profile, steps);

    ui.click("스피커(Realtek(R) Audio)  ·  개별 설정");
    ui.click("이 장치만 따로 설정 사용");
    assert_eq!(ui.app().model.session.profile, rock);
    assert!(ui.log.borrow().own.is_empty());
}

#[test]
fn a_preset_is_saved_without_touching_another_output() {
    let with_apo = |b: &mut DemoBackend| b.devices.iter_mut().for_each(|d| d.has_apo = true);
    let mut ui = Ui::with("outputs-save", with_apo);
    ui.click("록");
    listen_to(&mut ui, "b");
    ui.click("스피커(Realtek(R) Audio)");
    ui.click("이 장치만 따로 설정 사용");
    ui.click("닫기");
    ui.app().model.session.profile.bands[0].gain_db = 7.0;
    ui.run();
    ui.click("새 프리셋으로 저장");
    listen_to(&mut ui, "a");
    ui.click("저장");
    let model = &ui.app().model;
    assert_eq!(model.preset().unwrap().name, "록");
    assert!(!model.is_modified());
    let saved = model.library().get("user.1").unwrap();
    assert_eq!(saved.profile.bands[0].gain_db, 7.0);
}

#[test]
fn the_relay_uses_the_sound_of_its_own_output() {
    let with_apo = |b: &mut DemoBackend| b.devices.iter_mut().for_each(|d| d.has_apo = true);
    let mut ui = Ui::with("outputs-relay", with_apo);
    ui.click("헤드폰(FiiO K11)");
    ui.click("이 장치만 따로 설정 사용");
    ui.click("닫기");
    assert_eq!(ui.log.borrow().own.len(), 1);
    ui.app().model.session.method = OutputMethod::Relay;
    ui.app().model.session.relay_output = Some("b".into());
    ui.run();
    // The relay has a single sound, that of the speakers.
    assert_eq!(ui.log.borrow().apo, Some(None));
    assert!(ui.app().model.session.outputs.owner().is_none());
}
