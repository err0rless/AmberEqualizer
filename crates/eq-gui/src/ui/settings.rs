//! The page for the app itself.

use eframe::egui::{RichText, Ui};

use super::page::{card, column, findings, heading, switch_card};
use super::widgets::{Emphasis, button, tabs};
use crate::app::check::Finding;
use crate::app::notices::Remedy;
use crate::cue::CueMode;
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
    column(ui, |ui| {
        check(ui, view, &mut action);
        let mut autostart = view.autostart;
        switch_card(
            ui,
            &mut autostart,
            "PC를 켤 때 자동으로 시작",
            "창은 뜨지 않고 작업 표시줄 오른쪽의 아이콘으로만 시작합니다.",
        );
        if autostart != view.autostart {
            action = Some(Action::Autostart(autostart));
        }
        switch_card(
            ui,
            &mut session.close_to_tray,
            "창을 닫아도 계속 실행",
            "마이크 소음 제거와 게임별 전환이 이어집니다. 완전히 끄려면 작업 표시줄 오른쪽의 아이콘을 우클릭하고 종료를 누르세요.",
        );
        card(ui, |ui| {
            let text =
                "이퀄라이저나 소음 제거를 켜고 끌 때, 프리셋이 바뀔 때 짧은 소리로 알려줍니다.";
            heading(ui, "변경 확인음", text, |ui| {
                // The layout runs from right to left.
                let modes = [
                    (CueMode::Always, "항상"),
                    (CueMode::Background, "다른 창을 볼 때만"),
                    (CueMode::Off, "끄기"),
                ];
                tabs(ui, &mut session.cue, &modes);
            });
        });
        let credits = RichText::new("오픈 소스 정보")
            .color(theme::MUTED)
            .size(12.0);
        if ui.link(credits).clicked() {
            action = Some(Action::Credits);
        }
    });
    action
}

fn check(ui: &mut Ui, view: &View, action: &mut Option<Action>) {
    card(ui, |ui| {
        let text = "설치, 장치, 프로그램별 출력까지 순서대로 확인합니다. 3초쯤 걸립니다.";
        heading(ui, "소리가 안 바뀌나요?", text, |ui| {
            let label = match view.check {
                CheckView::Running => {
                    ui.spinner();
                    return;
                }
                CheckView::Idle => "점검",
                CheckView::Done(_) => "다시 점검",
            };
            if button(ui, label, Emphasis::Primary, true).clicked() {
                *action = Some(Action::Check);
            }
        });
        let CheckView::Done(found) = &view.check else {
            return;
        };
        if let Some(remedy) = findings(ui, found) {
            *action = Some(Action::Remedy(remedy));
        }
    });
}
