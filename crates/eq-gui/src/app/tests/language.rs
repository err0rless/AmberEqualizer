//! Texts in the language that the user has chosen.

use eframe::egui::epaint::ClippedShape;
use eq_core::{Language, set_own_language};

use super::*;

const PAGES: [Page; 5] = [
    Page::Sound,
    Page::Volume,
    Page::Microphone,
    Page::Games,
    Page::Settings,
];

fn collect(shape: &Shape, texts: &mut Vec<String>) {
    match shape {
        Shape::Text(text) => texts.push(text.galley.text().into()),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
        _ => {}
    }
}

/// Windows names them, in its own language.
fn name_devices(backend: &mut DemoBackend) {
    let devices = backend.devices.iter_mut().chain(&mut backend.microphones);
    devices.for_each(|device| device.name = format!("Device {}", device.id));
}

/// Korean words on the screen other than the name of the language.
fn korean(ui: &Ui) -> Vec<String> {
    let mut texts = Vec::new();
    let shapes = ui.harness.output().shapes.iter();
    shapes.for_each(|ClippedShape { shape, .. }| collect(shape, &mut texts));
    assert!(texts.len() > 10, "nothing is painted");
    texts.retain(|text| text.chars().any(|c| ('가'..='힣').contains(&c)));
    texts.retain(|text| text != Language::Korean.name() && text != "Language (언어)");
    texts
}

#[track_caller]
fn expect_english(ui: &Ui, place: &str) {
    assert_eq!(korean(ui), [""; 0], "{place}");
}

#[test]
fn the_language_changes_at_once_and_is_remembered() {
    let mut ui = Ui::with("language", name_devices).tall();
    for page in PAGES {
        ui.app().page = page;
        ui.harness.run_steps(20);
    }
    ui.click("점검");
    ui.click("English");
    ui.run();
    expect_english(&ui, "the settings");
    assert!(ui.log.borrow().tray.contains("Original"));
    command(&mut ui, TrayCommand::Menu([0, 0]));
    expect_english(&ui, "the menu of the tray");
    assert!(!ui.places("Footsteps").is_empty());
    ui.key(Modifiers::NONE, Key::Escape);
    for page in PAGES {
        ui.app().page = page;
        ui.run();
        expect_english(&ui, &format!("{page:?} from before"));
    }
    ui.app().model.save_session().unwrap();

    let dir = ui.dir.clone();
    set_own_language(Language::Korean);
    let mut ui = Ui::open(dir, name_devices).tall();
    assert_eq!(eq_core::language(), Language::English);
    for page in PAGES {
        ui.app().page = page;
        ui.run();
        expect_english(&ui, &format!("{page:?}"));
    }
    ui.click("한국어");
    assert_eq!(eq_core::language(), Language::Korean);
    assert!(!korean(&ui).is_empty());
}

#[test]
fn nothing_stays_korean_in_english() {
    set_own_language(Language::English);
    let mut ui = Ui::with("english", |b| {
        let devices = b.devices.iter_mut().chain(&mut b.microphones);
        devices.for_each(|d| d.has_apo = true);
        b.log.borrow_mut().running = vec!["Overwatch.exe".into()];
        b.log.borrow_mut().mixer.recording = vec!["Discord.exe".into()];
    });
    expect_english(&ui, "the start with a game");
    for page in PAGES {
        ui.app().page = page;
        ui.run();
        expect_english(&ui, &format!("{page:?}"));
    }
    ui.click("Check");
    ui.harness.run_steps(400);
    expect_english(&ui, "what was found");

    let dialogs = [
        Dialog::Output,
        Dialog::Microphone,
        Dialog::Enroll,
        Dialog::Credits,
    ];
    for (i, dialog) in dialogs.into_iter().enumerate() {
        ui.app().open(dialog);
        ui.run();
        expect_english(&ui, &format!("dialog {i}"));
    }
}

#[test]
fn a_game_that_the_user_has_named_keeps_its_name() {
    use crate::games::Game;
    let game = |name: &str| Game::new(name.into(), "Overwatch.exe".into(), String::new());
    set_own_language(Language::English);
    assert_eq!(game("오버워치").title(), "Overwatch");
    assert_eq!(game("내 게임").title(), "내 게임");
    set_own_language(Language::Korean);
    assert_eq!(game("Overwatch").title(), "오버워치");
}
