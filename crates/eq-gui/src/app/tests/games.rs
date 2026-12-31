//! Presets and volumes of games, and measuring one.

use super::*;

#[test]
fn a_running_game_changes_the_preset() {
    let mut ui = Ui::new("game");
    ui.click("록");
    ui.log.borrow_mut().hidden = true;
    ui.log.borrow_mut().running = vec!["Discord.exe".into(), "Overwatch.exe".into()];
    ui.harness.run_steps(200);
    let preset = |ui: &mut Ui| ui.app().model.session.preset_id.clone().unwrap();
    assert_eq!(preset(&mut ui), "factory.fps");
    ui.log.borrow_mut().hidden = false;
    ui.app().page = Page::Games;
    ui.run();
    ui.harness.get_by_label("오버워치 실행 중");

    // It is remembered over a restart of the app.
    ui.app().model.save_session().unwrap();
    let mut ui = Ui::open(ui.dir.clone(), |_| {});
    ui.harness.run_steps(200);
    assert_eq!(preset(&mut ui), "factory.rock");
}

#[test]
fn a_game_does_not_undo_what_the_user_does_meanwhile() {
    let mut ui = Ui::new("game-choice");
    // Another preset stays.
    ui.click("록");
    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.app().model.select_preset("factory.pop");
    ui.app().model.session.profile.preamp_db = -7.0;
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), "factory.pop");
    assert_eq!(ui.app().model.session.profile.preamp_db, -7.0);

    // A preset that was saved anew during the game comes back like that.
    ui.app().model.save_as("내 것").unwrap();
    let own = selected(&mut ui);
    run_programs(&mut ui, &["Overwatch.exe"]);
    let model = &mut ui.app().model;
    model.select_preset(&own);
    model.session.profile.preamp_db = -9.0;
    model.save().unwrap();
    model.select_preset("factory.fps");
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), own);
    assert_eq!(ui.app().model.session.profile.preamp_db, -9.0);
    assert!(!ui.app().model.is_modified());
}

#[test]
fn a_new_preset_gets_the_sound_that_the_user_wanted_to_save() {
    let mut ui = Ui::new("game-save");
    ui.app().model.session.profile.preamp_db = -5.0;
    ui.app().ask_for_name();
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(selected(&mut ui), "factory.fps");
    ui.click("저장");
    // The game has nothing to do with it and keeps its sound.
    assert_eq!(selected(&mut ui), "factory.fps");
    assert_eq!(preset_of(&mut ui, "Overwatch.exe"), "factory.fps");
    run_programs(&mut ui, &[]);
    let model = &ui.app().model;
    assert!(model.preset().unwrap().is_user() && !model.is_modified());
    assert_eq!(model.session.profile.preamp_db, -5.0);
}

fn preset_of(ui: &mut Ui, program: &str) -> String {
    let games = &ui.app().model.session.games;
    games.find(program).unwrap().preset.clone()
}

#[test]
fn the_sound_of_a_game_is_saved_for_the_game_even_after_it() {
    for ends in [false, true] {
        let mut ui = Ui::new(&format!("game-save-{ends}"));
        ui.click("록");
        run_programs(&mut ui, &["Overwatch.exe"]);
        ui.app().model.session.profile.preamp_db = -5.0;
        ui.app().ask_for_name();
        if ends {
            run_programs(&mut ui, &[]);
        }
        ui.run();
        ui.click("저장");
        let id = preset_of(&mut ui, "Overwatch.exe");
        let saved = ui.app().model.library().get(&id).unwrap();
        assert!(saved.is_user());
        assert_eq!(saved.profile.preamp_db, -5.0);
        let now = selected(&mut ui);
        assert_eq!(now, if ends { "factory.rock" } else { &id });
    }
}

#[test]
fn a_game_can_be_measured() {
    let mut ui = Ui::new("measure");
    ui.click("록");
    let normal = ui.log.borrow().apo.clone().unwrap().unwrap();
    ui.app().page = Page::Games;
    ui.run();

    // It has to be running.
    ui.click("오버워치 소리 측정");
    ui.click("측정 시작");
    wait_until(&mut ui, "failure", |app| !app.is_measuring());
    ui.run();
    ui.harness.get_by_label("측정하지 못했습니다");
    ui.click("닫기");

    ui.app().model.session.games.list[0].preset = "factory.flat".into();
    ui.log.borrow_mut().running = vec!["Overwatch.exe".into()];
    ui.click("오버워치 소리 측정");
    ui.harness.get_by_label("측정 시작").click();
    ui.harness.run_steps(2);
    if ui.app().is_measuring() {
        // Without the equalizer.
        let during = ui.log.borrow().apo.clone().unwrap().unwrap();
        assert!(during.bands.is_empty());
    }
    wait_until(&mut ui, "measurement", |app| !app.is_measuring());
    ui.run();
    ui.harness
        .get_by_label("발소리를 더 잘 들리게 할 수 있습니다");
    ui.click("저장하고 사용");
    ui.harness.run_steps(200);
    let model = &ui.app().model;
    let preset = model.preset().unwrap();
    assert_eq!(preset.name, "오버워치 측정");
    assert_eq!(model.session.games.list[0].preset, preset.id);
    let gain = |freq: f32| {
        let bands = &model.session.profile.bands;
        bands.iter().find(|b| b.freq == freq).unwrap().gain_db
    };
    assert!(gain(2000.0) > gain(250.0));
    assert_eq!(model.session.profile.leveling, 1.0);

    // Less than what the game has now is possible, too.
    ui.click("오버워치 소리 측정");
    ui.click("측정 시작");
    wait_until(&mut ui, "measurement", |app| !app.is_measuring());
    ui.run();
    ui.click("은은하게");
    ui.click("저장하고 사용");
    ui.harness.run_steps(200);
    assert_eq!(ui.app().model.session.profile.leveling, 0.0);

    // Afterwards the usual sound is back.
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), "factory.rock");
    assert_eq!(ui.log.borrow().apo, Some(Some(normal)));
}

#[test]
fn quitting_while_measuring_restores_the_profile() {
    let with_apo = |b: &mut DemoBackend| b.devices.iter_mut().for_each(|d| d.has_apo = true);
    let mut ui = Ui::with("measure-quit", with_apo);
    ui.click("헤드폰(FiiO K11)");
    ui.click("출력 설정");
    ui.click("이 장치만 따로 설정 사용");
    ui.click("닫기");
    ui.click("베이스 부스트");
    let own = ui.log.borrow().own.clone();
    assert_eq!(own.len(), 1);
    let normal = ui.log.borrow().apo.clone();
    ui.app().model.session.games.enabled = false;
    ui.log.borrow_mut().running = vec!["Overwatch.exe".into()];
    ui.app().measuring = Some(Measuring::new("Overwatch.exe".into()));
    let app = ui.app();
    app.measuring
        .as_mut()
        .unwrap()
        .start(&mut *app.backend)
        .unwrap();
    let wanted = app.wanted();
    assert!(wanted.profile.bands.is_empty());
    app.apply(wanted).unwrap();
    assert_ne!(ui.log.borrow().apo, normal);
    // The game may play on any output.
    assert!(ui.log.borrow().own.is_empty());
    eframe::App::on_exit(ui.app(), None);
    assert_eq!(ui.log.borrow().apo, normal);
    assert_eq!(ui.log.borrow().own, own);
}

#[test]
fn a_measurement_ends_with_its_game() {
    let mut ui = Ui::new("measure-end");
    ui.app().page = Page::Games;
    ui.run();
    ui.click("배틀그라운드 소리 측정");
    ui.harness.get_by_label("게임 소리 측정");
    ui.click("배틀그라운드 빼기");
    assert!(ui.app().measuring.is_none());
}

#[test]
fn games_can_be_added_and_removed() {
    let mut ui = Ui::new("games");
    ui.app().page = Page::Games;
    ui.run();
    ui.click("게임 추가");
    ui.click("새 게임  (NewGame.exe)");
    ui.log.borrow_mut().running = vec!["newgame.exe".into()];
    ui.harness.run_steps(200);
    let session = &ui.app().model.session;
    assert_eq!(session.preset_id.as_deref(), Some("factory.fps"));
    ui.click("새 게임 빼기");
    ui.harness.run_steps(200);
    let session = &ui.app().model.session;
    assert_eq!(session.preset_id.as_deref(), Some("factory.flat"));
    assert_eq!(session.games.list.len(), 2);
}

#[test]
fn a_preset_tuned_in_a_game_stays_with_it() {
    let mut ui = Ui::new("tuned");
    ui.click("록");
    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.app().model.session.profile.bands[2].gain_db = -9.0;
    ui.run();
    ui.click("새 프리셋으로 저장");
    ui.click("저장");
    let own = selected(&mut ui);
    let text = ui.app().toast.as_ref().unwrap().detail.clone();
    assert!(text.contains("오버워치에 지정"), "{text}");
    run_programs(&mut ui, &[]);
    assert_eq!(selected(&mut ui), "factory.rock");
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(selected(&mut ui), own);
    assert_eq!(ui.app().model.session.profile.bands[2].gain_db, -9.0);
}

#[test]
fn volumes_of_a_game_do_not_need_its_preset() {
    let mut ui = Ui::new("no-preset");
    let level = eq_audio::Level {
        volume: 0.2,
        muted: false,
    };
    let game = &mut ui.app().model.session.games.list[0];
    game.volumes.insert("Spotify.exe".into(), level);
    game.preset = "user.99".into();
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
}

#[test]
fn volumes_belong_to_the_running_game() {
    let mut ui = Ui::new("volume");
    assert_eq!(ui.log.borrow().pace, eq_audio::Pace::Off);
    ui.app().page = Page::Volume;
    ui.run();
    assert_eq!(ui.log.borrow().pace, eq_audio::Pace::Fast);
    let slider = ui.harness.get_by_label("Spotify 음량").rect();
    let at = |t: f32| {
        pos2(
            slider.left() + 14.0 + (slider.width() - 28.0) * t,
            slider.center().y,
        )
    };
    ui.drag(at(0.5), vec2(0.0, 0.0) + (at(0.6) - at(0.5)));
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.6);

    run_programs(&mut ui, &["Overwatch.exe"]);
    ui.drag(at(0.6), at(0.2) - at(0.6));
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
    ui.click("Discord 음소거");
    assert!(volume_of(&ui, "Discord.exe").muted);

    // It also ends while nobody looks.
    ui.app().page = Page::Sound;
    run_programs(&mut ui, &[]);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.6);
    assert!(!volume_of(&ui, "Discord.exe").muted);
    assert_eq!(ui.log.borrow().pace, eq_audio::Pace::Off);

    // The next time it is the same, until the user drops it.
    run_programs(&mut ui, &["Overwatch.exe"]);
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.2);
    ui.app().page = Page::Volume;
    ui.run();
    ui.click("평소 음량으로");
    assert_eq!(volume_of(&ui, "Spotify.exe").volume, 0.6);
    assert!(!volume_of(&ui, "Discord.exe").muted);
}
