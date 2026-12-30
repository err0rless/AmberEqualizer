//! Noise removal, enrollment and the test recording.

use super::*;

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
fn noise_removal_is_light_until_the_best_quality_is_chosen() {
    let mut ui = microphone_page("light");
    ui.click("마이크 소음 제거");
    let light = |ui: &Ui| ui.log.borrow().voice.as_ref().map(|voice| voice.light);
    assert_eq!(light(&ui), Some(true));
    ui.click("품질 우선");
    assert_eq!(light(&ui), Some(false));
    ui.click("가볍게");
    assert_eq!(light(&ui), Some(true));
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

#[test]
fn the_microphone_can_be_muted_for_all_programs() {
    let mut ui = microphone_page("mute");
    let mute = ui.log.borrow().mute.clone();
    assert_eq!(mute.device.as_deref(), Some("m.{mic}"));
    assert_eq!((mute.key, mute.sound), (Some(MuteKey::Pause), true));

    // The key works in the backend, the app only shows what it did.
    ui.log.borrow_mut().mute_status.is_muted = true;
    ui.run();
    assert!(ui.log.borrow().tray.ends_with("마이크 음소거됨"));
    assert!(ui.log.borrow().tray_is_marked);
    ui.harness.get_by_label("음소거되어 있습니다");
    ui.click("음소거 해제");
    assert!(!ui.log.borrow().mute_status.is_muted);
    ui.run();
    assert!(!ui.log.borrow().tray_is_marked);
    ui.harness.get_by_label("꺼져 있습니다");

    ui.wheel(pos2(590.0, 300.0), -40.0);
    ui.harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "음소거")
        .click();
    ui.run();
    assert!(ui.log.borrow().mute_status.is_muted);

    // Another microphone is muted from then on.
    ui.app().model.session.microphone.device = Some("n.{cam}".into());
    ui.run();
    assert_eq!(ui.log.borrow().mute.device.as_deref(), Some("n.{cam}"));
}

#[test]
fn the_mute_key_can_be_changed_and_switched_off() {
    let mut ui = microphone_page("mute-key");
    ui.log.borrow_mut().mute_status.key_is_taken = true;
    ui.wheel(pos2(590.0, 300.0), -40.0);
    assert!(
        ui.harness
            .query_by_label_contains("다른 프로그램이 이 키를")
            .is_some()
    );
    ui.click("음소거 확인음 사용");
    assert!(!ui.log.borrow().mute.sound);
    ui.harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "음소거 단축키")
        .click();
    ui.run();
    ui.click("Scroll Lock");
    assert_eq!(ui.log.borrow().mute.key, Some(MuteKey::ScrollLock));
    ui.harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "음소거 단축키")
        .click();
    ui.run();
    ui.click("사용 안 함");
    assert_eq!(ui.log.borrow().mute.key, None);
    assert!(ui.harness.query_by_label("음소거 확인음 사용").is_none());
}
