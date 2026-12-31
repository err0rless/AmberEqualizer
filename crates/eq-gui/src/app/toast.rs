//! Messages that disappear by themselves.

use std::time::Duration;

use eframe::egui::{
    Align2, Area, Id, Rect, Response, Sense, UiBuilder, Vec2, WidgetInfo, WidgetType,
    emath::TSTransform, pos2, vec2,
};

use super::views::{LIST, TITLE};
use super::*;
use crate::ui::chrome::GAP;
use crate::ui::glass::Look;
use crate::ui::motion::Spring;
use crate::ui::widgets::{Emphasis, Icon, button, button_width, paint_sized_icon};

pub(super) const TOAST_SECONDS: f64 = 6.0;

/// Of messages at the start, when the window still has to appear.
const FIRST_SECONDS: f64 = 15.0;
/// With and without a second line.
const HEIGHT: f32 = 52.0;
const LOW: f32 = 44.0;

pub(super) struct Toast {
    icon: Icon,
    tone: Tone,
    /// What has happened, in a few words.
    pub(super) title: String,
    /// What it means. May be empty.
    pub(super) detail: String,
    pub(super) undo: Option<ToastUndo>,
    pub(super) until: f64,
}

#[derive(Clone, Copy)]
enum Tone {
    Plain,
    /// Something is on now.
    Lit,
    Problem,
}

impl Toast {
    pub(super) fn new(icon: Icon, title: impl Into<String>) -> Self {
        Self {
            icon,
            tone: Tone::Plain,
            title: title.into(),
            detail: String::new(),
            undo: None,
            until: FIRST_SECONDS,
        }
    }

    pub(super) fn done(title: impl Into<String>) -> Self {
        Self::new(Icon::Check, title)
    }

    pub(super) fn problem(title: impl Into<String>) -> Self {
        Self {
            tone: Tone::Problem,
            ..Self::new(Icon::Warning, title)
        }
    }

    pub(super) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub(super) fn lit(mut self) -> Self {
        self.tone = Tone::Lit;
        self
    }

    pub(super) fn undo(mut self, undo: ToastUndo) -> Self {
        self.undo = Some(undo);
        self
    }
}

pub(super) enum ToastUndo {
    /// The last edit, with the revision after it.
    Edit(Option<u64>),
    /// Id of the preset.
    Deleted(String),
}

impl App {
    pub(super) fn notify(&mut self, ctx: &Context, mut toast: Toast) {
        toast.until = ctx.input(|i| i.time) + TOAST_SECONDS;
        self.toast = Some(toast);
    }

    pub(super) fn report(&mut self, ctx: &Context, what: &str, result: io::Result<()>) -> bool {
        if let Err(e) = &result {
            self.notify(ctx, Toast::problem(what).detail(e.to_string()));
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
                let look = Look::MENU.radius(HEIGHT / 2.0);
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

/// What a message is about, what it says, and the button that takes it back.
fn message(ui: &mut Ui, toast: &Toast) -> Option<Response> {
    /// In the smallest window it leaves the title of every page free.
    const WIDEST: f32 = 380.0;
    const ICON: f32 = 32.0;
    /// Around the text.
    const SPACE: f32 = 10.0;
    /// Behind the text if there is no button, as the end is round.
    const END: f32 = 20.0;
    const LEADING: f32 = 1.5;
    let undo = tr("실행 취소", "Undo");
    let has_detail = !toast.detail.is_empty();
    let least = if has_detail { HEIGHT } else { LOW };
    // The button keeps the same distance to three edges.
    let inset = (least - theme::CONTROL_HEIGHT) / 2.0;
    let button_width = toast.undo.as_ref().map(|_| button_width(ui, undo));
    let end = button_width.map_or(END, |width| SPACE + 4.0 + width + inset);
    let start = (least - ICON) / 2.0;
    let left = start + ICON + SPACE;

    let room = WIDEST - left - end;
    let lines = |text: &str, font, color| {
        ui.fonts_mut(|fonts| fonts.layout(text.into(), font, color, room))
    };
    let title = lines(&toast.title, theme::semibold(13.5), theme::TEXT);
    let detail = has_detail.then(|| lines(&toast.detail, theme::regular(12.5), theme::MUTED));
    let below = detail
        .as_ref()
        .map_or(Vec2::ZERO, |d| d.size() + vec2(0.0, LEADING));
    let text = vec2(title.size().x.max(below.x), title.size().y + below.y);
    let size = vec2(left + text.x + end, least.max(text.y + 2.0 * SPACE));

    let (rect, response) = ui.allocate_exact_size(size.ceil(), Sense::hover());
    response.widget_info(|| {
        let text = [&*toast.title, &*toast.detail].join("\n");
        WidgetInfo::labeled(WidgetType::Label, true, text.trim_end())
    });
    let (fill, color) = match toast.tone {
        Tone::Plain => (theme::FILL_HOVER, theme::TEXT),
        Tone::Lit => (theme::ACCENT, theme::ON_ACCENT),
        Tone::Problem => (theme::WARNING, theme::ON_ACCENT),
    };
    let painter = ui.painter();
    let center = pos2(rect.left() + start + ICON / 2.0, rect.center().y);
    painter.circle_filled(center, ICON / 2.0, fill);
    paint_sized_icon(painter, center, 17.0, toast.icon, color);
    let at = pos2(rect.left() + left, rect.center().y - text.y / 2.0);
    let next = at + vec2(0.0, title.size().y + LEADING);
    painter.galley(at, title, theme::TEXT);
    if let Some(detail) = detail {
        painter.galley(next, detail, theme::MUTED);
    }

    let width = button_width?;
    let size = vec2(width, theme::CONTROL_HEIGHT);
    let place = Align2::RIGHT_CENTER.align_size_within_rect(size, rect);
    let builder = UiBuilder::new().max_rect(place.translate(vec2(-inset, 0.0)));
    let button = |ui: &mut Ui| button(ui, undo, Emphasis::Normal, true);
    Some(ui.scope_builder(builder, button).inner)
}
