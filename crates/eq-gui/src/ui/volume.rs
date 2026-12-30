//! The page with the volumes of Windows and of single programs.

use eframe::egui::{
    Align, Align2, CornerRadius, Label, Layout, Rect, RichText, Sense, TextureHandle, Ui, pos2,
    vec2,
};
use eq_audio::{Device, Level, Master, SYSTEM_SOUNDS};

use super::menus::{noted_choice, picker};
use super::page::{caption, cell, column, footnote, group, heading, note, separator};
use super::widgets::{
    Emphasis, Icon, button, chip, icon_button, level_bar, paint_icon, percent, slider,
};
use crate::mixer::DURING_CALLS;
use crate::theme;

pub enum Action {
    Master(Level),
    /// Plays everything on the device with this id.
    Output(String),
    Set(String, Level),
    /// Whether a program gets quieter during calls.
    Quiet(String, bool),
    /// Drops the volumes of the running game.
    Forget,
}

pub struct Row<'a> {
    /// Name of its file.
    pub program: &'a str,
    pub name: String,
    pub icon: Option<&'a TextureHandle>,
    pub level: Level,
    pub peak: f32,
    /// It is playing, or could at any moment.
    pub is_active: bool,
    pub state: &'static str,
    pub is_game: bool,
    pub is_caller: bool,
}

pub struct View<'a> {
    pub master: Option<Master>,
    /// What Windows can play on. Empty if that is not to be changed here.
    pub outputs: &'a [Device],
    /// Id of the chosen one.
    pub output: Option<&'a str>,
    pub rows: Vec<Row<'a>>,
    /// Files and names of programs, and whether they get quieter during calls.
    pub quiet: Vec<(String, String, bool)>,
    /// The game that is running.
    pub game: Option<&'a str>,
    /// It has volumes of its own.
    pub has_own: bool,
    pub follows_games: bool,
}

/// A name for a program that has none.
pub fn plain_name(program: &str) -> String {
    if program == SYSTEM_SOUNDS {
        return "Windows 알림음".into();
    }
    let stem = program.rsplit_once('.').map_or(program, |(stem, _)| stem);
    let mut letters = stem.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

pub fn show(ui: &mut Ui, view: &View) -> Option<Action> {
    let mut forget = false;
    let mut action = None;
    column(
        ui,
        "음량",
        |ui| forget = view.has_own && button(ui, "평소 음량으로", Emphasis::Normal, true).clicked(),
        |ui| {
            if let Some(master) = &view.master {
                group(ui, "master", |ui| {
                    if let Some(level) =
                        fader(ui, &Fader::of_windows(master, !view.outputs.is_empty()))
                    {
                        action = Some(Action::Master(level));
                    }
                    if !view.outputs.is_empty() {
                        separator(ui, 42.0);
                        outputs(ui, view, &mut action);
                    }
                });
                ui.add_space(4.0);
            }
            let (title, text) = explanation(view);
            caption(ui, &title);
            group(ui, "programs", |ui| {
                if view.rows.is_empty() {
                    cell(ui, |ui| {
                        note(
                            ui,
                            "소리를 내는 프로그램이 아직 없습니다. 게임이나 음악을 켜면 여기에 나타납니다.",
                        );
                    });
                }
                for (i, row) in view.rows.iter().enumerate() {
                    if i > 0 {
                        separator(ui, 42.0);
                    }
                    if let Some(level) = fader(ui, &Fader::of_program(row)) {
                        action = Some(Action::Set(row.program.into(), level));
                    }
                }
            });
            footnote(ui, text);
            ui.add_space(4.0);
            group(ui, "calls", |ui| {
                cell(ui, |ui| calls(ui, view, &mut action));
            });
        },
    );
    if forget {
        action = Some(Action::Forget);
    }
    action
}

/// Whose volumes these are, and what happens when one is changed.
fn explanation(view: &View) -> (String, &'static str) {
    match view.game {
        Some(game) => (
            format!("{game} 음량"),
            "지금 바꾸는 음량은 이 게임에만 기억합니다. 게임을 끄면 평소 음량으로 돌아갑니다.",
        ),
        None if view.follows_games => (
            "평소 음량".into(),
            "게임을 켠 동안 바꾼 음량은 그 게임에만 기억하고, 게임을 끄면 평소 음량으로 돌아갑니다.",
        ),
        None => (
            "평소 음량".into(),
            "게임마다 음량을 따로 기억하려면 게임 화면에서 자동 전환을 켜세요.",
        ),
    }
}

/// A row with a volume.
struct Fader<'a> {
    picture: Picture<'a>,
    title: &'a str,
    /// Stands before what a control does.
    name: &'a str,
    state: &'a str,
    level: Level,
    /// Something may be heard.
    is_active: bool,
    /// What plays, if that is known.
    peak: Option<f32>,
}

enum Picture<'a> {
    Icon(Icon),
    Image(&'a TextureHandle),
    Letter(char),
}

impl<'a> Fader<'a> {
    fn of_windows(master: &'a Master, has_picker: bool) -> Self {
        Self {
            picture: Picture::Icon(Icon::Output),
            title: "Windows 음량",
            name: "Windows 전체",
            // The picker below says where.
            state: if has_picker {
                "모든 프로그램에 적용"
            } else {
                &master.device
            },
            level: master.level,
            is_active: true,
            peak: None,
        }
    }

    fn of_program(row: &'a Row) -> Self {
        Self {
            picture: match row.icon {
                Some(icon) => Picture::Image(icon),
                None => Picture::Letter(row.name.chars().next().unwrap_or('?')),
            },
            title: &row.name,
            name: &row.name,
            state: row.state,
            level: row.level,
            is_active: row.is_active,
            peak: Some(row.peak),
        }
    }
}

/// Returns a new volume.
fn fader(ui: &mut Ui, row: &Fader) -> Option<Level> {
    const HEIGHT: f32 = 60.0;
    const NAME_WIDTH: f32 = 188.0;
    let mut level = row.level;
    let size = vec2(ui.available_width(), HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(HEIGHT);
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.add_space(14.0);
        picture(ui, &row.picture);
        let size = vec2(NAME_WIDTH, 38.0);
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(size);
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add(Label::new(RichText::new(row.title).font(theme::semibold(14.0))).truncate());
            let color = if row.state.starts_with("통화") {
                theme::ACCENT
            } else {
                theme::MUTED
            };
            ui.add(Label::new(RichText::new(row.state).color(color).size(12.0)).truncate());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(11.0);
            let (icon, label) = if level.muted {
                (Icon::Muted, format!("{} 음소거 해제", row.name))
            } else {
                (Icon::Output, format!("{} 음소거", row.name))
            };
            if icon_button(ui, icon, &label, true).clicked() {
                level.muted ^= true;
            }
            percent(ui, &mut level, &format!("{} 퍼센트", row.name));
            let label = format!("{} 음량", row.name);
            let response = slider(ui, &mut level.volume, &label, row.is_active && !level.muted);
            if response.changed() {
                level.muted = false;
            }
            if let Some(peak) = row.peak {
                meter(ui, response.rect, peak * level.volume, level.muted);
            }
        });
    });
    (level != row.level).then_some(level)
}

/// Where Windows plays.
fn outputs(ui: &mut Ui, view: &View, action: &mut Option<Action>) {
    const HEIGHT: f32 = 52.0;
    let size = vec2(ui.available_width(), HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(HEIGHT);
        // In line with the names.
        ui.add_space(62.0);
        ui.label(RichText::new("출력 장치").font(theme::semibold(14.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(14.0);
            let chosen = view.outputs.iter().find(|d| Some(&*d.id) == view.output);
            let name = chosen.map_or("장치 고르기", |d| &d.name);
            // Without any there is no difference to tell.
            let some_have_it = view.outputs.iter().any(|d| d.has_apo);
            picker(ui, "Windows 출력 장치", name, 300.0, |ui| {
                for device in view.outputs {
                    let lacks_it = some_have_it && !device.has_apo;
                    let note = if lacks_it {
                        "이퀄라이저 없음"
                    } else {
                        ""
                    };
                    let is_chosen = Some(&*device.id) == view.output;
                    if noted_choice(ui, &device.name, note, is_chosen).clicked() && !is_chosen {
                        *action = Some(Action::Output(device.id.clone()));
                    }
                }
            });
        });
    });
}

/// A thin line under the slider that shows what plays.
fn meter(ui: &Ui, slider: Rect, peak: f32, muted: bool) {
    const FLOOR_DB: f32 = -60.0;
    let track = Rect::from_min_max(
        pos2(slider.left() + 4.0, slider.bottom() + 1.0),
        pos2(slider.right() - 4.0, slider.bottom() + 3.0),
    );
    let t = (eq_core::gain_to_db(peak) / -FLOOR_DB + 1.0).clamp(0.0, 1.0);
    let t = if muted { 0.0 } else { t };
    level_bar(ui.painter(), track, t, theme::MUTED);
}

fn picture(ui: &mut Ui, picture: &Picture) {
    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
    let round = CornerRadius::from(theme::RADIUS);
    ui.painter().rect_filled(rect, round, theme::FILL);
    match picture {
        Picture::Icon(icon) => paint_icon(ui.painter(), rect, *icon, theme::TEXT),
        Picture::Image(image) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let color = eframe::egui::Color32::WHITE;
            ui.painter().image(image.id(), rect.shrink(6.0), uv, color);
        }
        Picture::Letter(letter) => {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                letter,
                theme::semibold(16.0),
                theme::MUTED,
            );
        }
    }
}

fn calls(ui: &mut Ui, view: &View, action: &mut Option<Action>) {
    let text = format!(
        "Discord나 카카오톡이 마이크를 쓰는 동안 고른 프로그램을 {:.0}%로 줄이고, 통화가 끝나면 되돌립니다.",
        DURING_CALLS * 100.0
    );
    heading(ui, "통화할 때 줄이기", &text, |_| {});
    if view.quiet.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (program, name, on) in &view.quiet {
            let label = format!("통화할 때 {name} 줄이기");
            if chip(ui, name, *on, &label).clicked() {
                *action = Some(Action::Quiet(program.clone(), !on));
            }
        }
    });
}
