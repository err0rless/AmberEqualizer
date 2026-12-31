//! The page for presets that follow the running game.

use eframe::egui::{
    Align2, FontId, Rect, RectAlign, RichText, Sense, Ui, WidgetInfo, WidgetType, lerp, pos2, vec2,
};
use eq_core::measurement::{Measurement, Strength};
use eq_core::{Profile, tr};

use super::menus::{self, choice, item, menu, picker};
use super::motion::{self, Spring};
use super::page::{caption, cell, column, filled_group, group, heading, note, row, separator};
use super::widgets::{
    Emphasis, Icon, button, icon_button, labelled_icon_button, progress, segmented, short_freq,
    signed_db, switch,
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
    ChangeStrength(Strength),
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
        tr("게임", "Games"),
        |ui| added = add_button(ui, &programs),
        |ui| {
            group(ui, "state", |ui| state(ui, games, view));
            caption(ui, tr("내 게임", "My games"));
            if games.list.is_empty() {
                group(ui, "none", |ui| {
                    cell(ui, |ui| {
                        note(
                            ui,
                            tr(
                                "게임을 추가하면 그 게임에 쓸 프리셋을 고를 수 있습니다.",
                                "Add a game to choose a preset for it.",
                            ),
                        )
                    });
                });
            }
            let mut removed = None;
            for index in 0..games.list.len() {
                let listed = &games.list[index];
                let (program, is_on) = (listed.program.clone(), games.follows(listed));
                let id = ui.id().with(("follows", &program));
                let on = motion::on(ui.ctx(), id, is_on, Spring::SMOOTH);
                let fill = theme::CANVAS.lerp_to_gamma(theme::CARD, lerp(0.5..=1.0, on));
                filled_group(ui, program, fill, |ui| {
                    if game(ui, games, index, view, on, &mut action) {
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
    let add = labelled_icon_button(
        ui,
        Icon::Plus,
        tr("게임 추가", "Add game"),
        Emphasis::Normal,
        true,
    );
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
        if item(ui, tr("실행 파일에서 선택", "Choose a program file")).clicked() {
            action = Some(Action::Browse);
        }
    });
    action
}

/// The switch, and what goes on at the moment.
fn state(ui: &mut Ui, games: &mut Games, view: &View) {
    let text = tr(
        "게임을 켜면 그 게임의 프리셋으로 바뀌고, 끄면 원래 소리로 돌아갑니다. 함께 켠 음악과 Discord에도 적용됩니다.",
        "Starting a game switches to its preset, and closing it brings your sound back. Music and Discord playing along are affected too.",
    );
    cell(ui, |ui| {
        heading(
            ui,
            tr("게임별 자동 전환", "Switch presets automatically"),
            text,
            |ui| {
                switch(
                    ui,
                    &mut games.enabled,
                    tr("게임별 자동 전환", "Switch presets automatically"),
                );
            },
        );
    });
    let Some(game) = games.active().filter(|_| games.enabled) else {
        return;
    };
    separator(ui, 0.0);
    let title = tr!("{} 실행 중", "{} is running", game.title());
    let title = RichText::new(title)
        .font(theme::semibold(15.0))
        .color(theme::ACCENT);
    let text = if view.is_bypassed {
        tr(
            "이퀄라이저가 꺼져 있어 소리가 바뀌지 않습니다. 아래에서 켜세요.",
            "The equalizer is off, so the sound stays the same. Turn it on below.",
        )
    } else {
        tr(
            "게임 중에 다른 프리셋을 직접 고르면 게임을 꺼도 그대로 유지합니다.",
            "If you pick another preset while playing, it stays after the game.",
        )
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

/// `on` goes to 0 while the sound does not follow the game. Returns whether the game
/// should be removed.
fn game(
    ui: &mut Ui,
    games: &mut Games,
    index: usize,
    view: &View,
    on: f32,
    action: &mut Option<Action>,
) -> bool {
    /// What still can be used, but has no effect at the moment.
    const FAINT: f32 = 0.42;
    let follows_any = games.enabled;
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
    // The row changes the game meanwhile.
    let name = game.title().to_string();
    let title = RichText::new(&name)
        .font(theme::semibold(15.0))
        .color(color);
    cell(ui, |ui| {
        let whole = ui.opacity();
        // Somebody who measures reads all of it.
        if measured.is_none() {
            ui.multiply_opacity(lerp(FAINT..=1.0, on));
        }
        row(ui, title, &game.program, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.scope(|ui| {
                // The way back stays clear.
                if follows_any {
                    ui.set_opacity(whole);
                }
                let label = tr!("{} 자동 전환", "Switch for {}", name);
                switch(ui, &mut game.automatic, &label).on_hover_text(tr(
                    "이 게임을 켜면 프리셋을 자동으로 바꿉니다",
                    "Switches to the preset when this game starts",
                ));
            });
            ui.add_space(2.0);
            remove =
                icon_button(ui, Icon::Trash, &tr!("{} 빼기", "Remove {}", name), true).clicked();
            let label = tr!("{} 소리 측정", "Measure {}", name);
            let others_run = matches!(view.measuring, Some((_, measuring::View::Running(..))))
                || measured.is_some();
            let measure = button(
                ui,
                tr("소리 측정", "Measure"),
                Emphasis::Normal,
                !others_run,
            );
            measure.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !others_run, &label));
            if measure.clicked() {
                *action = Some(Action::OpenMeasuring(game.program.clone()));
            }
            let current = view.presets.iter().find(|(id, _)| *id == game.preset);
            let current = current
                .map_or(tr("프리셋 선택", "Choose a preset"), |(_, preset)| {
                    preset
                });
            let label = tr!("{} 프리셋", "Preset for {}", name);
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
            let text = tr(
                "발소리와 총소리를 비교해 발소리가 잘 들리는 값을 제안합니다.",
                "Compares footsteps with gunshots and suggests a preset that brings out footsteps.",
            );
            heading(
                ui,
                tr("게임 소리 측정", "Measure the game"),
                text,
                |ui| {
                    start_or_close(ui, tr("측정 시작", "Start"), action);
                },
            );
            let steps = [
                tr(
                    "1. 게임을 켜고 훈련장의 조용한 곳으로 가세요.",
                    "1. Start the game and find a quiet spot in training mode.",
                )
                .to_string(),
                tr!(
                    "2. '측정 시작'을 누르고 {LEAD_SECONDS}초 안에 게임으로 돌아가세요.",
                    "2. Press 'Start' and return to the game within {LEAD_SECONDS} seconds."
                ),
                tr!(
                    "3. 삑 소리가 한 번 나면 {}초 동안 가만히 있고, 두 번 나면 {}초 동안 뛰고, 세 번 나면 {}초 동안 총을 쏘세요. 낮아지는 소리가 나면 끝입니다.",
                    "3. One beep: stand still for {} s. Two beeps: run for {} s. Three beeps: shoot for {} s. A falling tone means you're done.",
                    Stage::Idle.seconds(),
                    Stage::Steps.seconds(),
                    Stage::Shots.seconds()
                ),
            ];
            note(ui, &steps.join("\n"));
            note(
                ui,
                tr(
                    "게임 소리만 녹음하고, 분석한 뒤 바로 지웁니다. 측정하는 동안에는 이퀄라이저가 꺼집니다.",
                    "Only the game is recorded, and the recording is deleted right after the analysis. The equalizer is off meanwhile.",
                ),
            );
        }
        measuring::View::Running(stage, done) => {
            let (title, text) = match stage {
                Stage::Lead => (
                    tr("게임으로 돌아가세요", "Go back to the game"),
                    tr("삑 소리가 나면 시작합니다.", "It starts with a beep."),
                ),
                Stage::Idle => (
                    tr("가만히 있으세요", "Stand still"),
                    tr(
                        "주변 소리를 녹음하고 있습니다.",
                        "Recording the surroundings.",
                    ),
                ),
                Stage::Steps => (
                    tr("뛰어다니세요", "Run around"),
                    tr("발소리를 녹음하고 있습니다.", "Recording your footsteps."),
                ),
                Stage::Shots => (
                    tr("총을 계속 쏘세요", "Keep shooting"),
                    tr("총소리를 녹음하고 있습니다.", "Recording your gunshots."),
                ),
            };
            heading(ui, title, text, |ui| {
                if labelled_icon_button(
                    ui,
                    Icon::Stop,
                    tr("취소", "Cancel"),
                    Emphasis::Normal,
                    true,
                )
                .clicked()
                {
                    *action = Some(Action::CloseMeasuring);
                }
            });
            progress(ui, *done, theme::ACCENT);
        }
        measuring::View::Failed(problem) => {
            heading(
                ui,
                tr("측정하지 못했습니다", "Couldn't measure"),
                problem,
                |ui| {
                    start_or_close(ui, tr("다시 측정", "Measure again"), action);
                },
            );
        }
        measuring::View::Done(measurement, strength) => {
            result(ui, measurement, *strength, base, action);
        }
    }
}

fn start_or_close(ui: &mut Ui, start: &str, action: &mut Option<Action>) {
    if button(ui, start, Emphasis::Primary, true).clicked() {
        *action = Some(Action::Measure);
    }
    if button(ui, tr("닫기", "Close"), Emphasis::Normal, true).clicked() {
        *action = Some(Action::CloseMeasuring);
    }
}

fn result(
    ui: &mut Ui,
    found: &Measurement,
    strength: Strength,
    base: &Profile,
    action: &mut Option<Action>,
) {
    /// A smaller difference is not worth a change.
    const CLEARLY_DB: f32 = 1.0;
    let suggested = found.suggest(base, strength);
    let (now, then) = (found.change(base), found.change(&suggested));
    let is_better = then.gain_db() > now.gain_db() + CLEARLY_DB;
    let title = if is_better {
        tr(
            "발소리를 더 잘 들리게 할 수 있습니다",
            "Footsteps can be easier to hear",
        )
    } else {
        tr(
            "지금 프리셋으로 충분합니다",
            "Your preset is already good enough",
        )
    };
    let text = tr!(
        "지금 프리셋과 비교하면 발소리 {} dB, 총소리 {} dB",
        "Footsteps {} dB, gunshots {} dB compared to now",
        signed_db(then.steps - now.steps),
        signed_db(then.shots - now.shots)
    );
    heading(ui, title, &text, |ui| {
        let emphasis = if is_better {
            Emphasis::Primary
        } else {
            Emphasis::Normal
        };
        if button(ui, tr("저장하고 사용", "Save and use"), emphasis, true).clicked() {
            *action = Some(Action::UseSuggestion(suggested.clone()));
        }
        if button(ui, tr("다시 측정", "Measure again"), Emphasis::Normal, true).clicked() {
            *action = Some(Action::Measure);
        }
        if button(ui, tr("닫기", "Close"), Emphasis::Normal, true).clicked() {
            *action = Some(Action::CloseMeasuring);
        }
    });
    let what = if strength == Strength::Gentle {
        tr(
            "큰 총소리만 조금 줄입니다.",
            "Lowers only loud gunshots a little.",
        )
        .to_string()
    } else {
        tr!(
            "총소리를 줄이고 '작은 소리 키우기'를 {:.0}%로 맞춥니다. 바람 소리 등도 커집니다.",
            "Lowers gunshots and sets 'Boost quiet sounds' to {:.0}%. Wind gets louder too.",
            100.0 * suggested.leveling
        )
    };
    heading(ui, tr("세기", "Strength"), &what, |ui| {
        let mut chosen = strength;
        let options = [
            (Strength::Gentle, tr("은은하게", "Gentle")),
            (Strength::Normal, tr("보통", "Normal")),
            (Strength::Strong, tr("강하게", "Strong")),
        ];
        segmented(ui, &mut chosen, &options);
        if chosen != strength {
            *action = Some(Action::ChangeStrength(chosen));
        }
    });
    chart(ui, &suggested);
    let how = if strength == Strength::Gentle {
        tr(
            "회색은 총소리가 클 때만 줄이고, 주황색은 조용할 때만 키웁니다.",
            "Grey parts are lowered only during loud gunshots, orange ones boosted only when it's quiet.",
        )
    } else {
        tr(
            "회색은 총소리가 클 때만 줄입니다. 2.8k는 발소리가 선명하도록 항상 키웁니다.",
            "Grey parts are lowered only during loud gunshots. 2.8k is always boosted to make footsteps clearer.",
        )
    };
    note(ui, how);
    note(
        ui,
        tr(
            "내 발소리로 측정한 값이라 멀리 있는 적의 발소리에는 다를 수 있습니다.",
            "This is based on your own footsteps, so distant enemies may sound different.",
        ),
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
