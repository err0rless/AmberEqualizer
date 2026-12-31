//! Controls shared by all views.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, DragValue, Event, EventFilter, FontId,
    Galley, Id, Key, Layout, Mesh, MouseWheelUnit, Painter, Pos2, Rect, Response, ScrollArea,
    Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
    layers::ShapeIdx, lerp, pos2, vec2,
};
use eq_audio::Level;
use eq_core::tr;

use super::glass::{self, Look};
pub use super::icons::{Icon, paint_icon, paint_sized_icon};
use super::motion::{self, Spring};
use crate::theme;

/// How far the pointer is with a control, 0 to 1 each.
#[derive(Clone, Copy, Default)]
pub struct Touch {
    pub hover: f32,
    pub press: f32,
}

impl Touch {
    pub fn of(ui: &Ui, response: &Response) -> Self {
        let on = |name: &str, is_on: bool| {
            motion::on(ui.ctx(), response.id.with(name), is_on, Spring::QUICK)
        };
        Self {
            hover: on("hover", response.hovered() && response.enabled()),
            press: on("press", response.is_pointer_button_down_on()),
        }
    }

    /// The shade of a control that lies on something else.
    pub fn fill(self) -> Color32 {
        let hovered = theme::FILL.lerp_to_gamma(theme::FILL_HOVER, self.hover);
        hovered.lerp_to_gamma(theme::FILL_PRESSED, self.press)
    }

    /// The same for one that is only visible under the pointer.
    fn veil(self) -> Color32 {
        self.fill().gamma_multiply(self.hover.max(self.press))
    }
}

/// Shows a list that scrolls. Its rows dissolve where it goes on.
pub fn endless<R>(ui: &mut Ui, list: ScrollArea, add: impl FnOnce(&mut Ui) -> R) -> R {
    /// More than the height of a row, so one is always seen on its way out.
    const FAR: f32 = 52.0;
    /// The pointer brings the scroll bar. Every row that is not cut off is clear then.
    const NEAR: f32 = 18.0;
    let (ctx, layer) = (ui.ctx().clone(), ui.layer_id());
    let start = ctx.graphics_mut(|graphics| graphics.entry(layer).next_idx());
    let output = list.show(ui, add);
    let shown = output.inner_rect;
    let above = output.state.offset.y;
    let below = output.content_size.y - shown.height() - above;
    let has_pointer = ui.rect_contains_pointer(shown);
    let near = motion::on(&ctx, output.id.with("near"), has_pointer, Spring::QUICK);
    let fade = lerp(FAR..=NEAR, near);
    let clarity = |y: f32| {
        let edge = |distance: f32, hidden: f32| {
            let whole = 1.0 - (hidden / fade).clamp(0.0, 1.0);
            (distance / fade + whole).clamp(0.0, 1.0)
        };
        edge(y - shown.top(), above) * edge(shown.bottom() - y, below)
    };
    if above.max(below) > 0.5 {
        ctx.graphics_mut(|graphics| {
            let shapes = graphics.entry(layer);
            for i in start.0..shapes.next_idx().0 {
                shapes.mutate_shape(ShapeIdx(i), |clipped| {
                    let middle = clipped.shape.visual_bounding_rect().center().y;
                    motion::thin(&mut clipped.shape, clarity(middle));
                });
            }
        });
    }
    output.inner
}

fn sense(enabled: bool) -> Sense {
    if enabled {
        Sense::click()
    } else {
        Sense::hover()
    }
}

/// Marks the keyboard focus.
pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    /// Room for what floats above the page.
    const AROUND: f32 = 88.0;
    let has_pointer = |ui: &Ui| ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
    if response.gained_focus() && !has_pointer(ui) {
        ui.scroll_to_rect(rect.expand2(vec2(0.0, AROUND)), None);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::from(radius + 2.0),
            Stroke::new(2.0, theme::ACCENT),
            StrokeKind::Outside,
        );
    }
}

/// Paints one line of text and returns its place.
pub fn text(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    text: impl ToString,
    font: FontId,
    color: Color32,
) -> Rect {
    painter.text(pos, anchor, text, font, color)
}

/// One line of text that ends with an ellipsis where the room does.
pub fn elided(ui: &Ui, text: &str, font: FontId, width: f32) -> std::sync::Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, Color32::PLACEHOLDER);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Paints such a line from `left` on, centred at that height. Returns whether something
/// did not fit.
pub fn elided_text(
    ui: &Ui,
    left: Pos2,
    width: f32,
    text: &str,
    font: FontId,
    color: Color32,
) -> bool {
    let galley = elided(ui, text, font, width);
    let is_cut = galley.elided;
    let rect = Align2::LEFT_CENTER.anchor_size(left, galley.size());
    ui.painter().galley(rect.min, galley, color);
    is_cut
}

/// Shows the whole text at the pointer if something of it did not fit.
pub fn whole_on_hover(response: Response, is_cut: bool, text: &str) -> Response {
    if is_cut {
        return response.on_hover_text(text);
    }
    response
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Emphasis {
    /// The one thing to do here.
    Primary,
    Normal,
    /// Lies on the page by itself, like a drop.
    Floating,
    /// The one thing to do about something red.
    Bright,
}

pub fn button(ui: &mut Ui, text: &str, emphasis: Emphasis, enabled: bool) -> Response {
    round_button(ui, None, text, emphasis, enabled, Vec2::ZERO)
}

/// A button that says more to screen readers than there is room for.
pub fn named_button(ui: &mut Ui, text: &str, name: &str, emphasis: Emphasis) -> Response {
    let response = button(ui, text, emphasis, true);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    response
}

/// How wide a button with this text is.
pub fn button_width(ui: &Ui, text: &str) -> f32 {
    elided(ui, text, theme::semibold(13.0), f32::INFINITY)
        .size()
        .x
        + 2.0 * BUTTON_PADDING
}

/// A large button, for the end of a dialog.
pub fn wide_button(
    ui: &mut Ui,
    text: &str,
    width: f32,
    emphasis: Emphasis,
    enabled: bool,
) -> Response {
    round_button(ui, None, text, emphasis, enabled, vec2(width, 42.0))
}

/// A button of the usual height that is at least this wide.
pub fn even_button(ui: &mut Ui, text: &str, width: f32) -> Response {
    let least = vec2(width, theme::CONTROL_HEIGHT);
    round_button(ui, None, text, Emphasis::Normal, true, least)
}

/// A button with an icon in front of the text.
pub fn labelled_icon_button(
    ui: &mut Ui,
    icon: Icon,
    text: &str,
    emphasis: Emphasis,
    enabled: bool,
) -> Response {
    round_button(ui, Some(icon), text, emphasis, enabled, Vec2::ZERO)
}

const BUTTON_PADDING: f32 = 15.0;

fn round_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    text: &str,
    emphasis: Emphasis,
    enabled: bool,
    least: Vec2,
) -> Response {
    const ICON: f32 = 22.0;
    let is_large = least.y > theme::CONTROL_HEIGHT;
    let font = theme::semibold(if is_large { 14.0 } else { 13.0 });
    let galley = elided(ui, text, font, f32::INFINITY);
    let front = if icon.is_some() { ICON } else { 0.0 };
    let content = galley.size().x + front;
    let size = vec2(content + 2.0 * BUTTON_PADDING, theme::CONTROL_HEIGHT).max(least);
    let (rect, response) = ui.allocate_exact_size(size, sense(enabled));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let touch = Touch::of(ui, &response);
    let color = match emphasis {
        _ if !enabled => theme::FAINT,
        Emphasis::Primary | Emphasis::Bright => theme::ON_ACCENT,
        Emphasis::Normal | Emphasis::Floating => theme::TEXT,
    };
    motion::scaled(ui, rect.center(), 1.0 - 0.035 * touch.press, |ui| {
        backdrop(ui, rect, emphasis, enabled, touch);
        let left = pos2(rect.center().x - content / 2.0, rect.center().y);
        if let Some(icon) = icon {
            let place = Rect::from_center_size(left + vec2(7.0, 0.0), Vec2::splat(16.0));
            paint_icon(ui.painter(), place, icon, color);
        }
        let at = left + vec2(front, -galley.size().y / 2.0);
        ui.painter().galley(at, galley, color);
    });
    focus_ring(ui, &response, rect, rect.height() / 2.0);
    response
}

/// What a round button lies on.
fn backdrop(ui: &Ui, rect: Rect, emphasis: Emphasis, enabled: bool, touch: Touch) {
    let radius = rect.height() / 2.0;
    let round = CornerRadius::from(radius);
    match emphasis {
        Emphasis::Primary | Emphasis::Bright if enabled => {
            let color = if emphasis == Emphasis::Primary {
                theme::ACCENT
            } else {
                theme::KNOB
            };
            let lit = color.lerp_to_gamma(Color32::WHITE, 0.10 * touch.hover);
            let fill = lit.lerp_to_gamma(Color32::BLACK, 0.10 * touch.press);
            ui.painter().rect_filled(rect, round, fill);
        }
        Emphasis::Floating => {
            glass::panel(ui.painter(), rect, Look::BAR.radius(radius).small());
            if enabled {
                ui.painter().rect_filled(rect, round, touch.veil());
            }
        }
        _ => {
            let fill = if enabled {
                touch.fill()
            } else {
                theme::FILL.gamma_multiply(0.6)
            };
            ui.painter().rect_filled(rect, round, fill);
        }
    }
}

/// An icon that gets a round background under the pointer.
pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> Response {
    tinted_icon_button(ui, icon, label, enabled, theme::MUTED)
}

pub fn tinted_icon_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    color: Color32,
) -> Response {
    let size = Vec2::splat(theme::CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, sense(enabled));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    let touch = Touch::of(ui, &response);
    let color = if enabled {
        color.lerp_to_gamma(theme::TEXT, touch.hover)
    } else {
        theme::FAINT.gamma_multiply(0.7)
    };
    motion::scaled(ui, rect.center(), 1.0 - 0.08 * touch.press, |ui| {
        let radius = rect.width() / 2.0;
        let painter = ui.painter();
        if enabled {
            painter.circle_filled(rect.center(), radius - 1.0, touch.veil());
        }
        paint_icon(painter, rect, icon, color);
    });
    focus_ring(ui, &response, rect.shrink(2.0), rect.height() / 2.0 - 2.0);
    response.on_hover_text(label)
}

/// Icon buttons on a common drop. Returns the one that was clicked.
pub fn tools(ui: &mut Ui, tools: &[(Icon, &str, bool)]) -> Option<usize> {
    const SIDE: f32 = theme::CONTROL_HEIGHT;
    let size = vec2(SIDE * tools.len() as f32 + 6.0, SIDE);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    glass::panel(ui.painter(), rect, Look::BAR.radius(SIDE / 2.0).small());
    let mut clicked = None;
    for (i, (icon, name, enabled)) in tools.iter().enumerate() {
        let left = rect.left() + 3.0 + i as f32 * SIDE;
        let place = Rect::from_min_size(pos2(left, rect.top()), Vec2::splat(SIDE));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
        if icon_button(&mut ui, *icon, name, *enabled).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Closes a dialog.
pub fn close_button(ui: &mut Ui, label: &str) -> Response {
    let size = Vec2::splat(30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let touch = Touch::of(ui, &response);
    motion::scaled(ui, rect.center(), 1.0 - 0.08 * touch.press, |ui| {
        let painter = ui.painter();
        painter.circle_filled(rect.center(), 15.0, touch.fill());
        let color = theme::MUTED.lerp_to_gamma(theme::TEXT, touch.hover);
        paint_sized_icon(painter, rect.center(), 13.0, Icon::Close, color);
    });
    focus_ring(ui, &response, rect, 15.0);
    response
}

/// The round end of a switch or slider. It turns into a drop while it is held.
fn knob(ui: &Ui, rect: Rect, touch: Touch, color: Color32) {
    let held = touch.press;
    let rect = rect.expand2(vec2(4.0, 3.0) * held);
    let radius = rect.height() / 2.0;
    let painter = ui.painter();
    if held < 1.0 {
        let shadow = egui::Shadow {
            offset: [0, 1],
            blur: 5,
            spread: 0,
            color: Color32::from_black_alpha(90),
        };
        let mut painter = painter.clone();
        painter.multiply_opacity(1.0 - held);
        painter.add(shadow.as_shape(rect, CornerRadius::from(radius)));
        painter.rect_filled(rect, CornerRadius::from(radius), color);
    }
    glass::lens(painter, rect, radius, held);
}

/// How often the arrow keys were pressed to the right and up while this has the focus.
/// The keys of these directions, horizontal and vertical, do not move the focus then.
pub fn arrows(ui: &Ui, id: Id, [horizontal, vertical]: [bool; 2]) -> Vec2 {
    if !ui.memory(|m| m.has_focus(id)) {
        return Vec2::ZERO;
    }
    let filter = EventFilter {
        horizontal_arrows: horizontal,
        vertical_arrows: vertical,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    let presses = |key| ui.input(|i| i.num_presses(key)) as f32;
    vec2(
        presses(Key::ArrowRight) - presses(Key::ArrowLeft),
        presses(Key::ArrowUp) - presses(Key::ArrowDown),
    )
}

/// Size of a [`switch`].
pub const SWITCH: Vec2 = vec2(50.0, 26.0);

/// An on/off switch.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    tinted_switch(ui, on, label, theme::ACCENT)
}

/// One that has this colour while it is on.
pub fn tinted_switch(ui: &mut Ui, on: &mut bool, label: &str, color: Color32) -> Response {
    const KNOB: Vec2 = vec2(30.0, 21.0);
    let (rect, mut response) = ui.allocate_exact_size(SWITCH, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, label));
    let touch = Touch::of(ui, &response);
    let t = motion::on(ui.ctx(), response.id, *on, Spring::SNAPPY);
    let track = theme::TRACK.lerp_to_gamma(color, t.clamp(0.0, 1.0));
    ui.painter()
        .rect_filled(rect, CornerRadius::from(SWITCH.y / 2.0), track);
    let edge = (SWITCH.y - KNOB.y) / 2.0 + KNOB.x / 2.0;
    let x = lerp(rect.left() + edge..=rect.right() - edge, t);
    let place = Rect::from_center_size(pos2(x, rect.center().y), KNOB);
    knob(ui, place, touch, theme::KNOB);
    focus_ring(ui, &response, rect, SWITCH.y / 2.0);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A small button that stays pressed.
pub fn chip(ui: &mut Ui, name: &str, on: bool, label: &str) -> Response {
    const PADDING: f32 = 13.0;
    const MARK: f32 = 19.0;
    let galley = elided(ui, name, theme::semibold(13.0), 240.0);
    let is_cut = galley.elided;
    let size = vec2(
        galley.size().x + MARK + 2.0 * PADDING,
        theme::CONTROL_HEIGHT - 2.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, label));
    let touch = Touch::of(ui, &response);
    let t = motion::on(ui.ctx(), response.id, on, Spring::SNAPPY).clamp(0.0, 1.0);
    let fill = touch
        .fill()
        .lerp_to_gamma(theme::ACCENT.gamma_multiply(0.24), t);
    let color = theme::MUTED.lerp_to_gamma(theme::ACCENT, t);
    motion::scaled(ui, rect.center(), 1.0 - 0.035 * touch.press, |ui| {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::from(rect.height() / 2.0), fill);
        let left = pos2(rect.left() + PADDING, rect.center().y);
        let mark = left + vec2(5.5, 0.0);
        // A plus turns into a check mark.
        paint_sized_icon(
            painter,
            mark,
            12.0,
            Icon::Plus,
            color.gamma_multiply(1.0 - t),
        );
        paint_sized_icon(painter, mark, 13.0, Icon::Check, color.gamma_multiply(t));
        let at = left + vec2(MARK, -galley.size().y / 2.0);
        painter.galley(at, galley, theme::TEXT.lerp_to_gamma(theme::ACCENT, t));
    });
    focus_ring(ui, &response, rect, rect.height() / 2.0);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    whole_on_hover(response, is_cut, name)
}

/// The user moves the control at this moment, so it must not lag behind.
pub fn is_held(ui: &Ui, response: &Response) -> bool {
    response.is_pointer_button_down_on() && !ui.input(|i| i.pointer.any_pressed())
}

/// Moves the value of a horizontal slider with the pointer and the arrow keys.
/// `snap` keeps it at allowed values.
fn drag_along(
    ui: &Ui,
    response: &mut Response,
    value: &mut f32,
    (track, range): (Rect, &RangeInclusive<f32>),
    step: f32,
    snap: impl Fn(f32) -> f32,
) {
    let before = *value;
    if let Some(pointer) = response.interact_pointer_pos() {
        *value = egui::remap(pointer.x, track.x_range(), range.clone());
    }
    *value += arrows(ui, response.id, [true, false]).x * step;
    if *value != before {
        *value = snap(*value);
        response.mark_changed();
    }
}

/// Half the width of the knob of a slider, which stays inside of it.
pub const SLIDER_INSET: f32 = 14.0;

/// A horizontal slider from 0 to 1 in percent steps. The wheel scrolls the page.
pub fn slider(ui: &mut Ui, value: &mut f32, label: &str, on: bool) -> Response {
    const KNOB: Vec2 = vec2(2.0 * SLIDER_INSET, 19.0);
    let size = vec2(ui.available_width(), 28.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let track = rect.shrink2(vec2(SLIDER_INSET, 0.0));
    let percent = |value: f32| (value.clamp(0.0, 1.0) * 100.0).round() / 100.0;
    let range = (track, &(0.0..=1.0));
    drag_along(ui, &mut response, value, range, 0.05, percent);
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value as f64, label));

    let touch = Touch::of(ui, &response);
    let held = is_held(ui, &response);
    let t = motion::glide(ui.ctx(), response.id, *value, held, Spring::SNAPPY);
    let lit = motion::on(ui.ctx(), response.id.with("on"), on, Spring::QUICK);
    let color = theme::FAINT.lerp_to_gamma(theme::ACCENT, lit);
    let x = lerp(track.x_range(), t.clamp(0.0, 1.0));
    let y = rect.center().y;
    let bar = |to: f32| Rect::from_min_max(pos2(rect.left() + 3.0, y - 3.0), pos2(to, y + 3.0));
    let painter = ui.painter();
    painter.rect_filled(bar(rect.right() - 3.0), CornerRadius::same(3), theme::TRACK);
    painter.rect_filled(bar(x), CornerRadius::same(3), color);
    let place = Rect::from_center_size(pos2(x, y), KNOB);
    knob(
        ui,
        place,
        touch,
        theme::KNOB.lerp_to_gamma(theme::MUTED, 1.0 - lit),
    );
    focus_ring(ui, &response, rect, rect.height() / 2.0);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A level meter with a handle for a threshold. What is `below` or above the handle
/// has the accent colour.
pub fn threshold_slider(
    ui: &mut Ui,
    value: &mut f32,
    range: &RangeInclusive<f32>,
    level: Option<f32>,
    below: bool,
    label: &str,
) -> Response {
    const HANDLE: Vec2 = vec2(8.0, 22.0);
    let size = vec2(ui.available_width(), theme::CONTROL_HEIGHT);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - HANDLE.x, 8.0));
    let whole = |value: f32| value.round().clamp(*range.start(), *range.end());
    drag_along(ui, &mut response, value, (track, range), 1.0, whole);
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value as f64, label));

    let touch = Touch::of(ui, &response);
    let painter = ui.painter();
    let round = CornerRadius::same(4);
    let x = |db: f32| egui::remap_clamp(db, range.clone(), track.x_range());
    let held = is_held(ui, &response);
    let at = motion::glide(ui.ctx(), response.id, x(*value), held, Spring::SNAPPY);
    painter.rect_filled(track, round, theme::TRACK);
    let end = level.map_or(track.left(), x);
    let part = |from: f32, to: f32, active: bool| {
        let clip = Rect::from_x_y_ranges(from..=to.max(from), track.y_range());
        let bar = Rect::from_x_y_ranges(track.left()..=end, track.y_range());
        let color = if active { theme::ACCENT } else { theme::FAINT };
        painter
            .with_clip_rect(clip.intersect(painter.clip_rect()))
            .rect_filled(bar, round, color);
    };
    if end > track.left() + 1.0 {
        part(track.left(), at, below);
        part(at, track.right(), !below);
    }
    let handle = Rect::from_center_size(pos2(at, rect.center().y), HANDLE)
        .expand2(vec2(1.0, 2.0) * touch.press.max(0.5 * touch.hover));
    painter.rect_filled(handle.expand(2.0), CornerRadius::same(6), theme::GLASS);
    painter.rect_filled(handle, CornerRadius::same(4), theme::KNOB);
    focus_ring(ui, &response, rect.shrink2(vec2(0.0, 4.0)), theme::RADIUS);
    response.on_hover_cursor(CursorIcon::ResizeHorizontal)
}

/// A level or progress bar, `t` from 0 to 1.
pub fn progress(ui: &mut Ui, t: f32, color: Color32) -> Response {
    let size = vec2(ui.available_width(), 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    level_bar(ui.painter(), rect, t, color);
    response
}

pub fn level_bar(painter: &Painter, rect: Rect, t: f32, color: Color32) {
    let round = CornerRadius::from(rect.height() / 2.0);
    painter.rect_filled(rect, round, theme::TRACK);
    let width = rect.width() * t.clamp(0.0, 1.0);
    // It starts as a dot that becomes visible, as nothing round is narrower than high.
    let clear = (width / rect.height()).min(1.0);
    let filled = rect.with_max_x(rect.left() + width.max(rect.height()));
    painter.rect_filled(filled, round, color.gamma_multiply(clear));
}

/// Shows that something takes a moment.
pub fn spinner(ui: &mut Ui) {
    const SPOKES: usize = 8;
    /// Of a turn by one spoke.
    const SECONDS: f64 = 0.1;
    let size = Vec2::splat(theme::CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::new(WidgetType::ProgressIndicator));
    let first = (ui.input(|i| i.time) / SECONDS) as usize;
    for i in 0..SPOKES {
        let age = (first + SPOKES - i) % SPOKES;
        let angle = i as f32 / SPOKES as f32 * std::f32::consts::TAU;
        let direction = Vec2::angled(angle);
        let color = theme::TEXT.gamma_multiply(1.0 - 0.8 * age as f32 / SPOKES as f32);
        let ends = [4.2, 8.4].map(|radius| rect.center() + direction * radius);
        ui.painter().line_segment(ends, Stroke::new(2.0, color));
    }
    let turn = std::time::Duration::from_secs_f64(SECONDS);
    ui.ctx().request_repaint_after(turn);
}

/// Two or more exclusive choices next to each other.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, current: &mut T, options: &[(T, &str)]) {
    const GAP: f32 = 3.0;
    let font = theme::semibold(13.0);
    let texts: Vec<_> = options
        .iter()
        .map(|(_, name)| elided(ui, name, font.clone(), f32::INFINITY))
        .collect();
    let widths: Vec<f32> = texts
        .iter()
        .map(|text| (text.size().x + 26.0).max(60.0))
        .collect();
    let size = vec2(
        widths.iter().sum::<f32>() + 2.0 * GAP,
        theme::CONTROL_HEIGHT,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let round = |rect: Rect| CornerRadius::from(rect.height() / 2.0);
    ui.painter().rect_filled(rect, round(rect), theme::WELL);
    let place = |i: usize| {
        let left = rect.left() + GAP + widths[..i].iter().sum::<f32>();
        Rect::from_x_y_ranges(left..=left + widths[i], rect.y_range()).shrink2(vec2(0.0, GAP))
    };
    let slot = ui.painter().add(Shape::Noop);
    for (i, ((value, name), galley)) in options.iter().zip(texts).enumerate() {
        let area = place(i);
        let response = ui.interact(area, response.id.with(i), Sense::click());
        if response.clicked() {
            *current = *value;
        }
        let selected = *current == *value;
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), selected, *name)
        });
        let touch = Touch::of(ui, &response);
        let on = motion::on(
            ui.ctx(),
            response.id.with("selected"),
            selected,
            Spring::QUICK,
        );
        let color = theme::MUTED.lerp_to_gamma(theme::TEXT, on.max(touch.hover));
        let at = area.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, color);
        focus_ring(ui, &response, area, area.height() / 2.0);
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
    if let Some(selected) = options.iter().position(|(value, _)| value == current) {
        let pill = response.id.with("pill");
        let pill = motion::slide(ui.ctx(), pill, place(selected), rect.min);
        let shape = Shape::rect_filled(pill, round(pill), theme::FILL_PRESSED);
        ui.painter().set(slot, shape);
    }
}

/// A number with its name in front. It can be dragged or typed.
pub fn field(ui: &mut Ui, name: &str, width: f32, value: DragValue) -> Response {
    let size = vec2(width, theme::CONTROL_HEIGHT);
    let (rect, response) = number(ui, size, name, value, Touch::fill);
    text(
        ui.painter(),
        rect.left_center() + vec2(12.0, 0.0),
        Align2::LEFT_CENTER,
        name,
        theme::regular(12.5),
        theme::MUTED,
    );
    response
}

/// A volume in percent that can be dragged or typed.
pub fn percent(ui: &mut Ui, level: &mut Level, name: &str) -> Response {
    // Any number that is typed ends the silence.
    let muted = level.muted;
    let mut value = if muted { 0.0 } else { level.volume * 100.0 };
    let color = if muted { theme::MUTED } else { theme::TEXT };
    let shown = DragValue::new(&mut value)
        .range(0.0..=100.0)
        .speed(0.5)
        .custom_formatter(move |value, _| match muted {
            true => tr("꺼짐", "Off").into(),
            false => format!("{value:.0}%"),
        })
        .custom_parser(|text| text.trim().trim_end_matches('%').trim_end().parse().ok());
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding.x = 6.0;
            ui.visuals_mut().override_text_color = Some(color);
            let font = theme::semibold(13.0);
            ui.style_mut().text_styles.insert(TextStyle::Button, font);
            number(ui, vec2(50.0, 28.0), name, shown, Touch::veil).1
        })
        .inner;
    if response.changed() {
        level.volume = value.round() / 100.0;
        level.muted = false;
    }
    response
}

fn number(
    ui: &mut Ui,
    size: Vec2,
    name: &str,
    value: DragValue,
    shade: fn(Touch) -> Color32,
) -> (Rect, Response) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let slot = ui.painter().add(Shape::Noop);
    let builder = UiBuilder::new()
        .max_rect(rect)
        .layout(Layout::top_down_justified(Align::Max));
    let response = ui
        .scope_builder(builder, |ui| {
            ui.spacing_mut().interact_size = size;
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
            ] {
                state.weak_bg_fill = Color32::TRANSPARENT;
                state.bg_fill = Color32::TRANSPARENT;
            }
            // Escape brings back what was there before.
            ui.add(value.update_while_editing(false))
        })
        .inner;
    let color = shade(Touch::of(ui, &response));
    let round = CornerRadius::from(theme::RADIUS);
    ui.painter()
        .set(slot, Shape::rect_filled(rect, round, color));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    focus_ring(ui, &response, rect, theme::RADIUS);
    (rect, response)
}

/// Fills the area between a curve and a horizontal line. The colour changes evenly
/// towards the line.
pub fn area(points: &[Pos2], base: f32, colors: [Color32; 2]) -> Shape {
    let mut mesh = Mesh::default();
    for (i, p) in points.iter().enumerate() {
        mesh.colored_vertex(*p, colors[0]);
        mesh.colored_vertex(pos2(p.x, base), colors[1]);
        if i > 0 {
            let n = i as u32 * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    Shape::mesh(mesh)
}

/// Mouse wheel movement in notches since the last frame.
pub fn wheel_notches(ui: &Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .map(|event| match event {
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta,
                    ..
                } => delta.y / 50.0,
                Event::MouseWheel { delta, .. } => delta.y,
                _ => 0.0,
            })
            .sum()
    })
}

/// "31", "1.2k", "16k"
pub fn short_freq(freq: f32) -> String {
    if freq < 999.5 {
        return format!("{freq:.0}");
    }
    let k = format!("{:.1}", freq / 1000.0);
    format!("{}k", k.strip_suffix(".0").unwrap_or(&k))
}

pub fn signed_db(db: f32) -> String {
    if db.abs() < 0.05 {
        "0.0".into()
    } else {
        format!("{db:+.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formats() {
        assert_eq!(short_freq(31.0), "31");
        assert_eq!(short_freq(999.7), "1k");
        assert_eq!(short_freq(1250.0), "1.2k");
        assert_eq!(short_freq(16_000.0), "16k");
        assert_eq!(signed_db(-0.04), "0.0");
        assert_eq!(signed_db(3.0), "+3.0");
        assert_eq!(signed_db(-12.25), "-12.2");
    }
}
