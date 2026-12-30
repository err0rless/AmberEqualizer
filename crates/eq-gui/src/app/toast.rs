//! Messages that disappear by themselves.

use std::time::Duration;

use eframe::egui::{Align2, Area, Id, Label, Rect, Response, emath::TSTransform, pos2, vec2};

use super::views::{LIST, TITLE};
use super::*;
use crate::ui::chrome::GAP;
use crate::ui::glass::Look;
use crate::ui::motion::Spring;
use crate::ui::widgets::{Emphasis, button};

pub(super) const TOAST_SECONDS: f64 = 6.0;

pub(super) struct Toast {
    pub(super) text: String,
    pub(super) undo: Option<ToastUndo>,
    pub(super) until: f64,
}

pub(super) enum ToastUndo {
    /// The last edit, with the revision after it.
    Edit(Option<u64>),
    /// Id of the preset.
    Deleted(String),
}

impl App {
    pub(super) fn notify(
        &mut self,
        ctx: &Context,
        text: impl Into<String>,
        undo: Option<ToastUndo>,
    ) {
        self.toast = Some(Toast {
            text: text.into(),
            undo,
            until: ctx.input(|i| i.time) + TOAST_SECONDS,
        });
    }

    pub(super) fn report(&mut self, ctx: &Context, what: &str, result: io::Result<()>) -> bool {
        if let Err(e) = &result {
            self.notify(ctx, format!("{what}: {e}"), None);
        }
        result.is_ok()
    }

    /// A message that drops out of the upper edge.
    pub(super) fn show_toast(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let Some(toast) = self.toast.take() else {
            return;
        };
        // After another edit the button would undo that one.
        let is_done = match &toast.undo {
            Some(ToastUndo::Edit(at)) => at.is_none() || *at != self.model.revision(),
            // It is back already.
            Some(ToastUndo::Deleted(id)) => self.model.library().get(id).is_some(),
            None => false,
        };
        let window = ctx.content_rect();
        // In the graph, below the numbers, or where the title of a page has room.
        let at = if self.page == Page::Sound {
            const NUMBERS: f32 = 44.0;
            let middle = (window.left() + LIST + GAP).midpoint(window.right());
            pos2(middle, window.top() + GAP + TITLE + self.banner + NUMBERS)
        } else {
            pos2(window.center().x, window.top() + GAP)
        };
        let id = Id::new("toast");
        // It goes along when the page changes.
        let way = vec2(
            motion::lag(ctx, id.with("x"), at.x, Spring::SMOOTH),
            motion::lag(ctx, id.with("y"), at.y, Spring::SMOOTH),
        );
        let from = Rect::from_center_size(at + vec2(0.0, 6.0), vec2(80.0, 12.0));
        let shown = Area::new(id)
            .order(Order::Foreground)
            .fade_in(false)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(at)
            .show(ctx, |ui| {
                let look = Look::MENU.radius(22.0);
                motion::moved(ui, TSTransform::from_translation(way), |ui| {
                    motion::emerge(ui, id.with("drop"), Some(from), look, |ui| {
                        message(ui, &toast)
                    })
                })
            });
        let undo = shown.inner;
        let is_over = is_done || toast.until <= now || undo.as_ref().is_some_and(Response::clicked);
        if !is_over {
            ctx.request_repaint_after(Duration::from_secs_f64(toast.until - now));
            self.toast = Some(toast);
            return;
        }
        // It shrinks back from then on.
        ctx.request_repaint();
        clicks::note_change(ctx);
        if is_done || !undo.is_some_and(|undo| undo.clicked()) {
            return;
        }
        match toast.undo {
            Some(ToastUndo::Edit(_)) => self.undo(ctx),
            Some(ToastUndo::Deleted(id)) => {
                let result = self.model.restore_deleted(&id);
                self.report(ctx, tr("복원하지 못했습니다", "Couldn't restore"), result);
            }
            None => {}
        }
    }
}

/// The text of a message, and the button that takes back what it is about.
fn message(ui: &mut Ui, toast: &Toast) -> Option<Response> {
    /// In the smallest window it leaves the title of every page free.
    const WIDEST: f32 = 340.0;
    let margin = Margin {
        left: 18,
        right: if toast.undo.is_some() { 5 } else { 18 },
        top: 5,
        bottom: 5,
    };
    let frame = Frame::NONE.inner_margin(margin);
    let shown = frame.show(ui, |ui| {
        ui.set_max_width(WIDEST);
        ui.horizontal(|ui| {
            ui.set_min_height(theme::CONTROL_HEIGHT);
            let room = if toast.undo.is_some() { 100.0 } else { 0.0 };
            ui.scope(|ui| {
                ui.set_max_width(WIDEST - room);
                ui.add(Label::new(&toast.text).wrap());
            });
            let undo = toast.undo.as_ref();
            undo.map(|_| button(ui, tr("실행 취소", "Undo"), Emphasis::Normal, true))
        })
        .inner
    });
    shown.inner
}
