//! The page for the app itself.

use eframe::egui::{CornerRadius, Rect, Sense, Ui, WidgetInfo, WidgetType, vec2};

use super::page::{caption, cell, column, findings, group, heading, separator, switch_row};
use super::widgets::{
    Emphasis, Icon, Touch, button, elided_text, focus_ring, paint_sized_icon, spinner,
};
use crate::finding::{Finding, Remedy};
use crate::model::Session;
use crate::theme;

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
