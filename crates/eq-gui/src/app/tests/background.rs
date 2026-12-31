//! The tray, closing, quitting and starting with Windows.

use super::*;

#[test]
fn starting_with_windows_is_optional() {
    let mut ui = microphone_page("autostart");
    assert!(!ui.log.borrow().autostart);
    ui.click("설정");
    ui.click("PC를 켤 때 자동으로 시작 사용");
    assert!(ui.log.borrow().autostart);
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
    ui.click("마이크 음소거");
    assert!(ui.log.borrow().key_status.is_muted && ui.log.borrow().tray_is_marked);
    ui.click("마이크 음소거");
    assert!(!ui.log.borrow().key_status.is_muted);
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
fn ctrl_w_does_the_same_as_the_button_of_the_window() {
    // Also on another page and with a dialog.
    let mut ui = Ui::new("ctrl-w");
    ui.click("설정");
    ui.app().open(Dialog::Credits);
    ui.key(Modifiers::NONE, Key::W);
    assert!(!ui.log.borrow().hidden);
    ui.key(Modifiers::COMMAND, Key::W);
    assert!(ui.log.borrow().hidden && !ui.app().closing);
    assert_eq!(ui.log.borrow().tray_explained, 1);

    let mut ui = Ui::new("ctrl-w-quits");
    ui.app().model.session.close_to_tray = false;
    ui.key(Modifiers::COMMAND, Key::W);
    assert!(ui.app().closing && !ui.log.borrow().hidden);

    // Others would suddenly hear the noise.
    let mut ui = microphone_page("ctrl-w-asks");
    ui.app().model.session.close_to_tray = false;
    ui.app().model.session.microphone.enabled = true;
    ui.run();
    ui.key(Modifiers::COMMAND, Key::W);
    assert!(!ui.app().closing);
    assert!(matches!(ui.app().dialog, Some(Dialog::ConfirmClose { .. })));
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
