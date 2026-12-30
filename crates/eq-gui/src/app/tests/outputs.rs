//! Outputs with a sound of their own.

use super::*;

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
