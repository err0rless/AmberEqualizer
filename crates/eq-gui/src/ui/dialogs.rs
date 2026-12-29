//! Modal dialogs.

use eframe::egui::{
    self, Align, Color32, Context, Frame, Id, Key, Layout, Margin, Modal, Response, RichText,
    Sense, Stroke, TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};
use eq_audio::{Device, State, Status};

use super::widgets::{Emphasis, Icon, button, icon_button, paint_icon};
use crate::model::{OutputMethod, Session};
use crate::theme;

pub enum Dialog {
    Output,
    /// Name for a new preset.
    SaveAs(String),
    Rename {
        id: String,
        name: String,
    },
    ConfirmClose,
}

pub enum Outcome {
    Open,
    Close,
    SaveAs(String),
    Rename { id: String, name: String },
    Quit,
    OpenDeviceSelector,
    OpenApoWebsite,
    OpenSoundSettings,
}

/// What the output dialog needs to know about the system.
pub struct System<'a> {
    pub devices: &'a [Device],
    pub status: &'a Status,
    pub apo_installed: bool,
}

/// Shows the dialog and returns what happened in it.
pub fn show(
    ctx: &Context,
    dialog: &mut Dialog,
    session: &mut Session,
    system: &System,
    just_opened: bool,
) -> Outcome {
    let width = match dialog {
        Dialog::Output => 560.0,
        _ => 380.0,
    };
    let modal = Modal::new(Id::new("dialog"))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(
            Frame::new()
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0, theme::LINE))
                .corner_radius(14)
                .inner_margin(Margin::same(24)),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            match dialog {
                Dialog::Output => output(ui, session, system),
                Dialog::SaveAs(name) => match name_form(ui, "새 프리셋 저장", name, just_opened)
                {
                    Form::Submit => Outcome::SaveAs(name.trim().into()),
                    Form::Cancel => Outcome::Close,
                    Form::Editing => Outcome::Open,
                },
                Dialog::Rename { id, name } => match name_form(ui, "이름 변경", name, just_opened)
                {
                    Form::Submit => Outcome::Rename {
                        id: id.clone(),
                        name: name.trim().into(),
                    },
                    Form::Cancel => Outcome::Close,
                    Form::Editing => Outcome::Open,
                },
                Dialog::ConfirmClose => confirm_close(ui),
            }
        });
    if matches!(modal.inner, Outcome::Open) && modal.should_close() {
        return Outcome::Close;
    }
    modal.inner
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::semibold(18.0)));
}

fn muted(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::MUTED));
}

/// Right aligned buttons; `add` runs from right to left.
fn footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(12.0);
    let size = vec2(ui.available_width(), theme::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add)
        .inner
}

enum Form {
    Editing,
    Submit,
    Cancel,
}

fn name_form(ui: &mut Ui, heading: &str, name: &mut String, just_opened: bool) -> Form {
    title(ui, heading);
    ui.add_space(8.0);
    let mut output = TextEdit::singleline(name)
        .hint_text("프리셋 이름")
        .char_limit(40)
        .margin(Margin::symmetric(12, 8))
        .desired_width(f32::INFINITY)
        .show(ui);
    if just_opened {
        output.response.request_focus();
        // Typing replaces the suggested name.
        let all = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(name.chars().count()),
        );
        output.state.cursor.set_char_range(Some(all));
        output.state.store(ui.ctx(), output.response.id);
    }
    let entered = output.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let valid = !name.trim().is_empty();
    footer(ui, |ui| {
        let save = button(ui, "저장", Emphasis::Primary, valid);
        if valid && (save.clicked() || entered) {
            Form::Submit
        } else if button(ui, "취소", Emphasis::Normal, true).clicked() {
            Form::Cancel
        } else {
            Form::Editing
        }
    })
}

fn confirm_close(ui: &mut Ui) -> Outcome {
    title(ui, "종료할까요?");
    ui.add_space(4.0);
    muted(
        ui,
        "중계 방식은 앱이 실행 중일 때만 소리가 납니다. 종료하면 Windows 기본 출력 장치에서만 소리가 납니다.",
    );
    footer(ui, |ui| {
        if button(ui, "종료", Emphasis::Danger, true).clicked() {
            Outcome::Quit
        } else if button(ui, "취소", Emphasis::Normal, true).clicked() {
            Outcome::Close
        } else {
            Outcome::Open
        }
    })
}

fn output(ui: &mut Ui, session: &mut Session, system: &System) -> Outcome {
    let mut outcome = Outcome::Open;
    ui.horizontal(|ui| {
        title(ui, "출력 설정");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Close, "닫기", true).clicked() {
                outcome = Outcome::Close;
            }
        });
    });
    muted(ui, "이퀄라이저를 소리에 적용하는 방식을 선택하세요.");
    ui.add_space(8.0);

    let apo = method(
        ui,
        session.method == OutputMethod::Apo,
        "Equalizer APO",
        "게임 권장",
        "Windows 안에서 처리해 지연이 없습니다. 앱을 닫아도 유지됩니다.",
        |ui| {
            if let Some(o) = apo_details(ui, system) {
                outcome = o;
            }
        },
    );
    if apo.clicked() {
        session.method = OutputMethod::Apo;
    }
    ui.add_space(4.0);
    let relay = method(
        ui,
        session.method == OutputMethod::Relay,
        "중계",
        "설치 불필요",
        "기본 출력의 소리를 보정해 다른 장치로 들려줍니다. 약 30 ms 늦고, 출력 장치가 두 개 필요합니다.",
        |ui| {
            if let Some(o) = relay_details(ui, session_output(session), system) {
                outcome = o;
            }
        },
    );
    if relay.clicked() {
        session.method = OutputMethod::Relay;
    }
    footer(ui, |ui| {
        let done = button(
            ui,
            "완료",
            Emphasis::Primary,
            session.method != OutputMethod::Unset,
        );
        if done.clicked() {
            outcome = Outcome::Close;
        }
    });
    outcome
}

fn session_output(session: &mut Session) -> &mut Option<String> {
    &mut session.relay_output
}

/// A selectable card that shows `details` while selected.
fn method(
    ui: &mut Ui,
    selected: bool,
    name: &str,
    badge: &str,
    description: &str,
    details: impl FnOnce(&mut Ui),
) -> Response {
    let stroke = if selected {
        Stroke::new(1.5, theme::ACCENT)
    } else {
        Stroke::new(1.0, theme::LINE)
    };
    let mut frame = Frame::new()
        .fill(theme::BG)
        .stroke(stroke)
        .corner_radius(theme::CARD_RADIUS)
        .inner_margin(Margin::same(16))
        .begin(ui);
    let header = {
        let ui = &mut frame.content_ui;
        ui.set_width(ui.available_width());
        let header = ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                radio(ui, selected);
                ui.label(RichText::new(name).font(theme::semibold(15.0)));
                Frame::new()
                    .fill(theme::RAISED)
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(RichText::new(badge).small().color(theme::MUTED));
                    });
            });
            muted(ui, description);
        });
        if selected {
            ui.add_space(4.0);
            details(ui);
        }
        header.response.rect
    };
    frame.end(ui);
    let response = ui.interact(header.expand(12.0), ui.id().with(name), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, name));
    if selected {
        response
    } else {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

fn radio(ui: &mut Ui, selected: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    let color = if selected {
        theme::ACCENT
    } else {
        theme::FAINT
    };
    ui.painter()
        .circle_stroke(rect.center(), 7.0, Stroke::new(1.5, color));
    if selected {
        ui.painter()
            .circle_filled(rect.center(), 3.5, theme::ACCENT);
    }
}

/// One line of the setup check list.
fn check(ui: &mut Ui, ok: bool, text: &str, action: Option<&str>) -> bool {
    ui.horizontal(|ui| {
        ui.set_min_height(theme::CONTROL_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        let (icon, color) = if ok {
            (Icon::Check, theme::ACCENT)
        } else {
            (Icon::Warning, theme::WARNING)
        };
        paint_icon(ui, rect, icon, color);
        ui.label(text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            action.is_some_and(|label| button(ui, label, Emphasis::Normal, true).clicked())
        })
        .inner
    })
    .inner
}

fn apo_details(ui: &mut Ui, system: &System) -> Option<Outcome> {
    if !system.apo_installed {
        return check(
            ui,
            false,
            "Equalizer APO가 설치되어 있지 않습니다",
            Some("다운로드 페이지"),
        )
        .then_some(Outcome::OpenApoWebsite);
    }
    check(ui, true, "Equalizer APO 설치됨", None);
    let device = system.devices.iter().find(|d| d.is_default)?;
    if device.has_apo {
        check(ui, true, &format!("{}에 적용됨", device.name), None);
        return None;
    }
    let open = check(
        ui,
        false,
        &format!("{}에 아직 적용되지 않음", device.name),
        Some("장치에 적용"),
    );
    ui.label(
        RichText::new(
            "열리는 창에서 장치를 체크하고 확인을 누르세요. 관리자 승인과 재부팅이 필요합니다.",
        )
        .small()
        .color(theme::MUTED),
    );
    open.then_some(Outcome::OpenDeviceSelector)
}

fn relay_details(ui: &mut Ui, output: &mut Option<String>, system: &System) -> Option<Outcome> {
    ui.label(RichText::new("실제로 듣는 장치").font(theme::semibold(13.0)));
    for device in system.devices {
        let selected = output.as_ref() == Some(&device.id);
        let label = if device.is_default {
            format!("{}  (현재 기본 출력)", device.name)
        } else {
            device.name.clone()
        };
        if ui.radio(selected, label).clicked() {
            *output = Some(device.id.clone());
        }
    }
    ui.add_space(4.0);
    let default = system.devices.iter().find(|d| d.is_default);
    match (&system.status.state, default) {
        (State::Relaying, Some(source)) => {
            check(
                ui,
                true,
                &format!(
                    "{}의 소리를 중계하는 중입니다 ({:.0} ms)",
                    source.name, system.status.latency_ms
                ),
                None,
            );
            None
        }
        (State::SameDevice, _) if system.devices.len() < 2 => {
            check(ui, false, "출력 장치가 하나뿐이라 중계할 수 없습니다", None);
            None
        }
        (State::SameDevice, _) => {
            let open = check(
                ui,
                false,
                "Windows 기본 출력을 다른 장치로 바꾸세요",
                Some("소리 설정 열기"),
            );
            ui.label(
                RichText::new("스피커나 헤드폰이 연결되지 않은 장치를 기본 출력으로 쓰면 소리가 겹치지 않습니다.")
                    .small()
                    .color(theme::MUTED),
            );
            open.then_some(Outcome::OpenSoundSettings)
        }
        (State::NoOutput, _) => {
            check(ui, false, "듣는 장치를 선택하세요", None);
            None
        }
        (State::Failed(reason), _) => {
            check(ui, false, &format!("재시도 중입니다: {reason}"), None);
            None
        }
        _ => None,
    }
}
