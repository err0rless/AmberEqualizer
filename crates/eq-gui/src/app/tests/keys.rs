//! Keys that work in all programs, and their sounds.

use egui::accesskit::Role;

use super::*;
use crate::sounds::{self, MuteSound};

fn pick(ui: &mut Ui, title: &str, key: &str) {
    let list = ui.harness.get_by_role_and_label(Role::ComboBox, title);
    list.click();
    ui.run();
    ui.click(key);
}

fn keys(ui: &Ui) -> [Option<HotKey>; 4] {
    ui.log.borrow().keys.keys
}

fn press(ui: &mut Ui, shortcut: Shortcut) {
    ui.log.borrow_mut().pressed.push(shortcut);
    ui.run();
}

fn output(ui: &Ui) -> Option<String> {
    ui.log.borrow().default_output.clone()
}

#[test]
fn the_mute_key_can_be_changed_and_switched_off() {
    let mut ui = microphone_page("mute-key").tall();
    ui.log.borrow_mut().key_status.taken = vec![Shortcut::Mute];
    ui.run();
    let warning = "다른 프로그램이 이 키를";
    assert!(ui.harness.query_by_label_contains(warning).is_some());
    pick(&mut ui, "음소거 단축키", "Scroll Lock");
    assert_eq!(keys(&ui)[0], Some(HotKey::ScrollLock));
    ui.harness.get_by_label("종소리");
    pick(&mut ui, "음소거 단축키", "사용 안 함");
    assert_eq!(keys(&ui)[0], None);
    assert!(ui.harness.query_by_label("종소리").is_none());
}

#[test]
fn a_key_does_only_one_thing() {
    let mut ui = Ui::new("one-key").tall();
    ui.click("설정");
    pick(&mut ui, "이퀄라이저 켜기/끄기", "F9");
    pick(&mut ui, "출력 장치 전환", "Ctrl + Alt + O");
    let expected = [
        Some(HotKey::Pause),
        None,
        Some(HotKey::F9),
        Some(HotKey::CtrlAltO),
    ];
    assert_eq!(keys(&ui), expected);
    pick(&mut ui, "소음 제거 켜기/끄기", "Pause (마이크 음소거)");
    assert_eq!(keys(&ui)[..2], [None, Some(HotKey::Pause)]);
    let toast = ui.app().toast.as_ref().expect("a message");
    let detail = &toast.detail;
    assert!(detail.contains("'마이크 음소거'"), "{detail}");
}

#[test]
fn keys_switch_things_while_the_window_is_hidden() {
    let mut ui = Ui::new("press");
    ui.log.borrow_mut().hidden = true;
    press(&mut ui, Shortcut::Equalizer);
    assert!(!ui.app().model.session.enabled);
    assert!(!ui.log.borrow().profile.as_ref().unwrap().1);
    press(&mut ui, Shortcut::Noise);
    assert!(ui.app().model.session.microphone.enabled);
    assert_eq!(ui.log.borrow().played, 2);
    ui.app().model.session.shortcuts.sound = false;
    press(&mut ui, Shortcut::Equalizer);
    assert!(ui.app().model.session.enabled);
    assert_eq!(ui.log.borrow().played, 2);
}

#[test]
fn a_key_goes_from_output_to_output() {
    let mut ui = Ui::with("next-output", |b| {
        let device = Device {
            id: "c".into(),
            name: "TV".into(),
            ..b.devices[1].clone()
        };
        b.devices.push(device);
    })
    .tall();
    for id in ["b", "c", "a"] {
        press(&mut ui, Shortcut::Output);
        assert_eq!(output(&ui).as_deref(), Some(id));
    }
    // Twice before Windows has reported anything.
    let ctx = ui.harness.ctx.clone();
    ui.app().chosen_output = Some(("b".into(), f64::INFINITY));
    ui.log.borrow_mut().pressed.push(Shortcut::Output);
    ui.app().update_keys(&ctx);
    assert_eq!(output(&ui).as_deref(), Some("c"));

    // The one in the middle is passed over.
    ui.run();
    pick_output_key(&mut ui);
    ui.click("스피커(Realtek(R) Audio) 사용");
    for id in ["a", "c", "a"] {
        press(&mut ui, Shortcut::Output);
        assert_eq!(output(&ui).as_deref(), Some(id));
    }
    // Nothing is left to switch to.
    ui.click("TV 사용");
    let played = ui.log.borrow().played;
    press(&mut ui, Shortcut::Output);
    assert_eq!(output(&ui).as_deref(), Some("a"));
    assert_eq!(ui.log.borrow().played, played);
}

fn pick_output_key(ui: &mut Ui) {
    ui.click("설정");
    pick(ui, "출력 장치 전환", "F10");
}

#[test]
fn relaying_goes_to_another_device_but_the_source() {
    let mut ui = Ui::with("next-relay", |b| {
        let device = Device {
            id: "c".into(),
            name: "TV".into(),
            ..b.devices[1].clone()
        };
        b.devices.push(device);
    });
    let session = &mut ui.app().model.session;
    session.method = OutputMethod::Relay;
    session.relay_output = Some("b".into());
    for id in ["c", "b"] {
        press(&mut ui, Shortcut::Output);
        let relay = ui.app().model.session.relay_output.clone();
        assert_eq!(relay.as_deref(), Some(id));
    }
    assert_eq!(output(&ui), None);
}

#[test]
fn the_sound_for_muting_can_be_chosen_and_heard() {
    let mut ui = microphone_page("mute-sound").tall();
    let bell = sounds::of_mute(MuteSound::Bell);
    assert_eq!(ui.log.borrow().mute_sounds, bell);
    ui.click("신호음");
    assert_eq!(
        ui.log.borrow().mute_sounds,
        sounds::of_mute(MuteSound::Beep)
    );
    // Both, one after the other.
    wait_until(&mut ui, "sounds", |app| app.keys.playing().is_none());
    ui.run();
    assert_eq!(ui.log.borrow().played, 2);
    ui.click("켜질 때");
    assert_eq!(ui.log.borrow().played, 3);
    ui.app().model.session.microphone.mute_signal = MuteSound::Off;
    ui.run();
    assert_eq!(ui.log.borrow().mute_sounds, None);
}

#[test]
fn users_can_make_their_own_sounds() {
    let mut ui = microphone_page("own-sound").tall();
    let bell = sounds::of_mute(MuteSound::Bell).unwrap();
    ui.click("내 소리");
    assert_eq!(ui.log.borrow().mute_sounds.as_ref(), Some(&bell));
    ui.harness.get_all_by_label("녹음").next().unwrap().click();
    wait_until(&mut ui, "recording", |app| app.keys.has_own()[0]);
    ui.run();
    let made = ui.log.borrow().mute_sounds.clone().unwrap();
    assert!(made[0] != bell[0] && made[1] == bell[1]);

    // The other one from a file, which is one that the app has written here.
    let dir = ui.dir.clone();
    let source = dir.join("sounds").join("mute.wav");
    drop(ui);
    let mut ui = Ui::open(dir, |b| b.sound = Some(source)).tall();
    ui.click("마이크");
    let kept = ui.log.borrow().mute_sounds.clone().unwrap();
    assert!(kept[0].len() == made[0].len() && kept[1] == bell[1]);
    ui.harness.get_all_by_label("파일").nth(1).unwrap().click();
    ui.run();
    assert_eq!(ui.app().keys.has_own(), [true, true]);
    assert_ne!(ui.log.borrow().mute_sounds.as_ref().unwrap()[1], bell[1]);
}

#[test]
fn pages_open_with_keys() {
    let mut ui = Ui::new("page-keys");
    let shift = Modifiers::COMMAND | Modifiers::SHIFT;
    for (modifiers, key, page) in [
        (Modifiers::COMMAND, Key::Num3, Page::Microphone),
        (Modifiers::COMMAND, Key::Num5, Page::Settings),
        (Modifiers::COMMAND, Key::Tab, Page::Sound),
        (Modifiers::COMMAND, Key::Tab, Page::Volume),
        (shift, Key::Tab, Page::Sound),
        (shift, Key::Tab, Page::Settings),
        (Modifiers::COMMAND, Key::Num4, Page::Games),
        (Modifiers::COMMAND, Key::Num2, Page::Volume),
        (Modifiers::NONE, Key::Num1, Page::Volume),
        (Modifiers::COMMAND, Key::Num1, Page::Sound),
    ] {
        ui.key(modifiers, key);
        assert_eq!(ui.app().page, page);
        // The focus doesn't move with it.
        assert_eq!(ui.harness.ctx.memory(|m| m.focused()), None);
    }
    ui.app().open(Dialog::Credits);
    ui.key(Modifiers::COMMAND, Key::Num2);
    ui.key(Modifiers::COMMAND, Key::Tab);
    assert_eq!(ui.app().page, Page::Sound);
}
