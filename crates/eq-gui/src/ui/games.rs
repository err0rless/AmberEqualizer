//! The page for presets that follow the running game.

use eframe::egui::{
    Align2, FontId, Rect, RectAlign, RichText, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use eq_core::Profile;
use eq_core::measurement::Measurement;

use super::menus::{self, choice, item, menu, picker};
use super::page::{caption, cell, column, group, heading, note, row, separator};
use super::widgets::{
    Emphasis, Icon, button, icon_button, labelled_icon_button, progress, short_freq, signed_db,
    switch,
};
use crate::backend::OpenProgram;
use crate::games::Games;
use crate::measuring::{self, LEAD_SECONDS, Stage};
use crate::theme;

pub enum Action {
    /// The list of open programs is about to be shown.
    ListPrograms,
    Add(OpenProgram),
    Browse,
    /// Explains how to measure the game with this file.
    OpenMeasuring(String),
    CloseMeasuring,
    Measure,
    UseSuggestion(Profile),
}

pub struct View<'a> {
    /// Ids and names.
    pub presets: Vec<(&'a str, &'a str)>,
    pub programs: &'a [OpenProgram],
    /// The equalizer is switched off, so presets change nothing.
    pub is_bypassed: bool,
    /// File of the game that is measured.
    pub measuring: Option<(&'a str, measuring::View<'a>)>,
    /// Finds a preset.
    pub profile: &'a dyn Fn(&str) -> Option<Profile>,
}

pub fn show(ui: &mut Ui, games: &mut Games, view: &View) -> Option<Action> {
    let mut action = None;
    let mut added = None;
    let programs = view.programs.iter().filter(|p| !games.has(&p.name));
    let programs: Vec<&OpenProgram> = programs.collect();
    column(
        ui,
        "게임",
        |ui| added = add_button(ui, &programs),
        |ui| {
            group(ui, "state", |ui| state(ui, games, view));
            caption(ui, "내 게임");
            if games.list.is_empty() {
                group(ui, "none", |ui| {
                    cell(ui, |ui| {
                        note(ui, "게임을 추가하면 그 게임의 프리셋을 고를 수 있습니다.")
                    });
                });
            }
            let mut removed = None;
            for index in 0..games.list.len() {
                let program = games.list[index].program.clone();
                group(ui, program, |ui| {
                    if game(ui, games, index, view, &mut action) {
                        removed = Some(index);
                    }
                });
            }
            if let Some(index) = removed {
                games.list.remove(index);
            }
        },
    );
    action.or(added)
}

/// `programs` are those that are open and not in the list yet.
fn add_button(ui: &mut Ui, programs: &[&OpenProgram]) -> Option<Action> {
    let mut action = None;
    let add = labelled_icon_button(ui, Icon::Plus, "게임 추가", Emphasis::Normal, true);
    if add.clicked() {
        action = Some(Action::ListPrograms);
    }
    menu(&add, RectAlign::BOTTOM_END, |ui| {
        for program in programs {
            let name = format!("{}  ({})", shortened(&program.title), program.name);
            if item(ui, &name).clicked() {
                action = Some(Action::Add(OpenProgram::clone(program)));
            }
        }
        if !programs.is_empty() {
            menus::separator(ui);
        }
        if item(ui, "실행 파일에서 선택").clicked() {
            action = Some(Action::Browse);
        }
    });
    action
}

/// The switch, and what goes on at the moment.
fn state(ui: &mut Ui, games: &mut Games, view: &View) {
    let text = "게임을 켜면 그 게임의 프리셋으로 바뀌고, 끄면 원래 쓰던 소리로 돌아갑니다. 함께 켠 음악과 Discord에도 적용됩니다.";
    cell(ui, |ui| {
        heading(ui, "게임별 자동 전환", text, |ui| {
            switch(ui, &mut games.enabled, "게임별 자동 전환");
        });
    });
    let Some(game) = games.active().filter(|_| games.enabled) else {
        return;
    };
    separator(ui, 0.0);
    let title = format!("{} 실행 중", game.name);
    let title = RichText::new(title)
        .font(theme::semibold(15.0))
        .color(theme::ACCENT);
    let text = if view.is_bypassed {
        "이퀄라이저가 꺼져 있어 소리는 바뀌지 않습니다. 아래에서 켜세요."
    } else {
        "게임 중에 직접 고른 다른 프리셋은 게임을 꺼도 그대로 둡니다."
    };
    cell(ui, |ui| row(ui, title, text, |_| {}));
}

fn shortened(title: &str) -> String {
    const LONGEST: usize = 28;
    if title.chars().count() <= LONGEST {
        return title.into();
    }
    title.chars().take(LONGEST - 1).chain(['…']).collect()
}

/// Returns whether the game should be removed.
fn game(
    ui: &mut Ui,
    games: &mut Games,
    index: usize,
    view: &View,
    action: &mut Option<Action>,
) -> bool {
    let is_active = games
        .active()
        .is_some_and(|g| g.program == games.list[index].program);
    let game = &mut games.list[index];
    let measured = view.measuring.as_ref().filter(|(p, _)| *p == game.program);
    let measured = measured.map(|(_, state)| state);
    let mut remove = false;
    let color = if is_active {
        theme::ACCENT
    } else {
        theme::TEXT
    };
    let title = RichText::new(&game.name)
        .font(theme::semibold(15.0))
        .color(color);
    cell(ui, |ui| {
        row(ui, title, &game.program, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            remove = icon_button(ui, Icon::Trash, &format!("{} 빼기", game.name), true).clicked();
            let label = format!("{} 소리 측정", game.name);
            let others_run = matches!(view.measuring, Some((_, measuring::View::Running(..))))
                || measured.is_some();
            let measure = button(ui, "소리 측정", Emphasis::Normal, !others_run);
            measure.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !others_run, &label));
            if measure.clicked() {
                *action = Some(Action::OpenMeasuring(game.program.clone()));
            }
            let current = view.presets.iter().find(|(id, _)| *id == game.preset);
            let current = current.map_or("프리셋 선택", |(_, name)| name);
            let label = format!("{} 프리셋", game.name);
            picker(ui, &label, current, 190.0, |ui| {
                for (id, name) in &view.presets {
                    if choice(ui, name, *id == game.preset).clicked() {
                        game.preset = id.to_string();
                    }
                }
            });
        });
        if measured.is_none()
            && let Some(advice) = game.advice()
        {
            note(ui, advice);
        }
    });
    if let Some(state) = measured {
        let base = (view.profile)(&game.preset).unwrap_or_default();
        separator(ui, 0.0);
        cell(ui, |ui| measurement(ui, state, &base, action));
    }
    remove
}

/// The steps of a measurement and its result.
fn measurement(ui: &mut Ui, state: &measuring::View, base: &Profile, action: &mut Option<Action>) {
    match state {
        measuring::View::Guide => {
            let text = "발소리와 총소리를 비교해 프리셋 값을 제안합니다.";
            heading(ui, "게임 소리 측정", text, |ui| {
                start_or_close(ui, "측정 시작", action);
            });
            let steps = [
                "1. 게임을 켜고 훈련장의 조용한 곳으로 가세요.".to_string(),
                format!("2. '측정 시작'을 누르고 {LEAD_SECONDS}초 안에 게임으로 돌아가세요."),
                format!(
                    "3. 삑 한 번: {}초 동안 가만히, 두 번: {}초 동안 뛰기, 세 번: {}초 동안 총 쏘기. 내려가는 소리가 나면 끝입니다.",
                    Stage::Idle.seconds(),
                    Stage::Steps.seconds(),
                    Stage::Shots.seconds()
                ),
            ];
            note(ui, &steps.join("\n"));
            note(
                ui,
                "게임 소리만 녹음하고 분석한 뒤 바로 지웁니다. 그동안 이퀄라이저 효과는 꺼집니다.",
            );
        }
        measuring::View::Running(stage, done) => {
            let (title, text) = match stage {
                Stage::Lead => ("게임으로 돌아가세요", "삑 소리가 나면 시작합니다."),
                Stage::Idle => ("가만히 있으세요", "주변 소리를 녹음하고 있습니다."),
                Stage::Steps => ("뛰어다니세요", "발소리를 녹음하고 있습니다."),
                Stage::Shots => ("총을 계속 쏘세요", "총소리를 녹음하고 있습니다."),
            };
            heading(ui, title, text, |ui| {
                if labelled_icon_button(ui, Icon::Stop, "취소", Emphasis::Normal, true).clicked()
                {
                    *action = Some(Action::CloseMeasuring);
                }
            });
            progress(ui, *done, theme::ACCENT);
        }
        measuring::View::Failed(problem) => {
            heading(ui, "측정하지 못했습니다", problem, |ui| {
                start_or_close(ui, "다시 측정", action);
            });
        }
        measuring::View::Done(measurement) => result(ui, measurement, base, action),
    }
}

fn start_or_close(ui: &mut Ui, start: &str, action: &mut Option<Action>) {
    if button(ui, start, Emphasis::Primary, true).clicked() {
        *action = Some(Action::Measure);
    }
    if button(ui, "닫기", Emphasis::Normal, true).clicked() {
        *action = Some(Action::CloseMeasuring);
    }
}

fn result(ui: &mut Ui, found: &Measurement, base: &Profile, action: &mut Option<Action>) {
    /// A smaller difference is not worth a change.
    const CLEARLY_DB: f32 = 1.0;
    let suggested = found.suggest(base);
    let (now, then) = (found.gain_db(base), found.gain_db(&suggested));
    let is_better = then > now + CLEARLY_DB;
    let title = if is_better {
        "발소리를 더 잘 들리게 할 수 있습니다"
    } else {
        "지금 프리셋으로 충분합니다"
    };
    let text = format!(
        "총소리에 비해 발소리가 지금 프리셋은 {} dB, 제안은 {} dB 커집니다.",
        signed_db(now),
        signed_db(then)
    );
    heading(ui, title, &text, |ui| {
        let emphasis = if is_better {
            Emphasis::Primary
        } else {
            Emphasis::Normal
        };
        if button(ui, "저장하고 사용", emphasis, true).clicked() {
            *action = Some(Action::UseSuggestion(suggested.clone()));
        }
        if button(ui, "다시 측정", Emphasis::Normal, true).clicked() {
            *action = Some(Action::Measure);
        }
        if button(ui, "닫기", Emphasis::Normal, true).clicked() {
            *action = Some(Action::CloseMeasuring);
        }
    });
    chart(ui, &suggested);
    note(
        ui,
        "회색은 총소리가 클 때만 줄이고, 주황색은 조용할 때만 키웁니다. 내 발소리로 잰 값이라 멀리 있는 적의 발소리는 다를 수 있습니다.",
    );
}

/// The gains of all bands.
fn chart(ui: &mut Ui, profile: &Profile) {
    const HEIGHT: f32 = 112.0;
    const DB: f32 = 4.5;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let painter = ui.painter();
    let zero = rect.top() + 44.0;
    let slot = rect.width() / profile.bands.len() as f32;
    let font = FontId::proportional(12.0);
    painter.hline(rect.x_range(), zero, (1.0, theme::LINE));
    for (i, band) in profile.bands.iter().enumerate() {
        let x = rect.left() + (i as f32 + 0.5) * slot;
        let end = zero - band.gain_db * DB;
        let bar = Rect::from_two_pos(pos2(x - 9.0, zero), pos2(x + 9.0, end));
        let raises = band.gain_db > 0.0;
        let color = if raises { theme::ACCENT } else { theme::MUTED };
        painter.rect_filled(bar, 5.0, color);
        let (align, y) = if raises {
            (Align2::CENTER_BOTTOM, end - 2.0)
        } else {
            (Align2::CENTER_TOP, end + 2.0)
        };
        if band.gain_db != 0.0 {
            let text = signed_db(band.gain_db);
            painter.text(pos2(x, y), align, text, font.clone(), theme::TEXT);
        }
        let at = pos2(x, rect.bottom());
        let freq = short_freq(band.freq);
        painter.text(at, Align2::CENTER_BOTTOM, freq, font.clone(), theme::MUTED);
    }
}
