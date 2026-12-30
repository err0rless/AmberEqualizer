//! The page for presets that follow the running game.

use eframe::egui::{ComboBox, Popup, RichText, Ui};

use super::page::{card, column, heading, note, row};
use super::widgets::{Emphasis, Icon, icon_button, labelled_icon_button};
use crate::backend::OpenProgram;
use crate::games::Games;
use crate::theme;

pub enum Action {
    /// The list of open programs is about to be shown.
    ListPrograms,
    Add(OpenProgram),
    Browse,
}

pub struct View<'a> {
    /// Ids and names.
    pub presets: Vec<(&'a str, &'a str)>,
    pub programs: &'a [OpenProgram],
    /// The equalizer is switched off, so presets change nothing.
    pub is_bypassed: bool,
}

pub fn show(ui: &mut Ui, games: &mut Games, view: &View) -> Option<Action> {
    let mut action = None;
    column(ui, |ui| {
        status(ui, games, view, &mut action);
        let mut removed = None;
        for index in 0..games.list.len() {
            card(ui, |ui| {
                if game(ui, games, index, view) {
                    removed = Some(index);
                }
            });
        }
        if let Some(index) = removed {
            games.list.remove(index);
        }
    });
    action
}

fn status(ui: &mut Ui, games: &Games, view: &View, action: &mut Option<Action>) {
    let active = games.active().filter(|_| games.enabled);
    let (title, text) = match active {
        _ if !games.enabled => (
            "꺼져 있습니다".into(),
            "켜면 게임을 실행할 때 그 게임의 프리셋으로 바뀝니다.",
        ),
        Some(game) if view.is_bypassed => (
            format!("{} 실행 중", game.name),
            "이퀄라이저가 꺼져 있어 소리는 바뀌지 않습니다. 소리 화면에서 켜세요.",
        ),
        Some(game) => (
            format!("{} 실행 중", game.name),
            "게임을 끄면 원래 쓰던 소리로 돌아갑니다. 게임 중에 직접 고른 다른 프리셋은 그대로 둡니다.",
        ),
        None => (
            "게임을 기다리는 중입니다".into(),
            "게임을 켜면 프리셋이 바뀌고, 끄면 원래 쓰던 소리로 돌아갑니다. 함께 켠 음악과 Discord에도 적용됩니다.",
        ),
    };
    card(ui, |ui| {
        heading(ui, &title, text, |ui| {
            let add = labelled_icon_button(ui, Icon::Plus, "게임 추가", Emphasis::Normal, true);
            if add.clicked() {
                *action = Some(Action::ListPrograms);
            }
            Popup::menu(&add).show(|ui| {
                ui.set_min_width(260.0);
                let programs = view.programs.iter().filter(|p| !games.has(&p.name));
                for program in programs {
                    let text = format!("{}  ({})", shortened(&program.title), program.name);
                    if ui.button(text).clicked() {
                        *action = Some(Action::Add(program.clone()));
                    }
                }
                ui.separator();
                if ui.button("실행 파일에서 선택").clicked() {
                    *action = Some(Action::Browse);
                }
            });
        });
    });
}

fn shortened(title: &str) -> String {
    const LONGEST: usize = 28;
    if title.chars().count() <= LONGEST {
        return title.into();
    }
    title.chars().take(LONGEST - 1).chain(['…']).collect()
}

/// Returns whether the game should be removed.
fn game(ui: &mut Ui, games: &mut Games, index: usize, view: &View) -> bool {
    let is_active = games
        .active()
        .is_some_and(|g| g.program == games.list[index].program);
    let game = &mut games.list[index];
    let mut remove = false;
    let color = if is_active {
        theme::ACCENT
    } else {
        theme::TEXT
    };
    let title = RichText::new(&game.name)
        .font(theme::semibold(15.0))
        .color(color);
    row(ui, title, &game.program, |ui| {
        remove = icon_button(ui, Icon::Trash, &format!("{} 빼기", game.name), true).clicked();
        // The box centres itself by this height.
        ui.spacing_mut().interact_size.y = 28.0;
        let current = view.presets.iter().find(|(id, _)| *id == game.preset);
        ComboBox::from_id_salt(("preset", index))
            .selected_text(current.map_or("프리셋 선택", |(_, name)| name))
            .width(180.0)
            .show_ui(ui, |ui| {
                for (id, name) in &view.presets {
                    ui.selectable_value(&mut game.preset, id.to_string(), *name);
                }
            });
    });
    if let Some(advice) = game.advice() {
        note(ui, advice);
    }
    remove
}
