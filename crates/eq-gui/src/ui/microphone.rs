//! The page for voice isolation.

use eframe::egui::{
    Align, Frame, Label, Layout, Margin, Rect, RichText, ScrollArea, Ui, UiBuilder, pos2, vec2,
};
use eq_voice::LockState;

use super::widgets::{Emphasis, Icon, button, labelled_icon_button, progress, slider, switch};
use crate::theme;
use crate::voice::{Heard, Microphone, TEST_SECONDS, TestState};

const WIDTH: f32 = 720.0;

pub enum Action {
    Enroll,
    Record,
    Stop,
    Play(Heard),
    Autostart(bool),
}

/// What the page shows apart from the settings.
pub struct View {
    /// The audio engine runs the microphone through this app.
    pub attached: bool,
    /// Applications are using the microphone.
    pub in_use: bool,
    pub lock: LockState,
    pub has_device: bool,
    /// Levels before and after processing, 0 to 1.
    pub input: f32,
    pub output: f32,
    pub test: TestState,
    pub autostart: bool,
}

pub fn show(ui: &mut Ui, mic: &mut Microphone, view: &View) -> Option<Action> {
    let mut action = None;
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            let width = area.width().min(WIDTH);
            let left = area.center().x - width / 2.0;
            let column = Rect::from_min_size(pos2(left, area.top()), vec2(width, area.height()));
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                status(ui, mic, view, &mut action);
                suppression(ui, mic);
                only_me(ui, mic, &mut action);
                test(ui, view, &mut action);
            });
        });
    action
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(theme::CARD_RADIUS)
        .inner_margin(Margin::symmetric(20, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            // Rows of text are as high as the text.
            ui.spacing_mut().interact_size.y = 0.0;
            add(ui);
        });
}

/// Title and explanation with controls on the right.
fn heading(ui: &mut Ui, title: &str, text: &str, controls: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.set_min_height(44.0);
            controls(ui);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(title).font(theme::semibold(15.0)));
                ui.add(Label::new(RichText::new(text).color(theme::MUTED).size(13.0)).wrap());
            });
        });
    });
}

fn status(ui: &mut Ui, mic: &Microphone, view: &View, action: &mut Option<Action>) {
    let (title, text) = if !mic.enabled {
        (
            "꺼져 있습니다",
            "오른쪽 위 스위치를 켜면 Discord와 게임에 내 목소리만 전달합니다.",
        )
    } else if !view.has_device || !view.attached {
        (
            "아직 적용되지 않습니다",
            "위의 안내에 따라 한 번만 설정하면 됩니다.",
        )
    } else if view.in_use && view.lock == LockState::Closed {
        (
            "다른 사람 목소리를 막는 중입니다",
            "내가 말하면 다시 전달합니다.",
        )
    } else if view.in_use {
        (
            "내 목소리만 전달하는 중입니다",
            "이 앱을 닫으면 원래 마이크 소리로 돌아갑니다. 최소화해 두세요.",
        )
    } else {
        (
            "준비되었습니다",
            "Discord나 게임이 마이크를 쓰기 시작하면 자동으로 적용됩니다.",
        )
    };
    card(ui, |ui| {
        heading(ui, title, text, |_| {});
        let active = mic.enabled && view.in_use;
        meter(ui, "마이크", if active { view.input } else { 0.0 }, false);
        meter(ui, "전달", if active { view.output } else { 0.0 }, true);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let label = "PC를 켤 때 자동으로 시작";
            ui.label(RichText::new(label).color(theme::MUTED).size(13.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut on = view.autostart;
                if switch(ui, &mut on, "PC를 켤 때 자동으로 시작 사용").changed() {
                    *action = Some(Action::Autostart(on));
                }
            });
        });
    });
}

fn meter(ui: &mut Ui, name: &str, level: f32, accent: bool) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(48.0, 20.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(48.0);
                ui.label(RichText::new(name).color(theme::MUTED).size(13.0));
            },
        );
        let color = if accent { theme::ACCENT } else { theme::FAINT };
        progress(ui, level, color);
    });
}

/// A slider with a word at each end.
fn range(ui: &mut Ui, value: &mut f32, label: &str, ends: [&str; 2], on: bool) {
    let small = |text: &str| RichText::new(text).color(theme::MUTED).size(12.0);
    slider(ui, value, label, on);
    ui.horizontal(|ui| {
        ui.label(small(ends[0]));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(small(ends[1]));
        });
    });
}

fn suppression(ui: &mut Ui, mic: &mut Microphone) {
    card(ui, |ui| {
        let percent = format!("{:.0}%", mic.voice.suppression * 100.0);
        heading(
            ui,
            "소음 제거",
            "키보드, 마우스, 선풍기, 울림을 지웁니다.",
            |ui| {
                ui.label(RichText::new(percent).font(theme::semibold(15.0)));
            },
        );
        range(
            ui,
            &mut mic.voice.suppression,
            "소음 제거 강도",
            ["원래 소리 그대로", "최대한 조용하게"],
            mic.enabled,
        );
    });
}

fn only_me(ui: &mut Ui, mic: &mut Microphone, action: &mut Option<Action>) {
    card(ui, |ui| {
        let enrolled = mic.voice.print.is_some();
        let text = if enrolled {
            "내 목소리가 등록되어 있습니다. 다른 사람이 말하면 소리를 막습니다."
        } else {
            "옆 사람 목소리를 막습니다. 먼저 내 목소리를 한 번 들려주세요."
        };
        heading(ui, "다른 사람 목소리 막기", text, |ui| {
            if enrolled {
                switch(ui, &mut mic.voice.lock, "다른 사람 목소리 막기 사용");
                if button(ui, "다시 등록", Emphasis::Normal, true).clicked() {
                    *action = Some(Action::Enroll);
                }
            } else if button(ui, "내 목소리 등록", Emphasis::Primary, true).clicked() {
                *action = Some(Action::Enroll);
            }
        });
        if enrolled && mic.voice.lock {
            range(
                ui,
                &mut mic.voice.strictness,
                "구분 기준",
                ["내 목소리가 끊기지 않게", "다른 사람을 확실히 막기"],
                mic.enabled,
            );
        }
    });
}

fn test(ui: &mut Ui, view: &View, action: &mut Option<Action>) {
    card(ui, |ui| {
        let text = match view.test {
            TestState::Empty => format!("{TEST_SECONDS}초 동안 녹음해 처리 전후를 비교합니다."),
            TestState::Recording(_) => "평소처럼 말하면서 키보드도 눌러 보세요.".into(),
            TestState::Processing => "처리하는 중입니다.".into(),
            TestState::Ready(_) => "위의 설정을 바꾸고 다시 들어 볼 수 있습니다.".into(),
        };
        heading(ui, "직접 들어 보기", &text, |ui| match view.test {
            TestState::Empty => {
                if labelled_icon_button(
                    ui,
                    Icon::Mic,
                    "녹음 시작",
                    Emphasis::Normal,
                    view.has_device,
                )
                .clicked()
                {
                    *action = Some(Action::Record);
                }
            }
            TestState::Recording(_) => {
                if labelled_icon_button(ui, Icon::Stop, "취소", Emphasis::Normal, true).clicked()
                {
                    *action = Some(Action::Stop);
                }
            }
            TestState::Processing => {
                ui.spinner();
            }
            TestState::Ready(playing) => {
                if button(ui, "다시 녹음", Emphasis::Normal, view.has_device).clicked() {
                    *action = Some(Action::Record);
                }
                for (heard, name) in [(Heard::Processed, "처리 후"), (Heard::Original, "처리 전")]
                {
                    let active = playing == Some(heard);
                    let icon = if active { Icon::Stop } else { Icon::Play };
                    if labelled_icon_button(ui, icon, name, Emphasis::Normal, true).clicked() {
                        *action = Some(if active {
                            Action::Stop
                        } else {
                            Action::Play(heard)
                        });
                    }
                }
            }
        });
        if let TestState::Recording(done) = view.test {
            progress(ui, done, theme::ACCENT);
        }
    });
}
