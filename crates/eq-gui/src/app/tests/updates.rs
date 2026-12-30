//! New versions of the app.

use super::*;

/// The next frame is that much later.
fn pass(ui: &mut Ui, seconds: usize) {
    let now = ui.harness.ctx.input(|i| i.time);
    ui.harness.input_mut().time = Some(now + seconds as f64);
    ui.run();
}

#[test]
fn a_new_version_is_shown_in_the_settings() {
    let own = crate::updates::own_version();
    let mut ui = Ui::with("update", |b| {
        b.log.borrow_mut().latest_version = Some(own);
    });
    assert_eq!(ui.log.borrow().asked_for_version, 0);
    pass(&mut ui, 60);
    assert_eq!(ui.log.borrow().asked_for_version, 1);
    assert_eq!(ui.app().update(), None);

    ui.log.borrow_mut().latest_version = Some(own + 1);
    pass(&mut ui, 24 * 3600 + 120);
    assert_eq!(ui.log.borrow().asked_for_version, 2);
    assert_eq!(ui.app().update(), Some(own + 1));
    ui.click("설정");
    ui.click("받으러 가기");
    assert_eq!(ui.log.borrow().opened, ["releases"]);
}

#[test]
fn nobody_is_asked_when_it_is_turned_off() {
    let mut ui = Ui::with("no-update", |b| {
        b.log.borrow_mut().latest_version = Some(1000);
    })
    .tall();
    ui.click("설정");
    ui.click("새 버전 확인 사용");
    pass(&mut ui, 3 * 3600);
    assert_eq!(ui.log.borrow().asked_for_version, 0);
    ui.click("새 버전 확인 사용");
    assert_eq!(ui.log.borrow().asked_for_version, 1);
    assert_eq!(ui.app().update(), Some(1000));
}

#[test]
fn it_tries_again_without_the_internet() {
    let mut ui = Ui::new("offline");
    pass(&mut ui, 60);
    assert_eq!(ui.log.borrow().asked_for_version, 1);
    assert!(ui.app().toast.is_none());
    ui.log.borrow_mut().latest_version = Some(1000);
    pass(&mut ui, 3700);
    assert_eq!(ui.app().update(), Some(1000));
}
