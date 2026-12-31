//! Equalizer APO, the relay and the check.

use super::*;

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
fn missing_apo_can_be_installed_by_hand() {
    let mut ui = Ui::with("missing", |b| b.apo_installed = false);
    ui.click("직접 받아 설치하기");
    assert_eq!(ui.log.borrow().opened, ["website"]);
    assert!(ui.log.borrow().apo.is_none());
    // The app notices it without a restart.
    ui.log.borrow_mut().apo_appeared = true;
    ui.harness.run_steps(200);
    assert!(matches!(ui.log.borrow().apo, Some(Some(_))));
    ui.harness.get_by_label("설정 시작");
}

#[test]
fn the_app_installs_apo_and_goes_on_without_a_restart() {
    let mut ui = Ui::with("install", |b| b.apo_installed = false);
    // What to check is known before the tool opens.
    ui.harness.get_by_label("Capture devices");
    ui.log.borrow_mut().install_step = Some(InstallStep::Downloading(0.4));
    ui.click("설치");
    assert_eq!(ui.log.borrow().opened, ["installer"]);
    assert!(ui.harness.query_by_label("설치").is_none());

    // The registry has it before the user has chosen the devices.
    ui.log.borrow_mut().install_step = Some(InstallStep::ChoosingDevices);
    ui.log.borrow_mut().apo_appeared = true;
    ui.harness.run_steps(200);
    ui.harness.get_by_label("Capture devices");
    assert!(ui.harness.query_by_label("설정 시작").is_none());
    assert!(ui.log.borrow().apo.is_none());

    ui.log.borrow_mut().install_step = None;
    ui.run();
    assert!(matches!(ui.log.borrow().apo, Some(Some(_))));
    ui.harness.get_by_label("설정 시작");
}

#[test]
fn a_failed_installation_gives_the_reason_and_can_be_repeated() {
    let mut ui = Ui::with("install-fails", |b| b.apo_installed = false);
    ui.log.borrow_mut().install_error = Some("no permission".into());
    ui.click("설치");
    ui.harness.get_by_label("no permission");
    // Without a reason, but also without a result.
    ui.click("설치");
    ui.harness
        .get_by_label("설치가 끝나지 않았습니다. 다시 시도하세요.");
    ui.log.borrow_mut().apo_appeared = true;
    ui.click("설치");
    ui.harness.get_by_label("설정 시작");
}

#[test]
fn closing_the_dialog_stops_the_download_but_not_the_installer() {
    let mut ui = Ui::with("install-cancel", |b| b.apo_installed = false);
    ui.log.borrow_mut().install_step = Some(InstallStep::Downloading(0.4));
    ui.click("설치");
    ui.click("취소");
    assert!(ui.app().installing.running.is_none());
    ui.click("설정하기");
    ui.click("설치");
    ui.log.borrow_mut().install_step = Some(InstallStep::ChoosingDevices);
    ui.run();
    ui.click("닫기");
    assert!(ui.app().installing.running.is_some());
}

#[test]
fn the_relay_is_not_offered_while_the_equalizer_works() {
    let mut ui = Ui::with("no-relay", has_apo);
    ui.click("헤드폰(FiiO K11)");
    ui.click("출력 설정");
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
