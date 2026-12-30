//! The page for voice isolation.

use eframe::egui::{Align, Layout, RichText, Ui, vec2};
use eq_voice::{LockState, Tone};

use super::page::{
    caption, cell, column, findings, group, heading, note, separator, state, switch_row,
};
use super::widgets::{
    Emphasis, Icon, button, labelled_icon_button, progress, segmented, slider, spinner, switch,
};
use crate::finding::{Finding, Remedy};
use crate::theme;
use crate::voice::{Heard, Microphone, TEST_SECONDS, TestState};

pub enum Action {
    Enroll,
    Record,
    Stop,
    Play(Heard),
    Autostart(bool),
    Remedy(Remedy),
}

/// What the page shows apart from the settings.
pub struct View<'a> {
    /// Why it does not work yet, and what helps.
    pub notice: Option<(&'a str, Remedy)>,
    /// Applications are using the microphone.
    pub in_use: bool,
    pub lock: LockState,
    /// Name of the microphone, if it is connected.
    pub device: Option<String>,
    /// Levels before and after processing, 0 to 1.
    pub input: f32,
    pub output: f32,
    pub test: TestState,
    /// What the last recording says about the microphone.
    pub findings: Vec<Finding>,
    pub autostart: bool,
}

impl View<'_> {
    fn has_device(&self) -> bool {
        self.device.is_some()
    }
}

pub fn show(ui: &mut Ui, mic: &mut Microphone, view: &View) -> Option<Action> {
    let mut action = None;
    column(
        ui,
        "마이크",
        |_| {},
        |ui| {
            if let Some((text, remedy)) = view.notice {
                let clicked = group(ui, "notice", |ui| {
                    cell(ui, |ui| state(ui, false, text, Some(remedy.label())))
                });
                if clicked {
                    action = Some(Action::Remedy(remedy));
                }
            }
            group(ui, "status", |ui| status(ui, mic, view, &mut action));
            group(ui, "test", |ui| test(ui, mic, view, &mut action));
            caption(ui, "막을 소리");
            group(ui, "noise", |ui| {
                cell(ui, |ui| suppression(ui, mic));
                separator(ui, 0.0);
                cell(ui, |ui| only_me(ui, mic, view, &mut action));
            });
            caption(ui, "내 목소리");
            group(ui, "voice", |ui| {
                cell(ui, |ui| tone(ui, mic));
                separator(ui, 0.0);
                switch_row(
                    ui,
                    &mut mic.voice.leveling,
                    "음량 자동 맞춤",
                    "작게 말해도 크게 말해도 비슷한 음량으로 전달합니다. Discord의 자동 증폭 조정은 꺼 두세요.",
                );
            });
        },
    );
    action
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
    if view.notice.is_some() {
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
        (true, LockState::Starting) => (
            "등록한 목소리를 불러오는 중입니다",
            "잠시 뒤부터 다른 사람 목소리를 막습니다.".into(),
        ),
        (true, _) => (
            "내 목소리만 전달하는 중입니다",
            "이 앱을 종료하면 원래 마이크 소리로 돌아갑니다.".into(),
        ),
        (false, _)
            if mic.voice.suppression == 0.0
                && (mic.voice.leveling || mic.voice.tone != Tone::Off) =>
        {
            (
                "목소리를 다듬어 전달하는 중입니다",
                "소음 제거는 0%라서 소음은 남습니다.".into(),
            )
        }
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
    cell(ui, |ui| {
        heading(ui, title, &text, |ui| {
            if !mic.enabled && button(ui, "켜기", Emphasis::Primary, true).clicked() {
                mic.enabled = true;
            }
        });
        if mic.enabled && view.in_use {
            ui.add_space(2.0);
            meter(ui, "마이크", view.input, false);
            meter(ui, "상대방에게", view.output, true);
        }
    });
    if mic.enabled && !view.autostart {
        separator(ui, 0.0);
        cell(ui, |ui| {
            let size = vec2(ui.available_width(), theme::CONTROL_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "자동 시작 켜기", Emphasis::Normal, true).clicked() {
                    *action = Some(Action::Autostart(true));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    note(ui, "PC를 다시 켜면 이 앱도 켜야 소음 제거가 이어집니다.");
                });
            });
        });
    }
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
}

fn only_me(ui: &mut Ui, mic: &mut Microphone, view: &View, action: &mut Option<Action>) {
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
}

fn tone(ui: &mut Ui, mic: &mut Microphone) {
    let text = match mic.voice.tone {
        Tone::Off => "마이크의 소리를 그대로 둡니다.",
        Tone::Auto => "목소리를 들으면서 먹먹하거나 얇은 소리를 서서히 고칩니다.",
        Tone::Clear => "저음을 줄이고 발음이 잘 들리게 합니다.",
        Tone::Warm => "저음을 살리고 날카로운 소리를 줄입니다.",
    };
    heading(ui, "음색 보정", text, |ui| {
        let tones = [
            (Tone::Off, "끄기"),
            (Tone::Auto, "자동"),
            (Tone::Clear, "또렷하게"),
            (Tone::Warm, "부드럽게"),
        ];
        segmented(ui, &mut mic.voice.tone, &tones);
    });
}

fn test(ui: &mut Ui, mic: &Microphone, view: &View, action: &mut Option<Action>) {
    cell(ui, |ui| {
        let text = match view.test {
            TestState::Empty => format!(
                "{TEST_SECONDS}초 동안 녹음해 음량과 소음을 판정하고, 상대방이 듣는 소리를 들려줍니다."
            ),
            TestState::Recording(_) => "평소처럼 말하면서 키보드도 눌러 보세요.".into(),
            TestState::Processing => "처리하는 중입니다.".into(),
            TestState::Ready(_) if !mic.enabled => {
                "지금은 꺼져 있어 상대방에게는 처리 전 소리가 들립니다.".into()
            }
            TestState::Ready(_) => "아래의 설정을 바꾸고 다시 들어 볼 수 있습니다.".into(),
        };
        heading(ui, "마이크 상태 확인", &text, |ui| match view.test {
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
            TestState::Processing => spinner(ui),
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
    if let TestState::Ready(_) = view.test
        && let Some(remedy) = findings(ui, &view.findings)
    {
        *action = Some(Action::Remedy(remedy));
    }
}
