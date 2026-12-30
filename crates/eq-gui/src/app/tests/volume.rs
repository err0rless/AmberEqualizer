//! Volumes and the devices of Windows.

use super::*;

#[test]
fn the_volume_of_windows_can_be_changed() {
    let mut ui = Ui::new("master");
    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.app().page = Page::Volume;
    ui.run();
    let level = |ui: &Ui| ui.log.borrow().mixer.master.clone().unwrap().level;
    let slider = ui.harness.get_by_label("Windows 전체 음량").rect();
    let from = slider.center();
    ui.drag(from, vec2((slider.width() - 28.0) * 0.2, 0.0));
    assert_eq!(level(&ui).volume, 0.7);
    ui.click("Windows 전체 음소거");
    assert!(level(&ui).muted);
    ui.click("Windows 전체 음소거 해제");
    assert!(!level(&ui).muted);
    // It is no volume of the game, which would be taken back.
    run_programs(&mut ui, &[]);
    assert_eq!(level(&ui).volume, 0.7);

    // The keyboard changes it as well.
    ui.log
        .borrow_mut()
        .mixer
        .master
        .as_mut()
        .unwrap()
        .level
        .volume = 0.3;
    ui.run();
    assert!(ui.harness.query_by_label("Windows 음량").is_some());
    ui.log.borrow_mut().mixer.master = None;
    ui.run();
    assert!(ui.harness.query_by_label("Windows 음량").is_none());
}

#[test]
fn a_volume_can_be_typed() {
    let mut ui = Ui::new("typed");
    ui.app().page = Page::Volume;
    ui.run();
    let level = |ui: &Ui| ui.log.borrow().mixer.master.clone().unwrap().level;
    let enter = |ui: &mut Ui, text: &str, key: Key| {
        ui.click("Windows 전체 퍼센트");
        ui.event(Event::Text(text.into()));
        ui.key(Modifiers::NONE, key);
    };
    enter(&mut ui, "37", Key::Enter);
    assert_eq!(level(&ui).volume, 0.37);
    enter(&mut ui, "64%", Key::Enter);
    assert_eq!(level(&ui).volume, 0.64);
    enter(&mut ui, "250", Key::Enter);
    assert_eq!(level(&ui).volume, 1.0);
    for nonsense in ["", "abc", "NaN"] {
        enter(&mut ui, nonsense, Key::Enter);
        assert_eq!(level(&ui).volume, 1.0);
    }
    enter(&mut ui, "5", Key::Escape);
    assert_eq!(level(&ui).volume, 1.0);

    // Who types a number wants to hear something, even if it is the same one.
    ui.click("Windows 전체 음소거");
    enter(&mut ui, "", Key::Enter);
    assert!(level(&ui).muted);
    enter(&mut ui, "100", Key::Enter);
    assert!(!level(&ui).muted);

    ui.click("Spotify 퍼센트");
    ui.event(Event::Text("45".into()));
    ui.key(Modifiers::NONE, Key::Enter);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.45);
}

#[test]
fn the_output_of_windows_can_be_chosen() {
    let mut ui = Ui::with("choose-output", has_apo);
    ui.app().page = Page::Volume;
    ui.run();
    ui.click("Windows 출력 장치");
    ui.click("스피커(Realtek(R) Audio) (이퀄라이저 없음)");
    assert_eq!(ui.log.borrow().default_output.as_deref(), Some("b"));
    assert_eq!(ui.app().output().unwrap().id, "b");
    assert!(ui.app().chosen_output.is_none());

    ui.log.borrow_mut().broken = true;
    ui.click("Windows 출력 장치");
    ui.click("헤드폰(FiiO K11)");
    assert_eq!(ui.app().output().unwrap().id, "b");
    assert!(ui.app().chosen_output.is_none());

    // The relay listens to the default output, so another one would only confuse.
    ui.app().model.session.method = OutputMethod::Relay;
    ui.run();
    assert!(ui.harness.query_by_label("Windows 출력 장치").is_none());
}

#[test]
fn the_microphone_of_windows_can_be_chosen() {
    let mut ui = Ui::new("choose-input");
    ui.app().page = Page::Volume;
    ui.run();
    let microphones = ui.app().mic.devices.clone();
    let other = microphones.iter().find(|d| !d.is_default).unwrap();
    // The filter goes along, even if it was meant for a certain one.
    let first = microphones.iter().find(|d| d.is_default).unwrap();
    ui.app().model.session.microphone.device = Some(first.id.clone());
    ui.click("Windows 입력 장치");
    ui.click(&other.name);
    let id = Some(&*other.id);
    assert_eq!(ui.log.borrow().default_microphone.as_deref(), id);
    assert_eq!(ui.app().microphone().map(|d| &*d.id), id);
    assert!(ui.log.borrow().default_output.is_none());

    // If Windows refuses, everything stays.
    ui.log.borrow_mut().broken = true;
    ui.click("Windows 입력 장치");
    ui.click(&first.name);
    assert_eq!(ui.app().microphone().map(|d| &*d.id), id);
}

#[test]
fn music_gets_quieter_during_calls() {
    let mut ui = Ui::new("call");
    ui.app().page = Page::Volume;
    ui.run();
    // It is below the bar at the bottom.
    ui.wheel(ui.center("Spotify 음량"), -20.0);
    ui.click("통화할 때 Spotify 줄이기");
    ui.app().page = Page::Sound;
    ui.run();
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.5);
    ui.log.borrow_mut().mixer.recording = vec!["Discord.exe".into()];
    ui.run();
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
    assert_eq!(volume_of(&ui, "chrome.exe").volume, 0.7);

    // Quitting changes it back.
    eframe::App::on_exit(ui.app(), None);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.5);
    let (saved, _) = Model::load(&ui.dir);
    assert_eq!(saved.session.mixer, ui.app().model.session.mixer);
}

#[test]
fn the_volume_page_fits_the_smallest_window() {
    let mut ui = Ui::new("volume-fit");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.app().page = Page::Volume;
    ui.run();
    for label in ["Discord 음량", "Discord 음소거", "설정"] {
        let rect = ui.harness.get_by_label(label).rect();
        assert!(
            rect.width() > 20.0 && rect.right() <= 980.0,
            "{label}: {rect:?}"
        );
    }
    assert!(ui.harness.get_by_label("Discord 음량").rect().width() > 200.0);
}
