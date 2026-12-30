//! Menus of glass that grow out of what was clicked.

use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, Frame, Popup, Rect, RectAlign, Response, ScrollArea,
    Sense, TextStyle, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

use super::clicks;
use super::glass::Look;
use super::icons::{Icon, paint_sized_icon};
use super::motion;
use super::widgets::{Touch, elided, elided_text, endless, focus_ring, whole_on_hover};
use crate::theme;

const MARGIN: f32 = 6.0;
const GAP: f32 = 6.0;
/// Unless the style says something else.
const ITEM_HEIGHT: f32 = theme::CONTROL_HEIGHT;
pub const HEADING_HEIGHT: f32 = 26.0;
const WIDEST: f32 = 420.0;

/// A menu that a click on the button opens and closes.
pub fn menu(button: &Response, place: RectAlign, add: impl FnOnce(&mut Ui)) {
    show(Popup::menu(button).align(place), add);
}

/// A menu for the other mouse button.
pub fn context_menu(response: &Response, add: impl FnOnce(&mut Ui)) {
    show(Popup::context_menu(response), add);
}

pub fn show(popup: Popup, add: impl FnOnce(&mut Ui)) {
    let ctx = popup.ctx().clone();
    let id = popup.get_id();
    // A menu at the pointer has no place before it is open.
    let pointer = || ctx.pointer_hover_pos().map(Rect::from_pos);
    let Some(from) = popup.get_anchor_rect().or_else(pointer) else {
        return;
    };
    let longest = longest(ctx.content_rect(), from);
    // The pointer is only a point.
    let from = from.expand2((Vec2::splat(24.0) - from.size()).max(Vec2::ZERO) / 2.0);
    popup.gap(GAP).frame(Frame::NONE).show(|ui| {
        motion::emerge(ui, id.with("menu"), Some(from), Look::MENU, |ui| {
            Frame::NONE.inner_margin(MARGIN).show(ui, |ui| {
                // Not only the room of the last frame, as there may be more items now.
                ui.set_max_height(longest);
                ui.spacing_mut().item_spacing.y = 0.0;
                endless(ui, ScrollArea::vertical().max_height(longest), add);
            });
        });
    });
}

/// How high the list may be. What does not fit scrolls.
fn longest(window: Rect, from: Rect) -> f32 {
    /// The last one is faint and shows that there are more.
    const MOST_ITEMS: f32 = 12.9;
    let room = if from.is_positive() {
        // It stays above or below its button.
        (from.top() - window.top()).max(window.bottom() - from.bottom()) - GAP
    } else {
        window.height()
    };
    (room - 2.0 * MARGIN - 8.0).clamp(3.5 * ITEM_HEIGHT, MOST_ITEMS * ITEM_HEIGHT)
}

/// Something to do.
pub fn item(ui: &mut Ui, name: &str) -> Response {
    entry(ui, name, "", None, theme::TEXT)
}

/// Something to do that takes something away.
pub fn danger(ui: &mut Ui, name: &str) -> Response {
    entry(ui, name, "", None, theme::DANGER)
}

/// One of several choices.
pub fn choice(ui: &mut Ui, name: &str, is_chosen: bool) -> Response {
    noted_choice(ui, name, "", is_chosen)
}

/// One of several choices, with something about it at the end of the line.
pub fn noted_choice(ui: &mut Ui, name: &str, note: &str, is_chosen: bool) -> Response {
    entry(ui, name, note, Some(is_chosen), theme::TEXT)
}

fn entry(ui: &mut Ui, name: &str, note: &str, mark: Option<bool>, color: Color32) -> Response {
    const PADDING: f32 = 12.0;
    const MARK: f32 = 22.0;
    let label = if note.is_empty() {
        name.to_owned()
    } else {
        format!("{name} ({note})")
    };
    let note = elided(ui, note, theme::regular(12.5), WIDEST);
    // A long name makes room for it.
    let end = if note.is_empty() {
        0.0
    } else {
        note.size().x + PADDING
    };
    let font = TextStyle::Button.resolve(ui.style());
    let galley = elided(ui, name, font, WIDEST - end);
    let is_cut = galley.elided;
    let front = if mark.is_some() { MARK } else { 0.0 };
    let mut width = galley.size().x + front + end + 2.0 * PADDING;
    if !ui.is_sizing_pass() {
        width = width.max(ui.available_width());
    }
    let size = vec2(width, ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| match mark {
        Some(is_chosen) => WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, &label),
        None => WidgetInfo::labeled(WidgetType::Button, true, &label),
    });
    let touch = Touch::of(ui, &response);
    let radius = theme::RADIUS + 1.0;
    let veil = theme::FILL_HOVER.gamma_multiply(touch.hover);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::from(radius), veil);
    let left = rect.left() + PADDING;
    if mark == Some(true) {
        let at = pos2(left + 5.0, rect.center().y);
        paint_sized_icon(painter, at, 13.0, Icon::Check, theme::ACCENT);
    }
    let at = pos2(left + front, rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, color);
    let place = rect.right_center() - vec2(PADDING, 0.0);
    let at = Align2::RIGHT_CENTER.anchor_size(place, note.size()).min;
    painter.galley(at, note, theme::MUTED);
    focus_ring(ui, &response, rect.shrink(2.0), radius - 2.0);
    if response.clicked() {
        // The menu closes.
        clicks::note_change(ui.ctx());
    }
    whole_on_hover(response, is_cut, name)
}

pub fn separator(ui: &mut Ui) {
    let width = if ui.is_sizing_pass() {
        0.0
    } else {
        ui.available_width()
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 11.0), Sense::hover());
    let line = Rect::from_center_size(rect.center(), vec2(rect.width() - 24.0, 1.0));
    ui.painter().rect_filled(line, 0.0, theme::LINE);
}

/// Names the items below.
pub fn heading(ui: &mut Ui, name: &str) {
    let galley = elided(ui, name, theme::regular(12.0), WIDEST);
    let size = vec2(galley.size().x + 24.0, HEADING_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let at = pos2(rect.left() + 12.0, rect.bottom() - galley.size().y - 4.0);
    ui.painter().galley(at, galley, theme::MUTED);
}

/// A button that shows what is chosen and opens a list. `name` says what it is for.
pub fn picker(ui: &mut Ui, name: &str, chosen: &str, width: f32, add: impl FnOnce(&mut Ui)) {
    let size = vec2(width, theme::CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::ComboBox, true, name);
        info.current_text_value = Some(chosen.into());
        info
    });
    let touch = Touch::of(ui, &response);
    let radius = rect.height() / 2.0;
    ui.painter()
        .rect_filled(rect, CornerRadius::from(radius), touch.fill());
    let left = rect.left_center() + vec2(14.0, 0.0);
    let font = theme::semibold(13.0);
    let is_cut = elided_text(ui, left, width - 42.0, chosen, font, theme::TEXT);
    let at = rect.right_center() - vec2(16.0, 0.0);
    paint_sized_icon(ui.painter(), at, 13.0, Icon::Choose, theme::MUTED);
    focus_ring(ui, &response, rect, radius);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let response = whole_on_hover(response, is_cut, chosen);
    menu(&response, RectAlign::BOTTOM_START, |ui| {
        ui.set_min_width(width - 2.0 * MARGIN);
        add(ui);
    });
}
