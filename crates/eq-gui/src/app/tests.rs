//! Drives the complete UI with simulated input.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use eframe::egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Vec2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use eq_audio::Mode;

use super::*;
use crate::backend::demo::{DemoBackend, Log};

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
        let mut backend = DemoBackend::new();
        setup(&mut backend);
        let log = backend.log.clone();
        let ctx = Context::default();
        let app = App::new(&ctx, &dir, Box::new(backend));
        let mut styled = false;
        let harness = Harness::builder()
            .with_size([1180.0, 760.0])
            .with_step_dt(1.0 / 60.0)
            .build_state(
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

    fn center(&self, label: &str) -> Pos2 {
        self.harness.get_by_label(label).rect().center()
    }

    /// A row of the preset list, as opposed to the title of the same name.
    fn preset(&self, name: &str) -> Pos2 {
        let nodes = self.harness.get_all_by_label(name);
        let mut rects = nodes.map(|n| n.rect());
        rects
            .find(|r| r.right() <= 248.0)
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

    /// Position of a band's node in the graph.
    fn node(&self, freq: f32, db: f32) -> Pos2 {
        let graph = self.harness.get_by_label("주파수 응답 그래프").rect();
        let left = graph.left() + 40.0;
        let width = graph.width() - 58.0;
        let top = graph.top() + 14.0;
        let height = graph.height() - 42.0;
        pos2(
            left + (freq / 20.0).ln() / 1000f32.ln() * width,
            top + height / 2.0 - db / 18.0 * height / 2.0,
        )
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
    ui.drag(at, vec2(0.0, -30.0));
    let dragged = ui.gains()[3];
    assert!(dragged > 5.0 && dragged < 10.0, "{dragged}");

    ui.event(Event::PointerMoved(at));
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 2.0),
        modifiers: Modifiers::NONE,
    });
    ui.run();
    assert!((ui.gains()[3] - dragged - 1.0).abs() < 1e-4);
    ui.double_click(at);
    assert_eq!(ui.gains()[3], 0.0);
}

#[test]
fn leveling_is_part_of_the_preset() {
    let mut ui = Ui::new("leveling");
    let at = ui.center("작은 소리 키우기");
    ui.drag(at, vec2(0.0, -40.0));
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
    ui.click("헤드폰(FiiO K11)  (현재 기본 출력)");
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
fn missing_apo_leads_to_the_download() {
    let mut ui = Ui::with("missing", |b| b.apo_installed = false);
    ui.click("다운로드 페이지");
    assert_eq!(ui.log.borrow().opened, ["website"]);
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
    for label in [
        "16k Hz 위 전체",
        "작은 소리 키우기",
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
    ui.click("      마이크(fifine Microphone)");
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
    ui.click("      녹음 시작");
    let log = ui.log.clone();
    wait_until(&mut ui, "playback", |_| log.borrow().played == 1);
    ui.run();
    ui.click("      처리 전");
    assert_eq!(ui.log.borrow().played, 2);
    ui.run();
    ui.app().model.session.microphone.voice.suppression = 0.3;
    ui.click("      처리 후");
    let log = ui.log.clone();
    wait_until(&mut ui, "second playback", |_| log.borrow().played == 3);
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
    ui.click("      헤드폰(FiiO K11)");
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
    assert!(matches!(ui.app().dialog, Some(Dialog::SaveAs(_))));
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
    ui.app().model.add_preset("조용히", profile).unwrap();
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
    let mut ui = microphone_page("credits");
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
    let slider = ui.center("250 Hz 주변만");
    secondary_click(&mut ui, slider);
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
    ui.drag(at, vec2(0.0, -10.0));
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
    let at = ui.center("소음 제거 강도");
    ui.event(Event::PointerMoved(at));
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, -3.0),
        modifiers: Modifiers::NONE,
    });
    ui.run();
    let voice = &ui.app().model.session.microphone.voice;
    assert_eq!(voice.suppression, 1.0);
}
