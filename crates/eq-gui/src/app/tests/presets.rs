//! Presets, undo and import.

use super::*;
use crate::app::toast::ToastUndo;

#[test]
fn choosing_a_preset_reaches_equalizer_apo() {
    let mut ui = Ui::new("preset");
    ui.click("발소리 강조");
    let expected = ui.app().model.library().get("factory.fps").unwrap();
    let expected = expected.profile.clone();
    assert_eq!(ui.log.borrow().apo, Some(Some(expected)));

    ui.click("이퀄라이저");
    assert_eq!(ui.log.borrow().apo, Some(None));
    ui.key(Modifiers::NONE, Key::Space);
    assert!(matches!(ui.log.borrow().apo, Some(Some(_))));
}

#[test]
fn leveling_is_part_of_the_preset() {
    let mut ui = Ui::new("leveling");
    let at = ui.center("작은 소리 키우기");
    ui.drag(at, vec2(100.0, 0.0));
    let leveling = ui.app().model.session.profile.leveling;
    assert!(leveling > 0.2 && leveling < 0.6, "{leveling}");
    let sent = ui.log.borrow().apo.clone().unwrap().unwrap();
    assert_eq!(sent.leveling, leveling);
    ui.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(ui.app().model.session.profile.leveling, 0.0);
}

#[test]
fn a_new_preset_is_saved_renamed_and_deleted() {
    let mut ui = Ui::new("save");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    ui.click("새 프리셋으로 저장");
    // The suggested name is selected, so typing replaces it.
    ui.event(Event::Text("내 게임".into()));
    ui.key(Modifiers::NONE, Key::Enter);
    let id = ui.app().model.session.preset_id.clone().unwrap();
    assert_eq!(ui.app().model.preset().unwrap().name, "내 게임");
    assert!(!ui.app().model.is_modified());

    let row = ui.preset("내 게임");
    ui.event(Event::PointerMoved(row));
    ui.run();
    ui.click("내 게임 메뉴");
    ui.click("이름 변경");
    ui.event(Event::Text("랭크".into()));
    ui.click("저장");
    assert_eq!(ui.app().model.library().get(&id).unwrap().name, "랭크");

    let row = ui.preset("랭크");
    ui.event(Event::PointerMoved(row));
    ui.run();
    ui.click("랭크 메뉴");
    ui.click("삭제");
    assert!(ui.app().model.library().get(&id).is_none());
    ui.click("실행 취소");
    assert!(ui.app().model.library().get(&id).is_some());
}

#[test]
fn switching_presets_can_bring_edits_back() {
    let mut ui = Ui::new("switch");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let edited = ui.gains();
    ui.click("록");
    assert_ne!(ui.gains(), edited);
    ui.click("실행 취소");
    assert_eq!(ui.gains(), edited);
}

#[test]
fn everything_is_restored_after_a_restart() {
    let mut ui = Ui::new("restart");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let gains = ui.gains();
    ui.harness.run_steps(80);
    let mut again = Ui::open(ui.dir.clone(), |_| {});
    assert_eq!(again.gains(), gains);
}

#[test]
fn autoeq_files_can_be_imported() {
    let file = std::env::temp_dir().join(format!("eq-app-{}-HD 600.txt", std::process::id()));
    std::fs::write(
        &file,
        "Preamp: -3 dB\nFilter 1: ON PK Fc 100 Hz Gain 3 dB Q 1\n",
    )
    .unwrap();
    let mut ui = Ui::with("import", |b| b.import = Some(file.clone()));
    ui.click("가져오기 (Equalizer APO, AutoEq)");
    assert_eq!(ui.gains(), [3.0]);
    let name = ui.app().model.preset().unwrap().name.clone();
    assert!(name.ends_with("HD 600"), "{name}");
}

#[test]
fn a_deleted_preset_survives_choosing_another_one() {
    let mut ui = Ui::new("delete-select");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let id = {
        let model = &mut ui.app().model;
        model.save_as("랭크").unwrap();
        model.session.preset_id.clone().unwrap()
    };
    let ctx = ui.harness.ctx.clone();
    ui.app().preset_action(&ctx, Action::Delete(id.clone()));
    ui.run();
    ui.click("록");
    ui.click("실행 취소");
    assert!(ui.app().model.library().get(&id).is_some());
    assert_eq!(
        ui.app().model.session.preset_id.as_deref(),
        Some("factory.rock")
    );
}

#[test]
fn a_click_beside_the_dialog_keeps_the_name() {
    let mut ui = Ui::new("beside");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    ui.click("새 프리셋으로 저장");
    let beside = pos2(1100.0, 700.0);
    ui.event(Event::PointerMoved(beside));
    ui.button(beside, true);
    ui.button(beside, false);
    ui.run();
    assert!(matches!(ui.app().dialog, Some(Dialog::SaveAs(..))));
    ui.key(Modifiers::NONE, Key::Escape);
    assert!(ui.app().dialog.is_none());
}

#[test]
fn a_toast_never_undoes_a_later_edit() {
    let mut ui = Ui::new("toast");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -20.0));
    let edited = ui.gains();
    ui.click("록");
    ui.click("실행 취소");
    assert_eq!(ui.gains(), edited);

    ui.click("록");
    let node = ui.node_of(2);
    ui.drag(node, vec2(0.0, -30.0));
    assert!(ui.app().model.is_modified());
    assert!(ui.harness.query_by_label("실행 취소").is_none());
}

#[test]
fn a_deletion_is_undone_only_once() {
    let mut ui = Ui::new("delete-twice");
    ui.app().model.session.profile.bands[0].gain_db = 3.0;
    ui.app().model.save_as("랭크").unwrap();
    let id = selected(&mut ui);
    let ctx = ui.harness.ctx.clone();
    ui.app().preset_action(&ctx, Action::Delete(id.clone()));
    ui.run();
    assert!(ui.harness.query_by_label("실행 취소").is_some());
    ui.key(Modifiers::COMMAND, Key::Z);
    assert!(ui.app().model.library().get(&id).is_some());
    assert!(ui.harness.query_by_label("실행 취소").is_none());
}

#[test]
fn a_long_message_leaves_room_for_the_title() {
    let mut ui = Ui::new("long-message");
    let ctx = ui.harness.ctx.clone();
    let name = "아주 긴 이름".repeat(12);
    let toast = Toast::problem(&name).detail(name.replace(' ', ""));
    let undo = ToastUndo::Deleted("user.99".into());
    ui.app().notify(&ctx, toast.undo(undo));
    ui.run();
    let message = ui.harness.get_by_label_contains(&name).rect();
    assert!(message.width() <= 381.0, "{message:?}");
    let undo = ui.harness.get_by_label("실행 취소").rect();
    assert!(message.contains_rect(undo), "{message:?} {undo:?}");
}
