//! New versions of the app.

use super::*;
use crate::updates::{Release, Version, own_version};

/// Than any real one.
pub(super) const LATER: Version = Version([1000, 0, 0]);

/// One that the app can install.
pub(super) fn release(version: Version) -> Release {
    Release {
        version,
        size: Some(47_428_096),
    }
}

/// Only the last number is higher.
fn next_version() -> Version {
    let [major, minor, patch] = own_version().0;
    Version([major, minor, patch + 1])
}

/// The next frame is that much later.
fn pass(ui: &mut Ui, seconds: usize) {
    let now = ui.harness.ctx.input(|i| i.time);
    ui.harness.input_mut().time = Some(now + seconds as f64);
    ui.run();
}

/// The settings show a new version.
fn offered(name: &str, setup: impl FnOnce(&mut DemoBackend)) -> Ui {
    let mut ui = Ui::with(name, |b| {
        b.log.borrow_mut().latest_version = Some(release(next_version()));
        setup(b);
    });
    pass(&mut ui, 60);
    ui.click("설정");
    ui
}

#[test]
fn a_new_version_is_shown_in_the_settings() {
    let own = own_version();
    let mut ui = Ui::with("update", |b| {
        b.log.borrow_mut().latest_version = Some(release(own));
    });
    assert_eq!(ui.log.borrow().asked_for_version, 0);
    pass(&mut ui, 60);
    assert_eq!(ui.log.borrow().asked_for_version, 1);
    assert_eq!(ui.app().update(), None);
    ui.click("설정");
    let about = format!("AmberEQ v{own}\n최신 버전입니다.");
    ui.harness.get_by_label(&about);

    ui.log.borrow_mut().latest_version = Some(release(next_version()));
    pass(&mut ui, 24 * 3600 + 120);
    assert_eq!(ui.log.borrow().asked_for_version, 2);
    assert_eq!(ui.app().update(), Some(release(next_version())));
    assert!(ui.harness.query_by_label(&about).is_none());
    ui.harness.get_by_label_contains("47MB를 받아");
    ui.click("새로운 점");
    assert_eq!(ui.log.borrow().opened, ["releases"]);
}

#[test]
fn a_version_without_a_signature_is_installed_by_hand() {
    let mut ui = Ui::with("unsigned", |b| {
        let unsigned = Release {
            version: LATER,
            size: None,
        };
        b.log.borrow_mut().latest_version = Some(unsigned);
    });
    pass(&mut ui, 60);
    ui.click("설정");
    assert!(ui.harness.query_by_label("업데이트").is_none());
    ui.click("받으러 가기");
    assert_eq!(ui.log.borrow().opened, ["releases"]);
}

#[test]
fn the_app_restarts_after_the_download() {
    let mut ui = offered("install", |b| {
        b.log.borrow_mut().update_done = Some(0.4);
    });
    ui.click("업데이트");
    assert_eq!(ui.log.borrow().opened, ["update"]);
    ui.harness.get_by_label_contains("받는 중");
    assert_eq!(ui.log.borrow().installed_update, None);
    assert!(!ui.app().closing);

    // Nothing asks for another version meanwhile, even much later.
    pass(&mut ui, 25 * 3600);
    assert_eq!(ui.log.borrow().asked_for_version, 1);

    ui.log.borrow_mut().update_done = None;
    ui.run();
    assert_eq!(ui.log.borrow().installed_update, Some(false));
    assert!(ui.app().closing);
}

/// Nobody wants a window to appear that was closed before.
#[test]
fn a_hidden_app_starts_hidden_again() {
    let mut ui = offered("install-hidden", |b| {
        b.log.borrow_mut().update_done = Some(0.4);
    });
    ui.click("업데이트");
    ui.log.borrow_mut().hidden = true;
    ui.log.borrow_mut().update_done = None;
    ui.run();
    assert_eq!(ui.log.borrow().installed_update, Some(true));
}

#[test]
fn a_game_is_not_interrupted() {
    let play = |ui: &mut Ui, programs: &[&str]| {
        ui.log.borrow_mut().running = programs.iter().map(|p| p.to_string()).collect();
        for _ in 0..4 {
            pass(ui, 20);
        }
    };
    let mut ui = offered("install-game", |b| {
        b.log.borrow_mut().update_done = Some(0.4);
    });
    // It cannot be started during a game.
    play(&mut ui, &["Overwatch.exe"]);
    ui.harness.get_by_label_contains("게임이 끝난 뒤에");
    ui.click("업데이트");
    assert!(ui.log.borrow().opened.is_empty());

    // The game starts during the download.
    play(&mut ui, &[]);
    ui.click("업데이트");
    play(&mut ui, &["Overwatch.exe"]);
    ui.log.borrow_mut().update_done = None;
    ui.run();
    ui.harness.get_by_label_contains("게임이 끝나면");
    assert_eq!(ui.log.borrow().installed_update, None);
    // Not even if the sound does not follow it.
    ui.app().model.session.games.list[0].automatic = false;
    play(&mut ui, &["Overwatch.exe"]);
    ui.app().model.session.games.enabled = false;
    play(&mut ui, &["Overwatch.exe"]);
    ui.harness.get_by_label_contains("게임이 끝나면");
    assert_eq!(ui.log.borrow().installed_update, None);
    play(&mut ui, &[]);
    assert_eq!(ui.log.borrow().installed_update, Some(false));
}

#[test]
fn a_fetched_version_can_still_be_refused() {
    let mut ui = offered("install-refused", |b| {
        b.log.borrow_mut().update_done = Some(0.4);
    });
    ui.click("업데이트");
    ui.click("취소");
    ui.harness.get_by_label("업데이트");
    assert_eq!(ui.log.borrow().discarded_updates, 0);

    ui.click("업데이트");
    // The dialog would be gone after a restart.
    ui.app().open(Dialog::Credits);
    ui.log.borrow_mut().update_done = None;
    ui.run();
    assert_eq!(ui.log.borrow().installed_update, None);
    ui.app().cancel_update();
    ui.app().dialog = None;
    ui.run();
    assert_eq!(ui.log.borrow().discarded_updates, 1);
    assert_eq!(ui.log.borrow().installed_update, None);
    assert!(!ui.app().closing);
}

#[test]
fn a_failed_update_gives_the_reason_and_can_be_repeated() {
    let mut ui = offered("install-fails", |b| {
        b.log.borrow_mut().update_error = Some("no internet".into());
    });
    ui.click("업데이트");
    ui.harness.get_by_label("no internet");
    assert!(!ui.app().closing);
    ui.click("직접 받기");
    assert_eq!(ui.log.borrow().opened, ["update", "releases"]);

    ui.log.borrow_mut().broken = true;
    ui.click("다시 시도");
    ui.harness.get_by_label_contains("파일을 바꾸지 못했습니다");
    assert_eq!(ui.log.borrow().discarded_updates, 1);
    assert!(!ui.app().closing);

    ui.log.borrow_mut().broken = false;
    ui.click("다시 시도");
    assert!(ui.app().closing);
}

#[test]
fn the_version_before_hears_that_the_new_one_works() {
    let mut ui = Ui::new("updated");
    assert!(!ui.log.borrow().confirmed_start);
    ui.app().start_after_update(AfterUpdate::Restored);
    ui.run();
    assert!(
        ui.app()
            .toast
            .as_ref()
            .unwrap()
            .detail
            .contains("되돌렸습니다")
    );
    assert!(!ui.log.borrow().confirmed_start);

    ui.app().toast = None;
    ui.app().start_after_update(AfterUpdate::Updated);
    ui.harness.step();
    assert!(!ui.log.borrow().confirmed_start);
    ui.run();
    assert!(
        ui.app()
            .toast
            .as_ref()
            .unwrap()
            .title
            .contains("업데이트했습니다")
    );
    assert!(ui.log.borrow().confirmed_start);
}

#[test]
fn the_first_message_counts_from_when_it_is_seen() {
    let mut ui = Ui::new("first-message");
    ui.log.borrow_mut().hidden = true;
    ui.app().start_after_update(AfterUpdate::Updated);
    pass(&mut ui, 60);
    ui.log.borrow_mut().hidden = false;
    ui.run();
    pass(&mut ui, 4);
    assert!(ui.app().toast.is_some());
    pass(&mut ui, 3);
    assert!(ui.app().toast.is_none());
}

#[test]
fn nobody_is_asked_when_it_is_turned_off() {
    let mut ui = Ui::with("no-update", |b| {
        b.log.borrow_mut().latest_version = Some(release(LATER));
    })
    .tall();
    ui.click("설정");
    ui.click("새 버전 확인 사용");
    pass(&mut ui, 3 * 3600);
    assert_eq!(ui.log.borrow().asked_for_version, 0);
    ui.click("새 버전 확인 사용");
    assert_eq!(ui.log.borrow().asked_for_version, 1);
    assert_eq!(ui.app().update(), Some(release(LATER)));
}

#[test]
fn the_user_can_look_for_a_new_version_at_any_time() {
    let mut ui = Ui::new("look-now").tall();
    ui.click("설정");
    ui.click("새 버전 확인 사용");
    pass(&mut ui, 60);
    assert_eq!(ui.log.borrow().asked_for_version, 0);
    ui.click("지금 확인");
    assert_eq!(ui.log.borrow().asked_for_version, 1);
    ui.harness.get_by_label_contains("확인하지 못했습니다");

    ui.log.borrow_mut().latest_version = Some(release(own_version()));
    ui.click("지금 확인");
    ui.harness.get_by_label_contains("최신 버전입니다");
    ui.log.borrow_mut().latest_version = Some(release(LATER));
    ui.click("지금 확인");
    ui.harness.get_by_label("업데이트");
    // It still doesn't look by itself.
    pass(&mut ui, 48 * 3600);
    assert_eq!(ui.log.borrow().asked_for_version, 3);
    assert_eq!(ui.app().update(), Some(release(LATER)));
}

#[test]
fn it_tries_again_without_the_internet() {
    let mut ui = Ui::new("offline");
    pass(&mut ui, 60);
    assert_eq!(ui.log.borrow().asked_for_version, 1);
    assert!(ui.app().toast.is_none());
    ui.log.borrow_mut().latest_version = Some(release(LATER));
    pass(&mut ui, 3700);
    assert_eq!(ui.app().update(), Some(release(LATER)));
}
