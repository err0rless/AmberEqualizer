//! The page for voice isolation.

use eframe::egui::{Align, Color32, Frame, Layout, Margin, RichText, Ui, pos2, vec2};
use eq_audio::{HotKey, KeyStatus, Shortcut};
use eq_core::tr;
use eq_voice::{LockState, Tone};

use super::motion::{self, Spring};
use super::page::{
    caption, cell, column, filled_group, findings, group, heading, note, separator, state,
    switch_row,
};
use super::shortcuts::{self, key_picker};
use super::widgets::{
    Emphasis, Icon, button, labelled_icon_button, paint_sized_icon, progress, segmented, slider,
    spinner, switch,
};
use crate::finding::{Finding, Remedy};
use crate::sounds::MuteSound;
use crate::theme;
use crate::voice::{Heard, Microphone, TEST_SECONDS, TestState};

pub enum Action {
    Enroll,
    /// Mute the microphone or stop that.
    Mute,
    Record,
    Stop,
    Play(Heard),
    /// For muting.
    Key(Option<HotKey>),
    /// Play the sounds of a choice, one after the other.
    TrySounds(MuteSound),
    /// Something with the sound for muting (0) or for the end of it (1).
    PlaySound(usize),
    RecordSound(usize),
    PickSound(usize),
    /// Use what has been recorded.
    FinishSound,
    StopSound,
    Autostart(bool),
    Remedy(Remedy),
}

/// What the page shows apart from the settings.
pub struct View<'a> {
    /// Why it does not work yet, and what helps.
    pub notice: Option<(&'a str, Remedy)>,
    /// Applications are using the microphone.
    pub in_use: bool,
    pub key_status: &'a KeyStatus,
    /// Of all shortcuts.
    pub keys: [Option<HotKey>; 4],
    /// Which of the two sounds for muting the user has made.
    pub own_sounds: [bool; 2],
    /// The one that is being recorded, with the finished part.
    pub recording: Option<(usize, f32)>,
    /// The one that is playing.
    pub playing: Option<usize>,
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

    fn is_key_taken(&self) -> bool {
        self.key_status.taken.contains(&Shortcut::Mute)
    }
}

pub fn show(ui: &mut Ui, mic: &mut Microphone, view: &View) -> Option<Action> {
    let mut action = None;
    column(
        ui,
        tr("마이크", "Microphone"),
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
            let is_muted = view.key_status.is_muted;
            let red = motion::on(ui.ctx(), ui.id().with("red"), is_muted, Spring::SMOOTH);
            let fill = theme::CARD.lerp_to_gamma(theme::ALARM, 0.26 * red.clamp(0.0, 1.0));
            filled_group(ui, "status", fill, |ui| status(ui, mic, view, &mut action));
            group(ui, "test", |ui| test(ui, mic, view, &mut action));
            caption(ui, tr("막을 소리", "What to block"));
            group(ui, "noise", |ui| {
                cell(ui, |ui| suppression(ui, mic));
                separator(ui, 0.0);
                cell(ui, |ui| quality(ui, mic));
                separator(ui, 0.0);
                cell(ui, |ui| only_me(ui, mic, view, &mut action));
            });
            caption(ui, tr("내 목소리", "My voice"));
            group(ui, "voice", |ui| {
                cell(ui, |ui| tone(ui, mic));
                separator(ui, 0.0);
                switch_row(
                    ui,
                    &mut mic.voice.leveling,
                    tr("음량 자동 맞춤", "Even out my volume"),
                    tr(
                        "작게 말해도 크게 말해도 비슷한 음량으로 전달합니다. Discord의 '자동 증폭 조정'은 꺼 두세요.",
                        "Sends your voice at a similar volume whether you speak softly or loudly. Turn off Automatic Gain Control in Discord.",
                    ),
                );
            });
            caption(ui, tr("음소거", "Mute"));
            group(ui, "mute", |ui| mute(ui, mic, view, &mut action));
        },
    );
    action
}

fn mute(ui: &mut Ui, mic: &mut Microphone, view: &View, action: &mut Option<Action>) {
    cell(ui, |ui| {
        let text = tr(
            "모든 앱에서 마이크를 끕니다. 이 앱을 종료해도 그대로 유지됩니다.",
            "Turns your microphone off in all apps. It stays off after you quit this app.",
        );
        heading(
            ui,
            tr("마이크 음소거", "Mute the microphone"),
            text,
            |ui| {
                // While it is muted, the button is at the top.
                if view.key_status.is_muted {
                    ui.label(RichText::new(tr("음소거됨", "Muted")).font(theme::semibold(15.0)));
                } else if button(
                    ui,
                    tr("음소거", "Mute"),
                    Emphasis::Normal,
                    view.has_device(),
                )
                .clicked()
                {
                    *action = Some(Action::Mute);
                }
            },
        );
    });
    separator(ui, 0.0);
    cell(ui, |ui| {
        let title = tr("음소거 단축키", "Mute key");
        let text = if view.is_key_taken() {
            shortcuts::taken()
        } else {
            tr(
                "게임 중에도 한 번 누르면 꺼지고, 다시 누르면 켜집니다.",
                "Press it once to mute and again to unmute, even in a game.",
            )
        };
        heading(ui, title, text, |ui| {
            if let Some(key) = key_picker(ui, title, Shortcut::Mute, &view.keys) {
                *action = Some(Action::Key(key));
            }
        });
    });
    if mic.mute_key.is_some() {
        separator(ui, 0.0);
        cell(ui, |ui| mute_sound(ui, mic, action));
        match mic.mute_signal {
            MuteSound::Off => {}
            MuteSound::Own => {
                for which in [0, 1] {
                    separator(ui, 0.0);
                    cell(ui, |ui| own_sound(ui, view, which, action));
                }
            }
            _ => {
                separator(ui, 0.0);
                cell(ui, |ui| {
                    let title = tr("들어 보기", "Listen");
                    let text = tr("나만 들립니다.", "Only you hear them.");
                    heading(ui, title, text, |ui| {
                        // From right to left.
                        for which in [1, 0] {
                            play_button(ui, view, which, moment(which), action);
                        }
                    });
                });
            }
        }
    }
}

/// When a sound is heard.
fn moment(which: usize) -> &'static str {
    [tr("꺼질 때", "Muted"), tr("켜질 때", "Unmuted")][which]
}

fn mute_sound(ui: &mut Ui, mic: &mut Microphone, action: &mut Option<Action>) {
    let text = tr(
        "단축키를 누르면 나만 들리는 짧은 소리로 알려 줍니다.",
        "A short sound that only you hear tells you what the key did.",
    );
    let title = tr("음소거 확인음", "Sound for the mute key");
    heading(ui, title, text, |ui| {
        let sounds = [
            (MuteSound::Off, tr("끄기", "Off")),
            (MuteSound::Bell, tr("종소리", "Bell")),
            (MuteSound::Marimba, tr("마림바", "Marimba")),
            (MuteSound::Beep, tr("신호음", "Beep")),
            (MuteSound::Own, tr("내 소리", "My own")),
        ];
        let before = mic.mute_signal;
        segmented(ui, &mut mic.mute_signal, &sounds);
        if mic.mute_signal != before {
            *action = Some(Action::TrySounds(mic.mute_signal));
        }
    });
}

fn play_button(ui: &mut Ui, view: &View, which: usize, name: &str, action: &mut Option<Action>) {
    let is_playing = view.playing == Some(which);
    let icon = if is_playing { Icon::Stop } else { Icon::Play };
    if labelled_icon_button(ui, icon, name, Emphasis::Normal, true).clicked() {
        *action = Some(if is_playing {
            Action::StopSound
        } else {
            Action::PlaySound(which)
        });
    }
}

/// Lets the user record one of the two sounds or take it from a file.
fn own_sound(ui: &mut Ui, view: &View, which: usize, action: &mut Option<Action>) {
    let title = [
        tr("꺼질 때 나는 소리", "Sound when muted"),
        tr("켜질 때 나는 소리", "Sound when unmuted"),
    ][which];
    let recording = view.recording.filter(|(i, _)| *i == which);
    let text = if recording.is_some() {
        tr(
            "소리를 내세요. 앞뒤의 조용한 부분은 잘라 냅니다.",
            "Make your sound. Silence before and after it is cut off.",
        )
    } else if view.own_sounds[which] {
        tr("직접 정한 소리가 납니다.", "Plays your own sound.")
    } else {
        tr(
            "아직 정하지 않아 '종소리'가 납니다. 2.5초까지 쓸 수 있습니다.",
            "Plays 'Bell' until you add one. Up to 2.5 seconds.",
        )
    };
    heading(ui, title, text, |ui| {
        if recording.is_some() {
            if button(ui, tr("완료", "Done"), Emphasis::Primary, true).clicked() {
                *action = Some(Action::FinishSound);
            }
            if button(ui, tr("취소", "Cancel"), Emphasis::Normal, true).clicked() {
                *action = Some(Action::StopSound);
            }
            return;
        }
        let from_file = tr("파일", "File");
        if labelled_icon_button(ui, Icon::Import, from_file, Emphasis::Normal, true).clicked() {
            *action = Some(Action::PickSound(which));
        }
        let record = tr("녹음", "Record");
        let can_record = view.has_device();
        if labelled_icon_button(ui, Icon::Mic, record, Emphasis::Normal, can_record).clicked() {
            *action = Some(Action::RecordSound(which));
        }
        play_button(ui, view, which, tr("듣기", "Play"), action);
    });
    if let Some((_, done)) = recording {
        progress(ui, done, theme::ACCENT);
    }
}

/// Headline and explanation of what is going on, only promising what is true.
fn summary(mic: &Microphone, view: &View) -> (&'static str, String) {
    if view.key_status.is_muted {
        let text = match mic.mute_key.filter(|_| !view.is_key_taken()) {
            Some(key) => tr!(
                "아무에게도 들리지 않습니다. {} 키를 눌러도 다시 켜집니다.",
                "Nobody hears you. The {} key unmutes it too.",
                key.name()
            ),
            None => tr("아무에게도 들리지 않습니다.", "Nobody hears you.").into(),
        };
        return (tr("음소거되어 있습니다", "Your microphone is muted"), text);
    }
    let only_me = mic.voice.lock && mic.voice.print.is_some();
    let Some(device) = view.device.as_ref().filter(|_| mic.enabled) else {
        return if mic.enabled {
            (
                tr(
                    "마이크가 연결되어 있지 않습니다",
                    "No microphone is connected",
                ),
                tr(
                    "다시 연결하면 자동으로 이어집니다.",
                    "It continues by itself once you reconnect it.",
                )
                .into(),
            )
        } else {
            (
                tr("꺼져 있습니다", "Off"),
                tr(
                    "켜면 Discord와 게임에 전달되는 마이크 소음을 지웁니다.",
                    "Turn on to remove the noise that Discord and games pick up.",
                )
                .into(),
            )
        };
    };
    if view.notice.is_some() {
        return (
            tr("아직 적용되지 않았습니다", "Not working yet"),
            tr("위의 안내를 따라 주세요.", "Follow the steps above.").into(),
        );
    }
    if !view.in_use {
        return (
            tr("설정되어 있습니다", "Ready"),
            tr!(
                "Discord에서 말하면 여기에 막대가 나타납니다. 나타나지 않으면 Discord의 입력 장치가 {device}인지 확인하고, 그래도 안 되면 PC를 재부팅하세요.",
                "Speak in Discord and a bar appears here. If it doesn't, make sure that {device} is the input device in Discord. If that doesn't help, restart your PC."
            ),
        );
    }
    match (only_me, view.lock) {
        (true, LockState::Closed) => (
            tr(
                "다른 사람의 목소리를 막고 있습니다",
                "Blocking other voices",
            ),
            tr(
                "내가 말하면 다시 전달합니다.",
                "Speak and you are heard again.",
            )
            .into(),
        ),
        (true, LockState::Starting) => (
            tr("등록한 목소리를 불러오고 있습니다", "Loading your voice"),
            tr(
                "잠시 뒤부터 다른 사람의 목소리를 막습니다.",
                "Other voices will be blocked in a moment.",
            )
            .into(),
        ),
        (true, _) => (
            tr("내 목소리만 전달하고 있습니다", "Sending only your voice"),
            tr(
                "앱을 종료하면 원래 마이크 소리로 돌아갑니다.",
                "After quitting the app, your microphone sounds as before.",
            )
            .into(),
        ),
        (false, _)
            if mic.voice.suppression == 0.0
                && (mic.voice.leveling || mic.voice.tone != Tone::Off) =>
        {
            (
                tr("목소리를 다듬어 전달하고 있습니다", "Improving your voice"),
                tr(
                    "소음 제거가 0%라서 소음은 그대로 남습니다.",
                    "Noise removal is at 0%, so the noise remains.",
                )
                .into(),
            )
        }
        (false, _) if mic.voice.suppression == 0.0 => (
            tr(
                "소리를 그대로 전달하고 있습니다",
                "Sending the sound as it is",
            ),
            tr(
                "소음 제거가 0%입니다. 아래에서 강도를 올리세요.",
                "Noise removal is at 0%. Raise it below.",
            )
            .into(),
        ),
        (false, _) => (
            tr("소음을 지우고 있습니다", "Removing noise"),
            tr(
                "다른 사람의 목소리도 막으려면 아래에서 내 목소리를 등록하세요.",
                "To block other voices too, enroll your voice below.",
            )
            .into(),
        ),
    }
}

/// Nobody hears the user, whatever else is set.
fn muted(ui: &mut Ui, (title, text): (&str, &str), action: &mut Option<Action>) {
    const ICON: f32 = 40.0;
    cell(ui, |ui| {
        let left = ui.cursor().min;
        let margin = Margin {
            left: ICON as i8 + 14,
            ..Margin::ZERO
        };
        let row = Frame::NONE.inner_margin(margin).show(ui, |ui| {
            heading(ui, title, text, |ui| {
                let name = tr("음소거 해제", "Unmute");
                if button(ui, name, Emphasis::Bright, true).clicked() {
                    *action = Some(Action::Mute);
                }
            });
        });
        let center = pos2(left.x + ICON / 2.0, row.response.rect.center().y);
        let painter = ui.painter();
        painter.circle_filled(center, ICON / 2.0, theme::ALARM);
        paint_sized_icon(painter, center, 20.0, Icon::MicMuted, Color32::WHITE);
    });
}

fn status(ui: &mut Ui, mic: &mut Microphone, view: &View, action: &mut Option<Action>) {
    let (title, text) = summary(mic, view);
    if view.key_status.is_muted {
        return muted(ui, (title, &text), action);
    }
    cell(ui, |ui| {
        heading(ui, title, &text, |ui| {
            if !mic.enabled && button(ui, tr("켜기", "Turn on"), Emphasis::Primary, true).clicked()
            {
                mic.enabled = true;
            }
        });
        if mic.enabled && view.in_use {
            ui.add_space(2.0);
            meter(ui, tr("마이크", "Microphone"), view.input, false);
            meter(ui, tr("상대방에게", "Others hear"), view.output, true);
        }
    });
    if mic.enabled && !view.autostart {
        separator(ui, 0.0);
        cell(ui, |ui| {
            let size = vec2(ui.available_width(), theme::CONTROL_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                if button(
                    ui,
                    tr("자동 시작 켜기", "Start with Windows"),
                    Emphasis::Normal,
                    true,
                )
                .clicked()
                {
                    *action = Some(Action::Autostart(true));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    note(
                        ui,
                        tr(
                            "PC를 다시 켰을 때도 소음을 지우려면 이 앱이 켜져 있어야 합니다.",
                            "After a restart, noise is only removed once this app is running.",
                        ),
                    );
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
        tr("소음 제거", "Noise removal"),
        tr(
            "키보드, 마우스, 선풍기 소리와 울림을 지웁니다. Discord의 소음 제거는 꺼 두세요.",
            "Removes keyboard, mouse and fan noise, and echo. Turn off noise suppression in Discord.",
        ),
        |ui| {
            ui.label(RichText::new(percent).font(theme::semibold(15.0)));
        },
    );
    range(
        ui,
        &mut mic.voice.suppression,
        tr("소음 제거 강도", "Strength of noise removal"),
        [
            tr("원래 소리 그대로", "Original sound"),
            tr("최대한 조용하게", "As quiet as possible"),
        ],
        mic.enabled,
    );
}

fn quality(ui: &mut Ui, mic: &mut Microphone) {
    let text = if mic.voice.light {
        tr(
            "CPU를 적게 씁니다. 대부분은 차이를 느끼기 어렵습니다.",
            "Uses little CPU. The difference is hard to hear in most cases.",
        )
    } else {
        tr(
            "목소리를 조금 더 온전하게 남깁니다. 소음 제거에 CPU를 약 3배 씁니다.",
            "Keeps slightly more of your voice. Noise removal takes about three times the CPU.",
        )
    };
    heading(ui, tr("처리 방식", "Processing"), text, |ui| {
        let ways = [
            (true, tr("가볍게", "Light")),
            (false, tr("품질 우선", "Best quality")),
        ];
        segmented(ui, &mut mic.voice.light, &ways);
    });
}

fn only_me(ui: &mut Ui, mic: &mut Microphone, view: &View, action: &mut Option<Action>) {
    let enrolled = mic.voice.print.is_some();
    let text = if enrolled {
        tr(
            "내가 말하지 않을 때 다른 사람의 목소리를 막습니다. 동시에 말하거나 목소리가 비슷하면 들릴 수 있습니다.",
            "Blocks other people while you are silent. They may be heard if you talk at the same time or sound alike.",
        )
    } else {
        tr(
            "주변 사람의 목소리를 막습니다. 먼저 내 목소리를 등록하세요.",
            "Blocks people near you. Enroll your voice first.",
        )
    };
    heading(
        ui,
        tr("다른 사람 목소리 막기", "Block other voices"),
        text,
        |ui| {
            if enrolled {
                switch(
                    ui,
                    &mut mic.voice.lock,
                    tr("다른 사람 목소리 막기 사용", "Use: Block other voices"),
                );
                if button(
                    ui,
                    tr("다시 등록", "Enroll again"),
                    Emphasis::Normal,
                    view.has_device(),
                )
                .clicked()
                {
                    *action = Some(Action::Enroll);
                }
                if button(ui, tr("등록 삭제", "Delete voice"), Emphasis::Normal, true).clicked()
                {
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
                if button(
                    ui,
                    tr("내 목소리 등록", "Enroll my voice"),
                    emphasis,
                    view.has_device(),
                )
                .clicked()
                {
                    *action = Some(Action::Enroll);
                }
            }
        },
    );
    if enrolled && mic.voice.lock {
        range(
            ui,
            &mut mic.voice.strictness,
            tr("구분 기준", "How strictly to tell voices apart"),
            [
                tr("내 목소리가 끊기지 않게", "Never cut me off"),
                tr("다른 사람을 확실히 막기", "Block others for sure"),
            ],
            mic.enabled,
        );
    }
}

fn tone(ui: &mut Ui, mic: &mut Microphone) {
    let text = match mic.voice.tone {
        Tone::Off => tr(
            "마이크 소리를 그대로 둡니다.",
            "Leaves the sound of your microphone as it is.",
        ),
        Tone::Auto => tr(
            "목소리를 들으며 먹먹하거나 얇은 소리를 조금씩 고칩니다.",
            "Listens to your voice and gradually fixes a muffled or thin sound.",
        ),
        Tone::Clear => tr(
            "저음을 줄여 발음을 또렷하게 합니다.",
            "Less bass, so that you are easier to understand.",
        ),
        Tone::Warm => tr(
            "저음을 살리고 날카로운 소리를 줄입니다.",
            "More bass and less sharpness.",
        ),
    };
    heading(ui, tr("음색 보정", "Tone"), text, |ui| {
        let tones = [
            (Tone::Off, tr("끄기", "Off")),
            (Tone::Auto, tr("자동", "Auto")),
            (Tone::Clear, tr("또렷하게", "Clear")),
            (Tone::Warm, tr("부드럽게", "Warm")),
        ];
        segmented(ui, &mut mic.voice.tone, &tones);
    });
}

fn test(ui: &mut Ui, mic: &Microphone, view: &View, action: &mut Option<Action>) {
    cell(ui, |ui| {
        let text = match view.test {
            TestState::Empty => tr!(
                "{TEST_SECONDS}초 동안 녹음해 음량과 소음을 확인하고, 상대방에게 들리는 소리를 들려줍니다.",
                "Records for {TEST_SECONDS} seconds, checks volume and noise, and plays what others hear."
            ),
            TestState::Recording(_) => tr(
                "평소처럼 말하면서 키보드도 눌러 보세요.",
                "Speak as usual, and type on your keyboard too.",
            )
            .into(),
            TestState::Processing => tr("처리하고 있습니다.", "Processing.").into(),
            TestState::Ready(_) if !mic.enabled => tr(
                "지금은 소음 제거가 꺼져 있어 상대방에게 '처리 전' 소리가 들립니다.",
                "Noise removal is off, so others hear the 'Before' version.",
            )
            .into(),
            TestState::Ready(_) => tr(
                "아래 설정을 바꾸면서 다시 들어 볼 수 있습니다.",
                "Change the settings below and listen again.",
            )
            .into(),
        };
        heading(
            ui,
            tr("마이크 상태 확인", "Test your microphone"),
            &text,
            |ui| match view.test {
                TestState::Empty => {
                    if labelled_icon_button(
                        ui,
                        Icon::Mic,
                        tr("녹음 시작", "Record"),
                        Emphasis::Normal,
                        view.has_device(),
                    )
                    .clicked()
                    {
                        *action = Some(Action::Record);
                    }
                }
                TestState::Recording(_) => {
                    if labelled_icon_button(
                        ui,
                        Icon::Stop,
                        tr("취소", "Cancel"),
                        Emphasis::Normal,
                        true,
                    )
                    .clicked()
                    {
                        *action = Some(Action::Stop);
                    }
                }
                TestState::Processing => spinner(ui),
                TestState::Ready(playing) => {
                    if button(
                        ui,
                        tr("다시 녹음", "Record again"),
                        Emphasis::Normal,
                        view.has_device(),
                    )
                    .clicked()
                    {
                        *action = Some(Action::Record);
                    }
                    for (heard, name) in [
                        (Heard::Processed, tr("처리 후", "After")),
                        (Heard::Original, tr("처리 전", "Before")),
                    ] {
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
            },
        );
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
