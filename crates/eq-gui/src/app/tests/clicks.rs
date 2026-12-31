//! Whoever double clicks everything gets what a single click does.

use eframe::egui::Popup;

use super::*;
use crate::games::Game;

/// By somebody who is not so quick that nothing has moved in between.
fn click_twice(ui: &mut Ui, at: Pos2) {
    ui.event(Event::PointerMoved(at));
    for _ in 0..2 {
        ui.button(at, true);
        ui.button(at, false);
        ui.harness.run_steps(8);
    }
    ui.run();
}

/// A system on which everything works.
fn complete(name: &str) -> Ui {
    Ui::with(name, |b| {
        let devices = b.devices.iter_mut().chain(&mut b.microphones);
        devices.for_each(|d| d.has_apo = true);
    })
}

/// Another height of the dialog must not move something else under the pointer.
#[test]
fn a_dialog_that_changes_takes_only_one_click() {
    let mut ui = Ui::new("relay-twice");
    ui.click("설정하기");
    let relay = |output: Option<&str>| Mode::Relay {
        output: output.map(Into::into),
    };
    for (label, mode) in [
        (
            "설정 없이 임시로 써 보기 (출력 장치 2개 필요, 소리가 조금 늦음)",
            relay(None),
        ),
        ("헤드폰(FiiO K11) (현재 기본 출력)", relay(Some("a"))),
        ("스피커(Realtek(R) Audio)", relay(Some("b"))),
        ("지연 없는 기본 방식으로 돌아가기", Mode::Monitor),
    ] {
        let place = ui.rect(label);
        click_twice(&mut ui, place.center());
        assert_eq!(ui.log.borrow().mode, mode, "{label}");
        assert!(ui.app().dialog.is_some(), "{label} closes it");
        if ui.harness.query_by_label(label).is_some() {
            assert_eq!(ui.rect(label), place, "{label} has moved");
        }
    }
}

#[test]
fn a_dialog_stays_open_and_can_be_typed_in() {
    let mut ui = complete("open-twice");
    ui.click("헤드폰(FiiO K11)");
    let item = ui.center("출력 설정");
    click_twice(&mut ui, item);
    assert!(matches!(ui.app().dialog, Some(Dialog::Output)));
    // A click next to it later on closes it.
    ui.harness.run_steps(20);
    let beside = pos2(20.0, 20.0);
    ui.event(Event::PointerMoved(beside));
    ui.button(beside, true);
    ui.button(beside, false);
    ui.run();
    assert!(ui.app().dialog.is_none());

    let plus = ui.center("현재 설정을 새 프리셋으로 저장");
    click_twice(&mut ui, plus);
    ui.event(Event::Text("밤".into()));
    let name = match &ui.app().dialog {
        Some(Dialog::SaveAs(new)) => new.name.clone(),
        _ => panic!("no dialog"),
    };
    assert_eq!(name, "밤");
}

#[test]
fn nothing_is_recorded_by_accident() {
    let mut ui = microphone_page("record-twice");
    ui.click("마이크 소음 제거");
    ui.harness.run_steps(60);
    let at = ui.center("자동 시작 켜기");
    click_twice(&mut ui, at);
    assert!(ui.app().autostart);
    assert!(ui.rect("녹음 시작").contains(at), "a harmless place");
    assert!(!ui.app().mic.test.is_active());

    let mut ui = microphone_page("enroll-twice");
    ui.click("내 목소리 등록");
    ui.click("읽기 시작");
    wait_until(&mut ui, "enrolment", |app| {
        app.model.session.microphone.voice.print.is_some()
    });
    // To where the dialog has its button.
    let middle = ui.center("다시 등록");
    ui.wheel(middle, -2.0);
    ui.harness.run_steps(60);
    let at = ui.rect("다시 등록").left_center() + vec2(8.0, 0.0);
    click_twice(&mut ui, at);
    assert!(matches!(ui.app().dialog, Some(Dialog::Enroll)));
    assert!(ui.rect("읽기 시작").contains(at), "a harmless place");
    assert!(ui.app().mic.enrollment.is_none());
}

#[test]
fn only_one_game_is_taken_away() {
    let mut ui = complete("game-twice");
    ui.app().page = Page::Games;
    ui.harness.run_steps(60);
    let at = ui.center("오버워치 빼기");
    click_twice(&mut ui, at);
    assert!(
        ui.rect("배틀그라운드 빼기").contains(at),
        "a harmless place"
    );
    let games = &ui.app().model.session.games.list;
    let games: Vec<_> = games.iter().map(Game::title).collect();
    assert_eq!(games, ["배틀그라운드"]);
}

#[test]
fn a_band_is_added_or_taken_away_but_not_both() {
    let mut ui = Ui::new("band-twice");
    let before = ui.gains().len();
    let at = ui.center("조절점 추가");
    click_twice(&mut ui, at);
    assert_eq!(ui.gains().len(), before + 1);
    ui.harness.run_steps(20);
    let at = ui.center("조절점 삭제 (Delete)");
    click_twice(&mut ui, at);
    assert_eq!(ui.gains().len(), before);
}

#[test]
fn a_measurement_is_not_stopped_right_after_the_start() {
    let mut ui = complete("measure-start-twice");
    ui.log.borrow_mut().running = vec!["Overwatch.exe".into()];
    ui.app().page = Page::Games;
    ui.harness.run_steps(60);
    ui.click("오버워치 소리 측정");
    ui.harness.run_steps(60);
    let at = ui.center("측정 시작");
    click_twice(&mut ui, at);
    // It is running or done, but not closed.
    assert!(ui.harness.query_by_label("오버워치 소리 측정").is_some());
    let is_open = ["취소", "닫기"].map(|name| ui.harness.query_by_label(name).is_some());
    assert_ne!(is_open, [false, false]);
}

/// What is behind a menu must not be clicked while it closes.
#[test]
fn a_choice_in_a_menu_ends_there() {
    let mut ui = complete("menu-twice");
    ui.app().page = Page::Games;
    ui.harness.run_steps(60);
    let behind = ui.rect("배틀그라운드 프리셋");
    ui.click("오버워치 프리셋");
    ui.run();
    let names = ui.app().model.library().iter().map(|p| p.name.clone());
    let names: Vec<String> = names.collect();
    let row = names.iter().find_map(|name| {
        let mut rows = ui.harness.query_all_by_label(name);
        rows.find_map(|row| {
            let at = pos2(behind.center().x, row.rect().center().y);
            behind.contains(at).then_some(at)
        })
    });
    click_twice(&mut ui, row.expect("a row in front of the other button"));
    assert!(!Popup::is_any_open(&ui.harness.ctx));
}

#[test]
fn a_second_click_on_the_same_thing_counts() {
    let mut ui = Ui::new("same-twice");
    let at = ui.center("이퀄라이저");
    click_twice(&mut ui, at);
    assert!(ui.app().model.session.enabled);

    ui.click("록");
    let node = ui.node_of(1);
    assert_ne!(ui.gains()[1], 0.0);
    click_twice(&mut ui, node);
    assert_eq!(ui.gains()[1], 0.0);
}

/// Both buttons make room for something else at once.
#[test]
fn a_double_click_only_ends_what_is_off() {
    let mut ui = complete("double-off");
    ui.log.borrow_mut().key_status.is_muted = true;
    ui.app().model.session.enabled = false;
    ui.app().page = Page::Sound;
    ui.run();
    let noise = ui.app().model.session.microphone.enabled;
    for part in [0.2, 0.8] {
        ui.log.borrow_mut().key_status.is_muted = true;
        ui.run();
        let button = ui.rect("마이크 음소거 해제");
        let at = button.lerp_inside(vec2(part, 0.5));
        click_twice(&mut ui, at);
        assert!(!ui.log.borrow().key_status.is_muted);
        assert_eq!(ui.app().model.session.microphone.enabled, noise);
        assert!(!egui::Popup::is_any_open(&ui.harness.ctx));
    }
    let at = ui.center("이퀄라이저 켜기");
    click_twice(&mut ui, at);
    assert!(ui.app().model.session.enabled);
}
