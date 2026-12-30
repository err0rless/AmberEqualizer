//! Points, sliders and the keyboard on the page for the sound.

use super::*;

#[test]
fn dragging_a_node_is_one_undo_step() {
    let mut ui = Ui::new("drag");
    let from = ui.node(1000.0, 0.0);
    let to = ui.node(2000.0, 6.0);
    ui.drag(from, to - from);
    let band = ui.app().model.session.profile.bands[5];
    assert!((band.freq - 2000.0).abs() <= 50.0, "{band:?}");
    assert!((band.gain_db - 6.0).abs() <= 0.1, "{band:?}");
    assert_eq!(ui.app().model.selected_band, Some(5));
    ui.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(ui.gains(), [0.0; 10]);
    assert!(!ui.app().model.can_undo());
    ui.key(Modifiers::COMMAND, Key::Y);
    assert!((ui.gains()[5] - 6.0).abs() <= 0.1);
}

#[test]
fn sliders_react_to_drag_wheel_and_double_click() {
    let mut ui = Ui::new("slider");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -60.0));
    let dragged = ui.gains()[3];
    assert!(dragged > 5.0 && dragged < 10.0, "{dragged}");
    assert_eq!(ui.app().model.session.profile.bands[3].freq, 250.0);

    // The node is further up, this is its line.
    ui.wheel(at, 2.0);
    assert!((ui.gains()[3] - dragged - 1.0).abs() < 1e-4);
    ui.double_click(at);
    assert_eq!(ui.gains()[3], 0.0);
}

#[test]
fn the_wheel_on_a_node_changes_its_width() {
    let mut ui = Ui::new("width");
    let node = ui.node(250.0, 0.0);
    let q = |ui: &mut Ui| ui.app().model.session.profile.bands[3].q;
    let before = q(&mut ui);
    ui.wheel(node, 2.0);
    assert!(q(&mut ui) < 0.9 * before);
    ui.wheel(node, -2.0);
    assert!((q(&mut ui) - before).abs() < 0.02);
    assert_eq!(ui.gains(), [0.0; 10]);
}

#[test]
fn quick_clicks_on_two_nodes_only_select() {
    let mut ui = Ui::new("two-nodes");
    ui.app().model.select_preset("factory.rock");
    ui.run();
    let before = ui.gains();
    let nodes = [ui.node_of(1), ui.node_of(2)];
    for (i, at) in nodes.into_iter().enumerate() {
        ui.event(Event::PointerMoved(at));
        ui.button(at, true);
        ui.button(at, false);
        assert_eq!(ui.app().model.selected_band, Some(i + 1));
    }
    assert_eq!(ui.gains(), before);
}

#[test]
fn bands_can_be_added_and_removed() {
    let mut ui = Ui::new("bands");
    let at = ui.node(700.0, 5.0);
    ui.double_click(at);
    assert_eq!(ui.gains().len(), 11);
    let band = ui.app().model.session.profile.bands[5];
    assert!((band.freq - 700.0).abs() < 10.0 && (band.gain_db - 5.0).abs() < 0.2);
    ui.key(Modifiers::NONE, Key::Delete);
    assert_eq!(ui.gains().len(), 10);
    ui.click("조절점 추가");
    assert_eq!(ui.gains().len(), 11);
}

#[test]
fn a_band_can_depend_on_the_sound() {
    let mut ui = Ui::new("dynamic");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, 25.0));
    let gain = ui.gains()[3];
    assert!(gain < -2.0);
    ui.click("소리에 따라");
    let sent = |ui: &Ui| ui.log.borrow().apo.clone().unwrap().unwrap().bands[3];
    assert_eq!(sent(&ui).threshold_db, Some(-30.0));

    // It works while the sound is louder than the threshold.
    let share = |ui: &mut Ui| ui.app().follower.as_ref().unwrap().share(3);
    let slider = ui.harness.get_by_label("기준 크기").rect();
    ui.drag(slider.center(), vec2(slider.width(), 0.0));
    assert_eq!(sent(&ui).threshold_db, Some(0.0));
    ui.run();
    assert_eq!(share(&mut ui), 0.0);
    ui.drag(
        slider.right_center() - vec2(4.0, 0.0),
        vec2(-slider.width(), 0.0),
    );
    assert_eq!(sent(&ui).threshold_db, Some(-60.0));
    ui.run();
    assert!(share(&mut ui) > 0.9);

    ui.click("항상");
    assert_eq!(sent(&ui).threshold_db, None);
    assert_eq!(ui.gains()[3], gain);
}

#[test]
fn a_low_manual_preamp_stays_as_it_is() {
    let mut ui = Ui::new("preamp-range");
    let profile = Profile {
        preamp_db: -22.0,
        auto_preamp: false,
        ..Profile::flat()
    };
    ui.app().model.add_preset("조용히", profile).1.unwrap();
    ui.run();
    assert_eq!(ui.app().model.session.profile.preamp_db, -22.0);
    assert!(!ui.app().model.is_modified());
}

#[test]
fn bands_can_be_deleted_from_both_menus() {
    let mut ui = Ui::new("menus");
    let line = ui.center("250 Hz 주변만") + vec2(0.0, 60.0);
    secondary_click(&mut ui, line);
    ui.click("삭제");
    assert_eq!(ui.gains().len(), 9);
    let node = ui.node(1000.0, 0.0);
    secondary_click(&mut ui, node);
    ui.click("삭제");
    assert_eq!(ui.gains().len(), 8);
}

#[test]
fn deleting_a_dragged_band_leaves_the_others_alone() {
    let mut ui = Ui::new("drag-delete");
    let from = ui.node(1000.0, 0.0);
    ui.event(Event::PointerMoved(from));
    ui.button(from, true);
    ui.event(Event::PointerMoved(from + vec2(5.0, -20.0)));
    ui.event(Event::PointerMoved(from + vec2(5.0, -30.0)));
    ui.key(Modifiers::NONE, Key::Delete);
    ui.event(Event::PointerMoved(from + vec2(5.0, -31.0)));
    assert_eq!(ui.app().model.session.profile.bands[5].freq, 2000.0);
}

#[test]
fn space_switches_once_and_only_without_modifiers() {
    let mut ui = Ui::new("space");
    ui.key(Modifiers::ALT, Key::Space);
    assert!(ui.app().model.session.enabled);
    for _ in 0..5 {
        ui.event(Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        assert!(!ui.app().model.session.enabled);
    }
}

#[test]
fn leveling_can_be_set_with_the_keyboard() {
    let mut ui = Ui::new("leveling-keys");
    ui.harness.get_by_label("작은 소리 키우기").focus();
    ui.run();
    ui.key(Modifiers::NONE, Key::ArrowUp);
    assert_eq!(ui.app().model.session.profile.leveling, 0.05);
}

#[test]
fn holding_the_button_plays_the_original_as_loud() {
    let mut ui = Ui::new("compare");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.run();
    let original = ui.log.borrow().apo.clone().unwrap().unwrap();
    assert!(original.bands.is_empty());
    assert_eq!(original.effective_preamp_db(), normal.effective_preamp_db());
    ui.button(at, false);
    ui.run();
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn closing_while_comparing_restores_the_profile() {
    let mut ui = Ui::new("compare-close");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.run();
    assert_ne!(ui.log.borrow().apo, Some(Some(normal.clone())));
    eframe::App::on_exit(ui.app(), None);
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn comparing_ends_with_the_page() {
    let mut ui = Ui::new("compare-page");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    assert!(ui.app().comparing);
    // A finished measurement does that.
    ui.app().page = Page::Games;
    ui.run();
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn closing_the_window_ends_what_only_a_held_button_does() {
    let mut ui = Ui::new("compare-hide");
    ui.click("베이스 부스트");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    let at = ui.center("원래 소리 듣기");
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.run();
    assert_ne!(ui.log.borrow().apo, Some(Some(normal.clone())));
    // The release never arrives.
    close_window(&mut ui);
    assert!(ui.app().model.session.close_to_tray && ui.log.borrow().hidden);
    ui.harness.run_steps(200);
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
    command(&mut ui, TrayCommand::Preset("factory.rock".into()));
    ui.harness.run_steps(200);
    let (saved, _) = Model::load(&ui.dir);
    assert_eq!(saved.session.preset_id.as_deref(), Some("factory.rock"));
}
