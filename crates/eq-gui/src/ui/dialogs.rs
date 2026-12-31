//! Modal dialogs.

use eframe::egui::{
    self, Align, Align2, Color32, Context, CornerRadius, Frame, Id, Key, LayerId, Layout, Margin,
    Modal, Order, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, vec2,
};
use eq_audio::{Device, InstallStep, State, Status};
use eq_core::{Profile, tr};
use eq_voice::Enroller;

use super::clicks;
use super::glass::Look;
use super::headphones::{self, Search};
use super::menus::noted_choice;
use super::motion::{self, Spring};
use super::page;
use super::widgets::{
    Emphasis, close_button, endless, focus_ring, progress, switch, text, wide_button,
};
use crate::model::{OutputMethod, Session};
use crate::theme;
use crate::voice::Enrollment;

/// What the user wants to save. A game can start or end while the name is typed, and
/// Windows can use another output, so it has what it belongs to.
#[derive(Clone)]
pub struct NewPreset {
    pub name: String,
    pub profile: Profile,
    /// See [`Outputs::owner`](crate::outputs::Outputs::owner).
    pub output: Option<String>,
    /// File of the game that has brought the sound.
    pub game: Option<String>,
}

pub enum Dialog {
    Output,
    /// Asks for the name.
    SaveAs(NewPreset),
    Rename {
        id: String,
        name: String,
    },
    /// Choosing the model of the headphones.
    Headphones(Search),
    ConfirmClose {
        relaying: bool,
        microphone: bool,
    },
    /// Setup of the microphone.
    Microphone,
    /// Learning the user's voice.
    Enroll,
    /// Authors and licences of the networks, some presets and the font.
    Credits,
}

pub enum Outcome {
    Open,
    Close,
    SaveAs(NewPreset),
    Rename {
        id: String,
        name: String,
    },
    Quit,
    InstallApo,
    OpenDeviceSelector,
    OpenApoWebsite,
    OpenSoundSettings,
    StartEnrollment,
    /// Whether the output in use has a sound of its own.
    SetOwnSound(bool),
    /// Leave only the icon in the notification area.
    Hide,
}

impl Outcome {
    /// Whether the dialog stays, as the user is not done with it.
    pub fn keeps_open(&self) -> bool {
        match self {
            Self::Open
            | Self::InstallApo
            | Self::OpenDeviceSelector
            | Self::OpenApoWebsite
            | Self::OpenSoundSettings
            | Self::StartEnrollment
            | Self::SetOwnSound(_) => true,
            Self::Close | Self::SaveAs(..) | Self::Rename { .. } | Self::Quit | Self::Hide => false,
        }
    }
}

/// What the dialogs need to know about the system.
pub struct System<'a> {
    pub devices: &'a [Device],
    /// The one that the user listens to.
    pub output: Option<&'a Device>,
    pub status: &'a Status,
    pub apo_installed: bool,
    /// Set while the installation runs.
    pub installing: Option<InstallStep>,
    pub install_error: Option<&'a str>,
    pub microphone: Option<&'a Device>,
    /// The microphone is set up, but Windows has not picked it up yet.
    pub needs_reboot: bool,
    /// Ids of devices that were set up since the start.
    pub newly_set_up: &'a [String],
    pub enrollment: Option<&'a Enrollment>,
    pub enroll_error: Option<&'a str>,
}

impl System<'_> {
    /// Equalizer APO is missing or not completely installed.
    fn lacks_apo(&self) -> bool {
        !self.apo_installed || self.installing.is_some()
    }
}

/// Darkens everything behind a dialog.
pub fn dim(ctx: &Context, is_open: bool) {
    let t = motion::on(ctx, Id::new("dim"), is_open, Spring::SMOOTH);
    if t > 0.0 {
        let layer = LayerId::new(Order::Middle, Id::new("dim"));
        let color = Color32::from_black_alpha((120.0 * t) as u8);
        ctx.layer_painter(layer)
            .rect_filled(ctx.content_rect(), 0.0, color);
    }
}

/// Shows the dialog and returns what happened in it. It grows out of what was clicked,
/// if that is known.
pub fn show(
    ctx: &Context,
    dialog: &mut Dialog,
    session: &mut Session,
    system: &System,
    just_opened: bool,
    from: Option<Rect>,
) -> Outcome {
    let width = match dialog {
        Dialog::Output
        | Dialog::Microphone
        | Dialog::Enroll
        | Dialog::Credits
        | Dialog::Headphones(_) => 480.0,
        _ => 340.0,
    };
    let id = Id::new("dialog");
    if just_opened {
        ctx.data_mut(|data| data.remove::<Heights>(id));
        clicks::note_change(ctx);
    }
    let heights: Option<Heights> = ctx.data(|data| data.get_temp(id));
    // Its top stays where it was at first, so that nothing slips away from the pointer.
    let down = heights.map_or(0.0, |heights| heights.now - heights.at_first) / 2.0;
    let is_late = clicks::is_late(ctx);
    // Such a click has taken the focus away.
    let take_focus = just_opened || is_late;
    let area = Modal::default_area(id)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, down))
        // The dialog before may have been larger.
        .sizing_pass(just_opened)
        .fade_in(false);
    let modal = Modal::new(id)
        .area(area)
        .backdrop_color(Color32::TRANSPARENT)
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            clicks::ignore_late(ui);
            motion::emerge(ui, id.with("sheet"), from, Look::SHEET, |ui| {
                Frame::NONE
                    .inner_margin(Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_width(width);
                        content(ui, dialog, session, system, take_focus)
                    })
                    .inner
            })
        });
    // The first time it is only measured, and not exactly.
    if !just_opened {
        let now = modal.response.rect.height();
        clicks::watch_height(ctx, id, now);
        let at_first = heights.map_or(now, |heights| heights.at_first);
        ctx.data_mut(|data| data.insert_temp(id, Heights { at_first, now }));
    }
    let mut outcome = modal.inner;
    // A click next to the dialog must not discard what the user has entered.
    let keeps_input = matches!(
        dialog,
        Dialog::Enroll | Dialog::SaveAs(..) | Dialog::Rename { .. }
    );
    let beside = modal.backdrop_response.clicked() && !is_late;
    let missed = keeps_input && beside;
    let escaped = ctx.input(|i| i.key_pressed(Key::Escape)) && modal.is_top_modal;
    let should_close = escaped || beside;
    if matches!(outcome, Outcome::Open) && !missed && should_close && !modal.any_popup_open {
        outcome = Outcome::Close;
    }
    if !outcome.keeps_open() {
        // It shrinks back from then on.
        ctx.request_repaint();
        clicks::note_change(ctx);
    }
    outcome
}

#[derive(Clone, Copy)]
struct Heights {
    at_first: f32,
    now: f32,
}

fn content(
    ui: &mut Ui,
    dialog: &mut Dialog,
    session: &mut Session,
    system: &System,
    take_focus: bool,
) -> Outcome {
    match dialog {
        Dialog::Output => output(ui, session, system),
        Dialog::SaveAs(new) => {
            match name_form(
                ui,
                tr("새 프리셋 저장", "Save new preset"),
                &mut new.name,
                take_focus,
            ) {
                Form::Submit => Outcome::SaveAs(new.clone()),
                Form::Cancel => Outcome::Close,
                Form::Editing => Outcome::Open,
            }
        }
        Dialog::Rename { id, name } => {
            match name_form(ui, tr("이름 변경", "Rename"), name, take_focus) {
                Form::Submit => Outcome::Rename {
                    id: id.clone(),
                    name: name.trim().into(),
                },
                Form::Cancel => Outcome::Close,
                Form::Editing => Outcome::Open,
            }
        }
        Dialog::Headphones(search) => {
            let title = tr("헤드폰 보정", "Headphone correction");
            if closable_title(ui, title) {
                return Outcome::Close;
            }
            headphones::choose(ui, search, session, system.output, take_focus);
            Outcome::Open
        }
        Dialog::ConfirmClose {
            relaying,
            microphone,
        } => confirm_close(ui, *relaying, *microphone),
        Dialog::Microphone => microphone(ui, system),
        Dialog::Enroll => enroll(ui, system),
        Dialog::Credits => credits(ui),
    }
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::semibold(20.0)));
}

fn muted(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::MUTED));
}

/// Large buttons next to each other. Returns the one that was clicked.
fn footer(ui: &mut Ui, buttons: &[(&str, Emphasis, bool)]) -> Option<usize> {
    const GAP: f32 = 10.0;
    ui.add_space(10.0);
    let count = buttons.len() as f32;
    let width = (ui.available_width() - GAP * (count - 1.0)) / count;
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for (i, (name, emphasis, enabled)) in buttons.iter().enumerate() {
            if wide_button(ui, name, width, *emphasis, *enabled).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// The only thing to do. Returns whether it was clicked.
fn main_button(ui: &mut Ui, name: &str) -> bool {
    footer(ui, &[(name, Emphasis::Primary, true)]).is_some()
}

enum Form {
    Editing,
    Submit,
    Cancel,
}

fn name_form(ui: &mut Ui, heading: &str, name: &mut String, take_focus: bool) -> Form {
    title(ui, heading);
    ui.add_space(8.0);
    let mut output = TextEdit::singleline(name)
        .hint_text(tr("프리셋 이름", "Preset name"))
        .char_limit(40)
        .margin(Margin::symmetric(14, 11))
        .font(theme::regular(15.0))
        .desired_width(f32::INFINITY)
        .show(ui);
    if take_focus {
        output.response.request_focus();
        // Typing replaces the suggested name.
        let all = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(name.chars().count()),
        );
        output.state.cursor.set_char_range(Some(all));
        output.state.store(ui.ctx(), output.response.id);
    }
    focus_ring(ui, &output.response, output.response.rect, theme::RADIUS);
    let entered = output.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let valid = !name.trim().is_empty();
    let buttons = [
        (tr("취소", "Cancel"), Emphasis::Normal, true),
        (tr("저장", "Save"), Emphasis::Primary, valid),
    ];
    match footer(ui, &buttons) {
        Some(0) => Form::Cancel,
        Some(_) => Form::Submit,
        None if valid && entered => Form::Submit,
        None => Form::Editing,
    }
}

fn confirm_close(ui: &mut Ui, relaying: bool, microphone: bool) -> Outcome {
    title(ui, tr("종료할까요?", "Quit?"));
    ui.add_space(4.0);
    if relaying {
        muted(
            ui,
            tr(
                "지금 쓰는 방식은 앱이 켜져 있을 때만 동작합니다. 종료하면 Windows 기본 출력 장치에서만 소리가 납니다.",
                "The way you are using now needs the app. After quitting, sound only plays on the Windows default output.",
            ),
        );
    }
    if microphone {
        muted(
            ui,
            tr(
                "지금 마이크를 쓰고 있습니다. 종료하면 상대방에게 소음까지 그대로 들립니다.",
                "Your microphone is in use. After quitting, others will hear the noise again.",
            ),
        );
    }
    let buttons = [
        (tr("취소", "Cancel"), Emphasis::Normal, true),
        (tr("종료", "Quit"), Emphasis::Normal, true),
        (
            tr("창만 닫기", "Close window only"),
            Emphasis::Primary,
            true,
        ),
    ];
    match footer(ui, &buttons) {
        Some(0) => Outcome::Close,
        Some(1) => Outcome::Quit,
        Some(_) => Outcome::Hide,
        None => Outcome::Open,
    }
}

/// A darker area for something to read or to choose from.
pub fn well(margin: i8) -> Frame {
    Frame::NONE
        .fill(theme::WELL)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(margin))
}

/// Title with a close button, returns whether it was clicked.
fn closable_title(ui: &mut Ui, text: &str) -> bool {
    ui.horizontal(|ui| {
        title(ui, text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close_button(ui, tr("닫기", "Close")).clicked()
        })
        .inner
    })
    .inner
}

fn microphone(ui: &mut Ui, system: &System) -> Outcome {
    if closable_title(ui, tr("마이크에 적용하기", "Set up the microphone")) {
        return Outcome::Close;
    }
    if system.lacks_apo() {
        return install_apo(ui, system).unwrap_or(Outcome::Open);
    }
    let Some(device) = system.microphone else {
        muted(
            ui,
            tr(
                "마이크가 연결되어 있지 않습니다.",
                "No microphone is connected.",
            ),
        );
        return Outcome::Open;
    };
    if device.has_apo {
        ui.add_space(4.0);
        if system.needs_reboot {
            page::state(
                ui,
                false,
                tr("PC를 재부팅하면 적용됩니다", "Restart your PC to apply it"),
                None,
            );
        } else {
            set_up(ui, device, system);
        }
        muted(
            ui,
            tr(
                "앱이 켜져 있는 동안 Discord와 게임에 적용됩니다. 앱을 종료하면 원래 마이크 소리로 돌아갑니다.",
                "Works in Discord and games while this app is running. After quitting, your microphone sounds as before.",
            ),
        );
        return Outcome::Open;
    }
    muted(
        ui,
        &tr!(
            "{}에 한 번만 설정하면 됩니다. 앱이 켜져 있는 동안 Discord와 게임에 적용됩니다.",
            "Set up {} once. It then works in Discord and games while this app is running.",
            device.name
        ),
    );
    select_device(
        ui,
        tr("Capture devices 아래에서", "Under Capture devices"),
        device,
    )
    .unwrap_or(Outcome::Open)
}

/// How to install Equalizer APO on a device.
fn select_device(ui: &mut Ui, place: &str, device: &Device) -> Option<Outcome> {
    ui.add_space(8.0);
    steps(
        ui,
        &[
            tr(
                "'설정 시작'을 누르고 관리자 권한을 허용합니다.",
                "Press 'Start setup' and allow administrator access.",
            ),
            &tr!(
                "{place} {} 항목을 체크하고 OK를 누릅니다.",
                "{place}, check {} and press OK.",
                device.name
            ),
            tr(
                "재부팅 안내가 나오면 PC를 재부팅합니다. 다음부터는 이 과정이 필요 없습니다.",
                "Restart your PC if you are asked to. You only have to do this once.",
            ),
        ],
    );
    main_button(ui, tr("설정 시작", "Start setup")).then_some(Outcome::OpenDeviceSelector)
}

/// Tells that Equalizer APO is installed on the device.
fn set_up(ui: &mut Ui, device: &Device, system: &System) {
    if system.newly_set_up.contains(&device.id) {
        page::state(
            ui,
            true,
            &tr!("{}에 설정했습니다", "Set up on {}", device.name),
            None,
        );
        muted(
            ui,
            tr(
                "소리에 변화가 없으면 PC를 재부팅하세요.",
                "If nothing changes, restart your PC.",
            ),
        );
    } else {
        page::state(
            ui,
            true,
            &tr!("{}에 적용 중입니다", "Active on {}", device.name),
            None,
        );
    }
}

/// Varied sentences, so that the voice print covers all kinds of sounds.
fn reading() -> &'static str {
    tr(
        "\
오늘은 날씨가 맑아서 친구와 함께 강가를 천천히 걸었습니다.
작은 카페에 들러 따뜻한 커피와 달콤한 케이크를 주문했습니다.
창밖으로 자전거를 탄 아이들이 웃으며 지나갔습니다.
저녁에는 집에 돌아와 좋아하는 게임을 켜고 팀원들과 이야기했습니다.
왼쪽 통로를 조심해. 나는 뒤쪽 계단으로 빠르게 올라갈게.",
        "\
The weather was lovely today, so I took a slow walk along the river with a friend.
We stopped at a small café and ordered hot coffee and a piece of chocolate cake.
Outside, a few children rode by on their bicycles, laughing.
In the evening I went home, started my favorite game and talked with my team.
Watch the left hallway. I'll rush up the stairs in the back.",
    )
}

fn enroll(ui: &mut Ui, system: &System) -> Outcome {
    if closable_title(ui, tr("내 목소리 등록", "Enroll my voice")) {
        return Outcome::Close;
    }
    muted(
        ui,
        &tr!(
            "조용한 곳에서 아래 글을 평소 말하는 크기로 읽어 주세요. 다른 말을 해도 됩니다. 녹음한 {:.0}초 분량의 목소리는 다른 사람과 구분하는 데만 쓰고 이 PC에만 저장합니다. '등록 삭제'를 누르면 지워집니다.",
            "Somewhere quiet, read this text at your normal volume. You can also say something else. {:.0} seconds of your voice are stored on this PC only, to tell you from others. 'Delete voice' removes them.",
            Enroller::SPEECH_SECONDS
        ),
    );
    ui.add_space(8.0);
    well(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        for line in reading().lines() {
            ui.label(RichText::new(line).size(15.0));
        }
    });
    ui.add_space(8.0);
    let Some(enrollment) = system.enrollment else {
        let label = if let Some(problem) = system.enroll_error {
            ui.label(RichText::new(problem).color(theme::WARNING));
            tr("다시 시도", "Try again")
        } else {
            tr("읽기 시작", "Start reading")
        };
        return if main_button(ui, label) {
            Outcome::StartEnrollment
        } else {
            Outcome::Open
        };
    };
    let done = enrollment.progress();
    progress(ui, done, theme::ACCENT);
    let (text, color) = match enrollment.hint() {
        _ if done >= 1.0 => (tr("마무리하는 중입니다.", "Finishing up."), theme::MUTED),
        Some(hint) => (hint, theme::WARNING),
        None => (
            tr(
                "듣고 있습니다. 막대가 다 찰 때까지 계속 읽어 주세요.",
                "Listening. Keep reading until the bar is full.",
            ),
            theme::MUTED,
        ),
    };
    ui.label(RichText::new(text).color(color));
    if footer(ui, &[(tr("취소", "Cancel"), Emphasis::Normal, true)]).is_some() {
        Outcome::Close
    } else {
        Outcome::Open
    }
}

/// Name, purpose, and author with the licence.
fn list_of_credits() -> [[&'static str; 3]; 9] {
    [
        [
            "DPDFNet",
            tr("소음 제거", "Noise removal"),
            tr(
                "Ceva, Apache 2.0 (16비트로 변환)",
                "Ceva, Apache 2.0 (converted to 16 bits)",
            ),
        ],
        [
            "VoxLock Attunz A35",
            tr("내 목소리 분리", "Separates your voice"),
            tr(
                "Attunz, Apache 2.0 (16비트로 변환)",
                "Attunz, Apache 2.0 (converted to 16 bits)",
            ),
        ],
        [
            "ECAPA-TDNN 512 LM",
            tr("목소리 구분", "Tells voices apart"),
            tr(
                "WeSpeaker, CC BY 4.0 (8비트로 변환)",
                "WeSpeaker, CC BY 4.0 (converted to 8 bits)",
            ),
        ],
        [
            "Webamp",
            tr("Winamp 프리셋 값", "Values of the Winamp presets"),
            "Jordan Eldredge, MIT (github.com/captbaritone/webamp)",
        ],
        [
            "EasyEffects-Presets",
            tr(
                "퍼펙트 EQ, 베이스 부스트 값 (Ziyad Nazem)",
                "Values of Perfect EQ and Bass boost (Ziyad Nazem)",
            ),
            "Matteo Iervasi, MIT (github.com/JackHack96/EasyEffects-Presets)",
        ],
        [
            "Fone FPS",
            tr("게임 프리셋 값", "Values of game presets"),
            "unkdevv, MIT (github.com/unkdevv/fone-fps)",
        ],
        [
            "Sound Deck",
            tr("배틀로얄 값", "Values of Battle royale"),
            "Pnipper, MIT (github.com/Pnipper/sound-deck)",
        ],
        [
            "AutoEq",
            tr("헤드폰 보정 값", "Values of the headphone correction"),
            "Jaakko Pasanen, MIT (github.com/jaakkopasanen/AutoEq)",
        ],
        [
            "Pretendard",
            tr("글꼴", "Font"),
            "Kil Hyung-jin, SIL OFL 1.1",
        ],
    ]
}

/// The licences ask to pass on these texts together with the program.
const LICENSES: [&str; 5] = [
    include_str!("../../../eq-voice/models/README.md"),
    include_str!("../../../eq-voice/models/NOTICE-VOXLOCK-ATTUNZ"),
    include_str!("../../../eq-voice/models/LICENSE-APACHE-2.0"),
    include_str!("../../assets/LICENSE-PRESETS.txt"),
    include_str!("../../assets/fonts/LICENSE.txt"),
];

fn credits(ui: &mut Ui) -> Outcome {
    const LICENSES_HEIGHT: f32 = 90.0;
    if closable_title(ui, tr("오픈 소스 정보", "Open source notices")) {
        return Outcome::Close;
    }
    for [name, purpose, author] in list_of_credits() {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("{name} · {purpose}")).font(theme::semibold(14.0)));
        ui.add_space(-5.0);
        ui.label(RichText::new(author).color(theme::MUTED).size(13.0));
    }
    ui.add_space(8.0);
    well(12).show(ui, |ui| {
        let list = ScrollArea::vertical().max_height(LICENSES_HEIGHT);
        list.min_scrolled_height(LICENSES_HEIGHT).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for text in LICENSES {
                ui.label(RichText::new(text).color(theme::MUTED).size(11.0));
                ui.add_space(12.0);
            }
        });
    });
    Outcome::Open
}

fn output(ui: &mut Ui, session: &mut Session, system: &System) -> Outcome {
    if closable_title(ui, tr("소리에 적용하기", "Set up the sound")) {
        return Outcome::Close;
    }
    let relay = session.method == OutputMethod::Relay;
    let details = if relay {
        relay_details(ui, &mut session.relay_output, system)
    } else {
        apo_details(ui, system)
    };
    let mut outcome = details.unwrap_or(Outcome::Open);
    // Without the setup there is no sound to talk about.
    if let Some(device) = system.output.filter(|d| relay || d.has_apo)
        && let Some(on) = own_sound(ui, session, device)
    {
        outcome = Outcome::SetOwnSound(on);
    }

    let default = system.devices.iter().find(|d| d.is_default);
    let works = system.apo_installed && default.is_some_and(|d| d.has_apo);
    let (other, text) = if relay {
        (
            OutputMethod::Apo,
            tr(
                "지연 없는 기본 방식으로 돌아가기",
                "Go back to the default way without delay",
            ),
        )
    } else if !works && system.installing.is_none() && system.devices.len() > 1 {
        (
            OutputMethod::Relay,
            tr(
                "설정 없이 임시로 써 보기 (출력 장치 2개 필요, 소리가 조금 늦음)",
                "Try it without setup (needs 2 output devices, slight delay)",
            ),
        )
    } else {
        // Never offer a worse way while the good one works.
        return outcome;
    };
    ui.add_space(4.0);
    if ui.link(RichText::new(text).color(theme::ACCENT)).clicked() {
        session.method = other;
    }
    outcome
}

/// The switch for a sound that only this output has. Returns its new position.
fn own_sound(ui: &mut Ui, session: &Session, device: &Device) -> Option<bool> {
    let outputs = &session.outputs;
    let before = outputs.is_own(device);
    let mut on = before;
    let others: Vec<&str> = outputs.others(device).collect();
    let mut text = if on {
        tr(
            "이 장치로 들을 때 바꾼 소리는 이 장치에만 적용됩니다.",
            "What you change while listening on this device applies to it alone.",
        )
        .to_string()
    } else {
        tr(
            "켜면 이 장치만의 소리를 정할 수 있습니다. 장치를 바꾸면 소리도 함께 바뀝니다.",
            "Turn on to give this device a sound of its own. It changes along with the device.",
        )
        .to_string()
    };
    if !others.is_empty() {
        text += &tr!(
            "\n개별 설정을 쓰는 다른 장치: {}",
            "\nOther devices with their own sound: {}",
            others.join(", ")
        );
    }
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);
    page::heading(
        ui,
        tr("이 장치만 따로 설정", "Own sound for this device"),
        &text,
        |ui| {
            switch(
                ui,
                &mut on,
                tr(
                    "이 장치만 따로 설정 사용",
                    "Use an own sound for this device",
                ),
            );
        },
    );
    (on != before).then_some(on)
}

fn steps(ui: &mut Ui, steps: &[&str]) {
    for (i, step) in steps.iter().enumerate() {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            let painter = ui.painter();
            painter.circle_filled(rect.center(), 11.5, theme::FILL_HOVER);
            text(
                painter,
                rect.center(),
                Align2::CENTER_CENTER,
                i + 1,
                theme::semibold(12.0),
                theme::TEXT,
            );
            ui.add(egui::Label::new(*step).wrap());
        });
    }
}

/// Installs Equalizer APO, which needs the user only to choose the devices.
fn install_apo(ui: &mut Ui, system: &System) -> Option<Outcome> {
    match system.installing {
        Some(InstallStep::Downloading(t)) => {
            muted(
                ui,
                tr(
                    "Equalizer APO를 받는 중입니다. 다 받으면 Windows가 관리자 권한을 묻습니다.",
                    "Downloading Equalizer APO. Windows then asks for administrator access.",
                ),
            );
            ui.add_space(8.0);
            progress(ui, t, theme::ACCENT);
            let cancel = [(tr("취소", "Cancel"), Emphasis::Normal, true)];
            return footer(ui, &cancel).map(|_| Outcome::Close);
        }
        Some(InstallStep::ChoosingDevices) => {
            muted(
                ui,
                tr(
                    "관리자 권한을 허용하면 잠시 뒤 장치 목록이 열립니다. 아래 장치를 체크하고 OK를 누르세요. 창이 보이지 않으면 작업 표시줄에서 찾으세요.",
                    "Allow administrator access, and a list of devices opens shortly. Check these and press OK. If you don't see the window, look for it on the taskbar.",
                ),
            );
            to_check(ui, system);
            return None;
        }
        None => {}
    }
    muted(
        ui,
        tr(
            "무료 프로그램인 Equalizer APO를 한 번 설치하면 모든 게임과 앱에 적용됩니다.",
            "Install the free program Equalizer APO once, and it works in all games and apps.",
        ),
    );
    ui.add_space(8.0);
    steps(
        ui,
        &[
            tr(
                "'설치'를 누르고 관리자 권한을 허용합니다. 공식 배포처에서 12MB를 받습니다.",
                "Press 'Install' and allow administrator access. This downloads 12 MB from the official site.",
            ),
            tr(
                "장치 목록이 열리면 아래 장치를 체크하고 OK를 누릅니다.",
                "When a list of devices opens, check these and press OK.",
            ),
            tr(
                "이어지는 시험이 끝나면 OK를 누릅니다. 그동안 소리가 잠깐 끊깁니다. 재부팅하라고 나올 때만 재부팅합니다.",
                "Press OK after the test that follows. Sound stops for a moment meanwhile. Only restart your PC if you are asked to.",
            ),
        ],
    );
    to_check(ui, system);
    if let Some(problem) = system.install_error {
        ui.add_space(4.0);
        ui.label(RichText::new(problem).color(theme::WARNING));
    }
    let install = main_button(ui, tr("설치", "Install"));
    ui.add_space(4.0);
    let by_hand = tr("직접 받아 설치하기", "Download it yourself");
    let link = ui.link(RichText::new(by_hand).color(theme::ACCENT));
    if install {
        Some(Outcome::InstallApo)
    } else {
        link.clicked().then_some(Outcome::OpenApoWebsite)
    }
}

/// What to check in the tool of Equalizer APO, below its headings, which are not
/// translated to Korean.
fn to_check(ui: &mut Ui, system: &System) {
    let output = system.devices.iter().find(|d| d.is_default);
    let devices = [
        ("Playback devices", output),
        ("Capture devices", system.microphone),
    ];
    ui.add_space(4.0);
    well(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (heading, device) in devices {
            let Some(device) = device else {
                continue;
            };
            ui.label(RichText::new(heading).color(theme::MUTED).size(13.0));
            ui.add(egui::Label::new(&device.name).truncate());
        }
    });
}

fn apo_details(ui: &mut Ui, system: &System) -> Option<Outcome> {
    if system.lacks_apo() {
        return install_apo(ui, system);
    }
    let device = system.devices.iter().find(|d| d.is_default)?;
    if device.has_apo {
        ui.add_space(4.0);
        set_up(ui, device, system);
        muted(
            ui,
            tr(
                "지연이 없고, 앱을 닫아도 계속 적용됩니다.",
                "There is no delay, and it keeps working when the app is closed.",
            ),
        );
        ui.add_space(4.0);
        muted(
            ui,
            tr(
                "다른 헤드폰이나 스피커로 들으려면 화면 아래쪽의 장치 이름을 눌러 바꾸세요.",
                "To listen on other headphones or speakers, click the name of the device at the bottom of the window.",
            ),
        );
        return footer(
            ui,
            &[(
                tr("소리 설정 열기", "Open sound settings"),
                Emphasis::Normal,
                true,
            )],
        )
        .map(|_| Outcome::OpenSoundSettings);
    }
    muted(
        ui,
        &tr!(
            "{}에 한 번만 설정하면 모든 게임과 음악에 지연 없이 적용됩니다.",
            "Set up {} once, and it works in all games and music without delay.",
            device.name
        ),
    );
    select_device(ui, tr("목록에서", "In the list"), device)
}

fn relay_details(ui: &mut Ui, output: &mut Option<String>, system: &System) -> Option<Outcome> {
    /// The dialog has to fit into the smallest window.
    const LIST_HEIGHT: f32 = 150.0;
    muted(
        ui,
        tr(
            "Windows 기본 출력의 소리를 보정해 실제로 듣는 장치로 보냅니다. 출력 장치가 두 개 필요하고, 앱이 켜져 있어야 소리가 납니다.",
            "Takes the sound of the Windows default output, adjusts it and sends it to the device you listen on. It needs two output devices, and the app has to stay open.",
        ),
    );
    ui.add_space(8.0);
    ui.label(
        RichText::new(tr("실제로 듣는 장치", "The device you listen on"))
            .font(theme::semibold(13.0)),
    );
    well(4).show(ui, |ui| {
        let list = ScrollArea::vertical().max_height(LIST_HEIGHT);
        endless(ui, list, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for device in system.devices {
                let selected = output.as_ref() == Some(&device.id);
                let note = if device.is_default {
                    tr("현재 기본 출력", "Current default output")
                } else {
                    ""
                };
                if noted_choice(ui, &device.name, note, selected).clicked() {
                    *output = Some(device.id.clone());
                }
            }
        });
    });
    ui.add_space(4.0);
    let default = system.devices.iter().find(|d| d.is_default);
    match (&system.status.state, default) {
        (State::Relaying, Some(source)) => {
            page::state(
                ui,
                true,
                &tr!(
                    "{}의 소리를 중계하고 있습니다 ({:.0} ms)",
                    "Relaying the sound of {} ({:.0} ms)",
                    source.name,
                    system.status.latency_ms
                ),
                None,
            );
            None
        }
        (State::SameDevice, _) if system.devices.len() < 2 => {
            page::state(
                ui,
                false,
                tr(
                    "출력 장치가 하나뿐이라 중계할 수 없습니다",
                    "Relaying needs a second output device",
                ),
                None,
            );
            None
        }
        (State::SameDevice, _) => {
            let open = page::state(
                ui,
                false,
                tr(
                    "Windows 기본 출력을 다른 장치로 바꾸세요",
                    "Set another device as the Windows default output",
                ),
                Some(tr("소리 설정 열기", "Open sound settings")),
            );
            page::note(
                ui,
                tr(
                    "스피커나 헤드폰이 연결되지 않은 장치를 기본 출력으로 정하면 소리가 겹치지 않습니다.",
                    "Use one without speakers or headphones as the default, so that you don't hear everything twice.",
                ),
            );
            open.then_some(Outcome::OpenSoundSettings)
        }
        (State::NoOutput, _) => {
            page::state(
                ui,
                false,
                tr("듣는 장치를 선택하세요", "Choose the device you listen on"),
                None,
            );
            None
        }
        (State::Failed(reason), _) => {
            page::state(
                ui,
                false,
                &tr!("다시 시도하고 있습니다: {reason}", "Trying again: {reason}"),
                None,
            );
            None
        }
        _ => None,
    }
}
