//! The correction for the headphones.

use super::*;

const MODEL: &str = "Sennheiser HD 600";

fn write(ui: &mut Ui, words: &str) {
    ui.event(Event::Text(words.into()));
    ui.run();
}

/// What Equalizer APO applies to an output.
fn heard(ui: &Ui, device: &str) -> Profile {
    let log = ui.log.borrow();
    let own = log.own.iter().find(|(guid, _)| device.ends_with(guid));
    own.map_or_else(
        || log.apo.clone().unwrap().unwrap(),
        |(_, profile)| profile.clone(),
    )
}

fn with_model(name: &str) -> (Ui, String) {
    let mut ui = Ui::with(name, has_apo);
    let device = ui.app().devices[0].id.clone();
    ui.click("헤드폰 보정");
    write(&mut ui, "hd600");
    ui.click(MODEL);
    (ui, device)
}

#[test]
fn a_model_is_found_and_applied_with_every_preset() {
    let (mut ui, device) = with_model("headphones");
    ui.harness.get_by_label("고른 모델: Sennheiser HD 600");
    ui.click("닫기");
    ui.click("베이스 부스트");
    let session = &ui.app().model.session;
    let (own, name) = (session.profile.clone(), session.preset_id.clone());
    let profile = heard(&ui, &device);
    assert_eq!(profile.bands.len(), own.bands.len() + 10);
    assert_eq!(profile.bands[..own.bands.len()], own.bands);
    // Only the output that the headphones are connected to.
    let other = ui.app().devices[1].id.clone();
    assert_eq!(heard(&ui, &other), own);
    // It is no change of the preset.
    assert!(name.is_some() && !ui.app().model.is_modified());

    ui.click("헤드폰 보정");
    ui.click("헤드폰 보정 사용");
    assert_eq!(heard(&ui, &device), own);
    ui.click("헤드폰 보정 사용");
    ui.click("헤드폰 보정 제거");
    assert_eq!(heard(&ui, &device), own);
    // Offered again.
    ui.click(MODEL);
    assert_eq!(heard(&ui, &device), profile);
}

#[test]
fn a_model_can_be_chosen_with_the_keyboard() {
    let mut ui = Ui::with("headphones-keys", has_apo);
    ui.click("헤드폰 보정");
    write(&mut ui, "젠하이저 hd 6");
    let name = |ui: &mut Ui| {
        let device = ui.app().output().cloned().unwrap();
        let outputs = &ui.app().model.session.outputs;
        outputs.headphones(&device).unwrap().name.clone()
    };
    ui.key(Modifiers::NONE, Key::Enter);
    let first = name(&mut ui);
    ui.key(Modifiers::NONE, Key::ArrowDown);
    assert_eq!(name(&mut ui), first);
    ui.key(Modifiers::NONE, Key::Enter);
    let second = name(&mut ui);
    assert!(first != second && second.starts_with("Sennheiser HD 6"));
    // The field still has the focus.
    write(&mut ui, "00");
    ui.key(Modifiers::NONE, Key::Enter);
    assert_eq!(name(&mut ui), MODEL);
}

#[test]
fn the_original_is_heard_without_the_correction() {
    let (mut ui, device) = with_model("headphones-compare");
    ui.click("닫기");
    let normal = heard(&ui, &device);
    assert!(normal.effective_preamp_db() < -5.0);
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.run();
    let original = heard(&ui, &device);
    assert!(original.bands.is_empty());
    assert_eq!(original.effective_preamp_db(), normal.effective_preamp_db());
    ui.button(at, false);
    ui.run();
    assert_eq!(heard(&ui, &device), normal);
}

#[test]
fn the_page_says_that_the_correction_is_heard() {
    let (mut ui, _) = with_model("headphones-title");
    ui.click("닫기");
    ui.harness.get_by_label("헤드폰 보정 포함");
    // The preset is called original, but that isn't what is heard.
    ui.harness
        .get_by_label(&format!("{MODEL}에 맞춘 소리입니다"));
    assert!(ui.places("보정하지 않은 원래 소리입니다").is_empty());
    ui.click("베이스 부스트");
    ui.harness.get_by_label("헤드폰 보정 포함");
    assert!(ui.places("에 맞춘 소리입니다").is_empty());

    ui.click("이퀄라이저");
    assert!(ui.places("헤드폰 보정 포함").is_empty());
    ui.click("이퀄라이저");
    ui.click("헤드폰 보정");
    ui.click("헤드폰 보정 사용");
    ui.click("닫기");
    assert!(ui.places("헤드폰 보정 포함").is_empty());
}

#[test]
fn a_manual_preamp_goes_on_from_the_automatic_one() {
    let (mut ui, device) = with_model("headphones-preamp");
    ui.click("닫기");
    let before = heard(&ui, &device).effective_preamp_db();
    ui.click("전체 음량 자동");
    let after = heard(&ui, &device).effective_preamp_db();
    assert!((before - after).abs() < 0.11, "{before} {after}");
    // The correction has its own share, so the preset is only a bit lower.
    let own = ui.app().model.session.profile.preamp_db;
    assert!(own.abs() < 0.2, "{own}");
    ui.run();
    assert_eq!(ui.app().model.session.profile.preamp_db, own);
}

#[test]
fn the_dialog_fits_the_smallest_window() {
    let mut ui = Ui::with("headphones-fit", has_apo);
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.run();
    ui.click("헤드폰 보정");
    let places = |ui: &Ui| ["닫기", "모델 검색"].map(|name| ui.rect(name));
    let before = places(&ui);
    write(&mut ui, "hd 600");
    ui.click(MODEL);
    // Nothing moves while one tries several models.
    assert_eq!(places(&ui), before);
    let last =
        "목록에 없으면 비슷한 이름의 다른 모델을 고르지 마세요. 소리가 더 나빠질 수 있습니다.";
    assert!(ui.rect("닫기").top() > 16.0);
    assert!(ui.rect(last).bottom() < 640.0 - 16.0, "{:?}", ui.rect(last));
}
