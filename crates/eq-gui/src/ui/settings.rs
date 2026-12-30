//! The page for the app itself.

use eframe::egui::emath::GuiRounding;
use eframe::egui::{
    Align2, Color32, CornerRadius, Rect, Sense, Shape, TextureHandle, Ui, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};

use super::motion::{self, Spring};
use super::page::{
    caption, cell, column, findings, footnote, group, heading, separator, switch_row,
};
use super::widgets::{
    Emphasis, Icon, Touch, button, elided_text, focus_ring, paint_sized_icon, spinner, text,
};
use crate::finding::{Finding, Remedy};
use crate::logo::Logo;
use crate::model::Session;
use crate::theme;

/// Of a logo to choose.
pub const LOGO_SIZE: f32 = 60.0;

pub enum Action {
    Check,
    Remedy(Remedy),
    Autostart(bool),
    Credits,
}

pub enum CheckView<'a> {
    Idle,
    Running,
    Done(&'a [Finding]),
}

pub struct View<'a> {
    pub autostart: bool,
    pub check: CheckView<'a>,
    pub logos: &'a [(Logo, TextureHandle)],
}

pub fn show(ui: &mut Ui, session: &mut Session, view: &View) -> Option<Action> {
    let mut action = None;
    column(
        ui,
        "설정",
        |_| {},
        |ui| {
            group(ui, "check", |ui| check(ui, view, &mut action));
            caption(ui, "시작과 종료");
            group(ui, "background", |ui| {
                let mut autostart = view.autostart;
                switch_row(
                    ui,
                    &mut autostart,
                    "PC를 켤 때 자동으로 시작",
                    "창은 뜨지 않고 작업 표시줄 오른쪽의 아이콘으로만 시작합니다.",
                );
                if autostart != view.autostart {
                    action = Some(Action::Autostart(autostart));
                }
                separator(ui, 0.0);
                switch_row(
                    ui,
                    &mut session.close_to_tray,
                    "창을 닫아도 계속 실행",
                    "마이크 소음 제거와 게임별 전환이 이어집니다. 완전히 끄려면 작업 표시줄 오른쪽의 아이콘을 우클릭하고 종료를 누르세요.",
                );
            });
            caption(ui, "로고");
            group(ui, "logo", |ui| {
                cell(ui, |ui| logos(ui, &mut session.logo, view.logos));
            });
            footnote(
                ui,
                "작업 표시줄에 고정한 아이콘은 PC를 다시 켠 뒤에 바뀝니다.",
            );
            ui.add_space(6.0);
            group(ui, "about", |ui| {
                if link_row(ui, "오픈 소스 정보") {
                    action = Some(Action::Credits);
                }
            });
        },
    );
    action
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
        let start = ui.cursor().min.to_vec2();
        let mut target = None;
        for (logo, picture) in logos {
            let is_chosen = logo == chosen;
            let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
            let label = format!("{} 로고", logo.name());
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
                logo.name(),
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
            // Relative to the row, which may move together with the page.
            let pill = motion::slide(ui.ctx(), id, target.translate(-start)).translate(start);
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
        let text = "설치, 장치, 프로그램별 출력까지 순서대로 확인합니다. 3초쯤 걸립니다.";
        heading(ui, "소리가 안 바뀌나요?", text, |ui| {
            let label = match view.check {
                CheckView::Running => return spinner(ui),
                CheckView::Idle => "점검",
                CheckView::Done(_) => "다시 점검",
            };
            if button(ui, label, Emphasis::Primary, true).clicked() {
                *action = Some(Action::Check);
            }
        });
    });
    if let CheckView::Done(found) = &view.check
        && let Some(remedy) = findings(ui, found)
    {
        *action = Some(Action::Remedy(remedy));
    }
}
