//! The page for the app itself.

use eframe::egui::emath::GuiRounding;
use eframe::egui::{
    Align2, Color32, CornerRadius, Rect, Sense, Shape, TextureHandle, Ui, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};
use eq_audio::{Device, HotKey, KeyStatus, Shortcut};
use eq_core::{Language, language, tr};

use super::motion::{self, Spring};
use super::page::{
    caption, cell, column, findings, footnote, group, heading, separator, switch_row,
};
use super::shortcuts;
use super::widgets::{
    Emphasis, Icon, Touch, button, elided_text, focus_ring, paint_sized_icon, segmented, spinner,
    text,
};
use crate::finding::{Finding, Remedy};
use crate::logo::Logo;
use crate::model::Session;
use crate::theme;
use crate::updates::own_version;

/// Of a logo to choose.
pub const LOGO_SIZE: f32 = 60.0;

pub enum Action {
    Check,
    Remedy(Remedy),
    Autostart(bool),
    Key(Shortcut, Option<HotKey>),
    Language(Language),
    /// Opens the page with the new version.
    Update,
    Credits,
}

pub enum CheckView<'a> {
    Idle,
    Running,
    Done(&'a [Finding]),
}

pub struct View<'a> {
    pub autostart: bool,
    pub keys: &'a KeyStatus,
    /// To switch between.
    pub devices: &'a [Device],
    pub check: CheckView<'a>,
    /// The number of a newer version.
    pub update: Option<u32>,
    pub logos: &'a [(Logo, TextureHandle)],
}

pub fn show(ui: &mut Ui, session: &mut Session, view: &View) -> Option<Action> {
    let mut action = None;
    column(
        ui,
        tr("설정", "Settings"),
        |_| {},
        |ui| {
            if let Some(number) = view.update {
                group(ui, "update", |ui| {
                    cell(ui, |ui| update(ui, number, &mut action));
                });
            }
            group(ui, "check", |ui| check(ui, view, &mut action));
            caption(ui, tr("시작과 종료", "Starting and closing"));
            group(ui, "background", |ui| {
                let mut autostart = view.autostart;
                switch_row(
                    ui,
                    &mut autostart,
                    tr("PC를 켤 때 자동으로 시작", "Start with Windows"),
                    tr(
                        "창을 띄우지 않고 작업 표시줄 오른쪽의 아이콘으로만 시작합니다.",
                        "Starts without a window, as an icon at the right end of the taskbar.",
                    ),
                );
                if autostart != view.autostart {
                    action = Some(Action::Autostart(autostart));
                }
                separator(ui, 0.0);
                switch_row(
                    ui,
                    &mut session.close_to_tray,
                    tr(
                        "창을 닫아도 계속 실행",
                        "Keep running when the window is closed",
                    ),
                    tr(
                        "마이크 소음 제거와 게임별 전환이 계속됩니다. 완전히 끄려면 작업 표시줄 오른쪽의 아이콘을 우클릭하고 '종료'를 누르세요.",
                        "Noise removal and switching by game go on. To quit completely, right-click the icon at the right end of the taskbar and choose Quit.",
                    ),
                );
            });
            caption(ui, tr("단축키", "Shortcuts"));
            group(ui, "shortcuts", |ui| {
                let rows = shortcuts::rows(ui, session, view.keys, view.devices);
                if let Some((shortcut, key)) = rows {
                    action = Some(Action::Key(shortcut, key));
                }
            });
            footnote(
                ui,
                tr(
                    "게임을 포함한 모든 프로그램에서 동작합니다. 고른 키는 게임에 전달되지 않습니다.",
                    "They work in all programs, games included. Games don't get the keys that you choose.",
                ),
            );
            caption(ui, tr("화면", "Appearance"));
            group(ui, "appearance", |ui| {
                cell(ui, |ui| languages(ui, &mut action));
                separator(ui, 0.0);
                cell(ui, |ui| logos(ui, &mut session.logo, view.logos));
            });
            footnote(
                ui,
                tr(
                    "작업 표시줄에 고정한 아이콘은 PC를 다시 켠 뒤에 바뀝니다.",
                    "The icon pinned to the taskbar changes after you restart your PC.",
                ),
            );
            caption(ui, &tr!("AmberEQ v{}", "AmberEQ v{}", own_version()));
            group(ui, "about", |ui| {
                switch_row(
                    ui,
                    &mut session.looks_for_updates,
                    tr("새 버전 확인", "Look for new versions"),
                    tr(
                        "하루에 한 번 GitHub에서 최신 버전 번호만 읽습니다. 사용자 정보는 보내지 않고, 자동으로 설치하지도 않습니다.",
                        "Reads the number of the latest version from GitHub once a day. It sends nothing about you and installs nothing by itself.",
                    ),
                );
                separator(ui, 0.0);
                if link_row(ui, tr("오픈 소스 정보", "Open source notices")) {
                    action = Some(Action::Credits);
                }
            });
        },
    );
    action
}

fn update(ui: &mut Ui, number: u32, action: &mut Option<Action>) {
    let title = tr!(
        "새 버전이 나왔습니다 (v{number})",
        "A new version is available (v{number})"
    );
    let text = tr(
        "앱을 종료하고 지금 쓰는 파일을 새 파일로 바꾸세요. 설정은 그대로 남습니다.",
        "Quit the app and replace its file with the new one. Your settings stay.",
    );
    heading(ui, &title, text, |ui| {
        let label = tr("받으러 가기", "Get it");
        if button(ui, label, Emphasis::Primary, true).clicked() {
            *action = Some(Action::Update);
        }
    });
}

fn languages(ui: &mut Ui, action: &mut Option<Action>) {
    // Whoever cannot read the present language has to find it too.
    let title = tr("언어 (Language)", "Language (언어)");
    let text = tr(
        "처음에는 Windows의 언어를 따릅니다.",
        "Follows Windows until you choose one.",
    );
    heading(ui, title, text, |ui| {
        let before = language();
        let mut chosen = before;
        segmented(ui, &mut chosen, &Language::ALL.map(|l| (l, l.name())));
        if chosen != before {
            *action = Some(Action::Language(chosen));
        }
    });
}

fn logo_name(logo: Logo) -> &'static str {
    match logo {
        Logo::Gem => tr("보석", "Gem"),
        Logo::Split => tr("곡선", "Curve"),
        Logo::Ranges => tr("음역", "Ranges"),
        Logo::Ripples => tr("파동", "Ripples"),
    }
}

/// Side by side, as the pictures say more than their names.
fn logos(ui: &mut Ui, chosen: &mut Logo, logos: &[(Logo, TextureHandle)]) {
    const GAP: f32 = 8.0;
    const HEIGHT: f32 = 112.0;
    let count = logos.len() as f32;
    let width = (ui.available_width() - GAP * (count - 1.0)) / count;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let round = CornerRadius::from(theme::RADIUS);
        let id = ui.id().with("chosen logo");
        // Below the pictures, but only known after them.
        let slot = ui.painter().add(Shape::Noop);
        let start = ui.cursor().min;
        let mut target = None;
        for (logo, picture) in logos {
            let is_chosen = logo == chosen;
            let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
            let label = tr!("{} 로고", "{} logo", logo_name(*logo));
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, &label)
            });
            let touch = Touch::of(ui, &response);
            let on = motion::on(ui.ctx(), id.with(label), is_chosen, Spring::QUICK);
            // It makes room for the highlight that is on its way.
            let veil = 0.6 * touch.hover.max(touch.press) * (1.0 - on.min(1.0));
            let shade = theme::FILL.gamma_multiply(veil);
            ui.painter().rect_filled(rect, round, shade);
            let center = pos2(rect.center().x, rect.top() + 14.0 + LOGO_SIZE / 2.0);
            let place = Rect::from_center_size(center, Vec2::splat(LOGO_SIZE));
            // On whole pixels it stays as sharp as it was painted.
            let place = place.round_to_pixels(ui.pixels_per_point());
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter()
                .image(picture.id(), place, whole, Color32::WHITE);
            let color = theme::MUTED.lerp_to_gamma(theme::TEXT, on);
            let at = pos2(rect.center().x, rect.bottom() - 18.0);
            let font = theme::semibold(13.0);
            let name = text(
                ui.painter(),
                at,
                Align2::CENTER_CENTER,
                logo_name(*logo),
                font,
                color,
            );
            if on > 0.0 {
                let at = name.left_center() - vec2(12.0, 0.0);
                let color = theme::ACCENT.gamma_multiply(on.min(1.0));
                paint_sized_icon(ui.painter(), at, 12.0, Icon::Check, color);
            }
            focus_ring(ui, &response, rect, theme::RADIUS);
            if response.clicked() {
                *chosen = *logo;
            }
            if logo == chosen {
                target = Some(rect);
            }
        }
        if let Some(target) = target {
            let pill = motion::slide(ui.ctx(), id, target, start);
            let shape = Shape::rect_filled(pill, round, theme::FILL_HOVER);
            ui.painter().set(slot, shape);
        }
    });
}

/// A row that leads somewhere else. Returns whether it was clicked.
fn link_row(ui: &mut Ui, name: &str) -> bool {
    let size = vec2(ui.available_width(), 52.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let touch = Touch::of(ui, &response);
    let radius = theme::CARD_RADIUS;
    let veil = theme::FILL.gamma_multiply(touch.hover.max(touch.press));
    ui.painter()
        .rect_filled(rect, CornerRadius::from(radius), veil);
    let left = rect.left_center() + vec2(20.0, 0.0);
    let width = rect.width() - 70.0;
    elided_text(ui, left, width, name, theme::semibold(15.0), theme::TEXT);
    let at = rect.right_center() - vec2(24.0, 0.0);
    paint_sized_icon(ui.painter(), at, 13.0, Icon::Forward, theme::MUTED);
    focus_ring(ui, &response, Rect::shrink(rect, 2.0), radius - 2.0);
    response.clicked()
}

fn check(ui: &mut Ui, view: &View, action: &mut Option<Action>) {
    cell(ui, |ui| {
        let text = tr(
            "설치 상태와 장치, 프로그램별 출력을 차례로 확인합니다. 3초쯤 걸립니다.",
            "Checks the installation, your devices and where each program plays. Takes about 3 seconds.",
        );
        heading(
            ui,
            tr("소리가 안 바뀌나요?", "Sound not changing?"),
            text,
            |ui| {
                let label = match view.check {
                    CheckView::Running => return spinner(ui),
                    CheckView::Idle => tr("점검", "Check"),
                    CheckView::Done(_) => tr("다시 점검", "Check again"),
                };
                if button(ui, label, Emphasis::Primary, true).clicked() {
                    *action = Some(Action::Check);
                }
            },
        );
    });
    if let CheckView::Done(found) = &view.check
        && let Some(remedy) = findings(ui, found)
    {
        *action = Some(Action::Remedy(remedy));
    }
}
