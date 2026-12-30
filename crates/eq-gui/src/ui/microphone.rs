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
    Credits,
}

/// What the page shows apart from the settings.
pub struct View {
    /// A banner above the page explains why it does not work yet.
    pub notice: bool,
    /// Applications are using the microphone.
    pub in_use: bool,
    pub lock: LockState,
    /// Name of the microphone, if it is connected.
    pub device: Option<String>,
    /// Levels before and after processing, 0 to 1.
    pub input: f32,
    pub output: f32,
    pub test: TestState,
    pub autostart: bool,
}

impl View {
    fn has_device(&self) -> bool {
        self.device.is_some()
    }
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
                only_me(ui, mic, view, &mut action);
                test(ui, mic, view, &mut action);
                let credits = RichText::new("오픈 소스 정보")
                    .color(theme::MUTED)
                    .size(12.0);
                if ui.link(credits).clicked() {
                    action = Some(Action::Credits);
                }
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

/// Headline and explanation of what is going on, only promising what is true.
fn summary(mic: &Microphone, view: &View) -> (&'static str, String) {
    let only_me = mic.voice.lock && mic.voice.print.is_some();
    let Some(device) = view.device.as_ref().filter(|_| mic.enabled) else {
        return if mic.enabled {
            (
                "마이크가 연결되어 있지 않습니다",
                "다시 연결하면 자동으로 이어집니다.".into(),
            )
        } else {
            (
                "꺼져 있습니다",
                "켜면 Discord와 게임에 전달되는 마이크 소음을 지웁니다.".into(),
            )
        };
    };
    if view.notice {
        return ("아직 적용되지 않습니다", "위의 안내를 따라 주세요.".into());
    }
    if !view.in_use {
        return (
            "설정되어 있습니다",
            format!(
                "Discord에서 말하면 여기에 막대가 나타납니다. 나타나지 않으면 Discord의 입력 장치가 {device}인지 확인하고, 그래도 안 되면 PC를 재부팅하세요."
            ),
        );
    }
    match (only_me, view.lock) {
        (true, LockState::Closed) => (
            "다른 사람 목소리를 막는 중입니다",
            "내가 말하면 다시 전달합니다.".into(),
        ),
        (true, _) => (
            "내 목소리만 전달하는 중입니다",
            "이 앱을 닫으면 원래 마이크 소리로 돌아갑니다. 최소화해 두세요.".into(),
        ),
        (false, _) if mic.voice.suppression == 0.0 => (
            "소리를 그대로 전달하는 중입니다",
            "소음 제거가 0%입니다. 아래에서 강도를 올리세요.".into(),
        ),
        (false, _) => (
            "소음을 지우는 중입니다",
            "다른 사람 목소리도 막으려면 아래에서 내 목소리를 등록하세요.".into(),
        ),
    }
}

fn status(ui: &mut Ui, mic: &mut Microphone, view: &View, action: &mut Option<Action>) {
    let (title, text) = summary(mic, view);
    card(ui, |ui| {
        heading(ui, title, &text, |ui| {
            if !mic.enabled && button(ui, "켜기", Emphasis::Primary, true).clicked() {
                mic.enabled = true;
            }
        });
        if mic.enabled && view.in_use {
            meter(ui, "마이크", view.input, false);
            meter(ui, "상대방에게", view.output, true);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut on = view.autostart;
                if switch(ui, &mut on, "PC를 켤 때 자동으로 시작 사용").changed() {
                    *action = Some(Action::Autostart(on));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let text = "PC를 켤 때 자동으로 시작 (꺼 두면 재부팅 후 소음 제거가 멈춥니다)";
                    ui.label(RichText::new(text).color(theme::MUTED).size(13.0));
                });
            });
        });
    });
}

fn meter(ui: &mut Ui, name: &str, level: f32, accent: bool) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(68.0, 20.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(68.0);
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
            "키보드, 마우스, 선풍기, 울림을 지웁니다. Discord의 소음 제거는 꺼 두세요.",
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

fn only_me(ui: &mut Ui, mic: &mut Microphone, view: &View, action: &mut Option<Action>) {
    card(ui, |ui| {
        let enrolled = mic.voice.print.is_some();
        let text = if enrolled {
            "내가 말하지 않을 때 다른 사람 소리를 막습니다. 동시에 말하거나 목소리가 비슷하면 들릴 수 있습니다."
        } else {
            "옆 사람 목소리를 막습니다. 먼저 내 목소리를 한 번 들려주세요."
        };
        heading(ui, "다른 사람 목소리 막기", text, |ui| {
            if enrolled {
                switch(ui, &mut mic.voice.lock, "다른 사람 목소리 막기 사용");
                if button(ui, "다시 등록", Emphasis::Normal, view.has_device()).clicked() {
                    *action = Some(Action::Enroll);
                }
                if button(ui, "등록 삭제", Emphasis::Normal, true).clicked() {
                    mic.voice.print = None;
                    mic.voice.lock = false;
                }
            } else {
                // One main button at a time: switching it on comes first.
                let emphasis = if mic.enabled {
                    Emphasis::Primary
                } else {
                    Emphasis::Normal
                };
                if button(ui, "내 목소리 등록", emphasis, view.has_device()).clicked() {
                    *action = Some(Action::Enroll);
                }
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

fn test(ui: &mut Ui, mic: &Microphone, view: &View, action: &mut Option<Action>) {
    card(ui, |ui| {
        let text = match view.test {
            TestState::Empty => format!("{TEST_SECONDS}초 동안 녹음해 처리 전후를 비교합니다."),
            TestState::Recording(_) => "평소처럼 말하면서 키보드도 눌러 보세요.".into(),
            TestState::Processing => "처리하는 중입니다.".into(),
            TestState::Ready(_) if !mic.enabled => {
                "지금은 꺼져 있어 상대방에게는 처리 전 소리가 들립니다.".into()
            }
            TestState::Ready(_) => "위의 설정을 바꾸고 다시 들어 볼 수 있습니다.".into(),
        };
        heading(ui, "직접 들어 보기", &text, |ui| match view.test {
            TestState::Empty => {
                if labelled_icon_button(
                    ui,
                    Icon::Mic,
                    "녹음 시작",
                    Emphasis::Normal,
                    view.has_device(),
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
                if button(ui, "다시 녹음", Emphasis::Normal, view.has_device()).clicked() {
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
