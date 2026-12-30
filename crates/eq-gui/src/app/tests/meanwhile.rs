//! What happens by itself while the user does something.

use super::*;

fn volume_page(name: &str) -> Ui {
    let mut ui = Ui::new(name);
    ui.app().page = Page::Volume;
    ui.run();
    ui
}

/// Another program starts to play and is listed above the others.
fn start_another(ui: &mut Ui) {
    let mut log = ui.log.borrow_mut();
    let mut channel = log.mixer.channels[0].clone();
    channel.id = "Aaa.exe|a".into();
    channel.program = "Aaa.exe".into();
    log.mixer.channels.insert(0, channel);
    drop(log);
    ui.harness.run_steps(60);
    assert!(ui.rect("Aaa 음량").top() < ui.rect("Spotify 음량").top());
}

#[test]
fn a_volume_stays_that_of_its_program_when_another_one_comes() {
    let mut ui = volume_page("rows-drag");
    let at = ui.center("Spotify 음량");
    let others = |ui: &Ui| {
        let log = ui.log.borrow();
        let others = log.mixer.channels.iter();
        let others = others.filter(|c| c.program != "Spotify.exe");
        others.map(|c| c.level.volume).collect::<Vec<_>>()
    };
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    start_another(&mut ui);
    let before = others(&ui);
    ui.event(Event::PointerMoved(at - vec2(60.0, 0.0)));
    ui.run();
    ui.button(at - vec2(60.0, 0.0), false);
    ui.run();
    assert!(volume_of(&ui, "Spotify.exe").volume < 0.5);
    assert_eq!(others(&ui), before);

    let mut ui = volume_page("rows-type");
    ui.click("Spotify 퍼센트");
    ui.event(Event::Text("7".into()));
    start_another(&mut ui);
    let before = others(&ui);
    ui.key(Modifiers::NONE, Key::Enter);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.07);
    assert_eq!(others(&ui), before);
}

#[test]
fn keys_do_nothing_behind_an_open_menu() {
    let mut ui = Ui::new("menu-keys");
    ui.app().model.selected_band = Some(3);
    ui.run();
    let at = ui.node_of(3);
    for key in [Key::Delete, Key::Space, Key::ArrowLeft, Key::Escape] {
        secondary_click(&mut ui, at);
        assert!(Popup::is_any_open(&ui.harness.ctx));
        ui.key(Modifiers::NONE, key);
        let model = &ui.app().model;
        assert_eq!(model.session.profile.bands.len(), 10, "{key:?}");
        assert!(model.session.enabled, "{key:?}");
        assert_eq!(model.selected_band, Some(3), "{key:?}");
        ui.key(Modifiers::NONE, Key::Escape);
        ui.app().model.selected_band = Some(3);
    }
}

#[test]
fn a_number_counts_when_it_is_complete() {
    let mut ui = Ui::new("numbers");
    ui.app().model.selected_band = Some(3);
    ui.run();
    let before = ui.app().model.session.profile.clone();
    ui.click("주파수");
    ui.event(Event::Text("3".into()));
    ui.run();
    assert_eq!(ui.app().model.session.profile, before);
    ui.key(Modifiers::NONE, Key::Escape);
    ui.run();
    assert_eq!(ui.app().model.session.profile, before);
    assert_eq!(ui.app().model.selected_band, Some(3));

    ui.click("주파수");
    ui.event(Event::Text("300".into()));
    ui.key(Modifiers::NONE, Key::Enter);
    ui.run();
    assert_eq!(ui.app().model.session.profile.bands[3].freq, 300.0);
}

#[test]
fn a_deletion_that_is_not_on_the_disk_can_be_undone() {
    let mut ui = Ui::new("delete-disk");
    ui.app().model.save_as("랭크").unwrap();
    let id = selected(&mut ui);
    // A directory with content cannot be replaced by a file.
    let file = ui.dir.join("presets.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(file.join("x")).unwrap();
    let ctx = ui.harness.ctx.clone();
    ui.app().preset_action(&ctx, Action::Delete(id.clone()));
    ui.run();
    std::fs::remove_dir_all(&file).unwrap();
    ui.click("실행 취소");
    assert!(ui.app().model.library().get(&id).is_some());
}

#[test]
fn the_check_says_what_windows_did_not_tell() {
    let mut ui = Ui::with("no-facts", |b| b.devices[0].has_apo = true);
    ui.log.borrow_mut().no_facts = true;
    ui.app().page = Page::Settings;
    ui.run();
    ui.click("점검");
    wait_until(&mut ui, "check", |app| matches!(app.check, Check::Done(_)));
    ui.harness
        .get_by_label("Windows의 소리 상태를 일부 확인하지 못했습니다");
}
