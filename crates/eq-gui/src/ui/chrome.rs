//! The bar that floats at the bottom of every page: the pages in the middle, and what
//! is at the ends of the sound at the sides.

use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, Rect, Response, Sense, Shape, Ui, UiBuilder,
    WidgetInfo, WidgetType, pos2, vec2,
};

use super::glass::{self, Look};
use super::icons::{Icon, paint_sized_icon};
use super::motion::{self, Spring};
use super::widgets::{Touch, elided_text, focus_ring, switch, text};
use crate::theme;

/// Between the panels and to the edges of the window.
pub const GAP: f32 = 12.0;
const HEIGHT: f32 = 56.0;
/// What the bar takes from the lower end of a page.
pub const COVERED: f32 = HEIGHT + 2.0 * GAP;
const TAB: f32 = 72.0;
/// Between the tabs and the edge of their bar.
const INSET: f32 = 4.0;

/// The places for the microphone, the tabs and the output.
pub fn places(window: Rect, tabs: usize) -> [Rect; 3] {
    let y = window.bottom() - GAP - HEIGHT..=window.bottom() - GAP;
    let width = TAB * tabs as f32 + 2.0 * INSET;
    let middle = Rect::from_center_size(
        pos2(window.center().x.round(), 0.0),
        vec2(width.round(), 0.0),
    );
    let room = middle.left() - window.left() - 2.0 * GAP;
    let side = room.min(300.0);
    let left = window.left() + GAP;
    let right = window.right() - GAP;
    [
        Rect::from_x_y_ranges(left..=left + side, y.clone()),
        Rect::from_x_y_ranges(middle.x_range(), y.clone()),
        Rect::from_x_y_ranges(right - side..=right, y),
    ]
}

/// One of them has the accent colour and lies on a drop that flows to it.
pub fn tab_bar<T: Copy + PartialEq>(
    ui: &mut Ui,
    rect: Rect,
    current: &mut T,
    tabs: &[(T, Icon, &str)],
) {
    let id = Id::new("tab bar");
    glass::panel(ui.painter(), rect, Look::BAR.radius(HEIGHT / 2.0));
    // Nothing below it can be clicked.
    ui.interact(rect, id, Sense::click_and_drag());
    let slot = ui.painter().add(Shape::Noop);
    let radius = HEIGHT / 2.0 - INSET;
    let place = |i: usize| {
        let left = rect.left() + INSET + TAB * i as f32;
        Rect::from_min_size(
            pos2(left, rect.top() + INSET),
            vec2(TAB, HEIGHT - 2.0 * INSET),
        )
    };
    let mut pressed = 0.0f32;
    for (i, &(value, icon, name)) in tabs.iter().enumerate() {
        let area = place(i);
        let response = ui.interact(area, id.with(i), Sense::click());
        if response.clicked() {
            *current = value;
        }
        let selected = *current == value;
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name)
        });
        let touch = Touch::of(ui, &response);
        if selected {
            pressed = touch.press;
        }
        let on = motion::on(ui.ctx(), id.with(("on", i)), selected, Spring::QUICK);
        let color = theme::MUTED
            .lerp_to_gamma(theme::TEXT, touch.hover)
            .lerp_to_gamma(theme::ACCENT, on);
        motion::scaled(ui, area.center(), 1.0 - 0.06 * touch.press, |ui| {
            let painter = ui.painter();
            let x = area.center().x;
            paint_sized_icon(painter, pos2(x, area.top() + 17.5), 20.0, icon, color);
            let at = pos2(x, area.top() + 37.0);
            let font = theme::semibold(11.0);
            text(painter, at, Align2::CENTER_CENTER, name, font, color);
        });
        focus_ring(ui, &response, area.shrink(2.0), radius - 2.0);
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
    let Some(selected) = tabs.iter().position(|(value, ..)| value == current) else {
        return;
    };
    let target = place(selected);
    let to_window = rect.min.to_vec2();
    let drop = motion::slide(ui.ctx(), id.with("drop"), target.translate(-to_window));
    let drop = drop.translate(to_window);
    let fill = Shape::rect_filled(drop, CornerRadius::from(radius), theme::FILL_HOVER);
    ui.painter().set(slot, fill);
    // On its way, or under the pointer, it rises and bends what it passes.
    let way = (drop.center().x - target.center().x).abs();
    let risen = (way / 14.0).min(1.0).max(pressed);
    if risen > 0.01 {
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(risen);
        let drop = drop.expand2(vec2(3.0, 5.0) * risen);
        let look = Look::LENS.radius(drop.height() / 2.0);
        glass::lens(&painter, drop, look);
    }
}

/// One end of the sound: a device and whether something is done with its sound.
pub struct End<'a> {
    pub icon: Icon,
    pub name: &'a str,
    /// What screen readers say, which may be more.
    pub label: &'a str,
    pub state: &'a str,
    pub hint: &'a str,
    /// Something keeps it from working.
    pub is_broken: bool,
    pub switch: &'a str,
    pub switch_hint: &'a str,
}

/// Returns the response of everything besides the switch.
pub fn end(ui: &mut Ui, rect: Rect, end: &End, on: &mut bool) -> Response {
    const ICON: f32 = 36.0;
    const SWITCH: f32 = 50.0;
    let radius = HEIGHT / 2.0;
    let area = Rect::from_min_max(rect.min, rect.max - vec2(SWITCH + 20.0, 0.0));
    let id = Id::new(end.switch);
    ui.interact(rect, id.with("bar"), Sense::click_and_drag());
    let response = ui.interact(area, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, end.label));
    let touch = Touch::of(ui, &response);
    let lit = motion::on(ui.ctx(), id.with("lit"), *on, Spring::QUICK);
    glass::panel(ui.painter(), rect, Look::BAR.radius(radius));
    let veil = theme::FILL.gamma_multiply(touch.hover.max(touch.press) * 0.8);
    ui.painter()
        .rect_filled(rect, CornerRadius::from(radius), veil);
    motion::scaled(ui, area.center(), 1.0 - 0.02 * touch.press, |ui| {
        let center = pos2(rect.left() + 10.0 + ICON / 2.0, rect.center().y);
        let shine = if end.is_broken {
            theme::WARNING
        } else {
            theme::ACCENT
        };
        let fill = theme::FILL_HOVER.lerp_to_gamma(shine, lit);
        let color = theme::MUTED.lerp_to_gamma(theme::ON_ACCENT, lit);
        let painter = ui.painter();
        painter.circle_filled(center, ICON / 2.0, fill);
        paint_sized_icon(painter, center, 18.0, end.icon, color);
        let left = center.x + ICON / 2.0 + 10.0;
        let width = area.right() - left;
        let line = |y: f32, text: &str, font, color: Color32| {
            elided_text(ui, pos2(left, rect.top() + y), width, text, font, color);
        };
        line(20.0, end.name, theme::semibold(13.5), theme::TEXT);
        let color = if end.is_broken && *on {
            theme::WARNING
        } else {
            theme::MUTED
        };
        line(37.5, end.state, theme::regular(12.0), color);
    });
    focus_ring(ui, &response, rect.shrink(2.0), radius - 2.0);
    let place = Rect::from_min_max(pos2(area.right() + 6.0, rect.top()), rect.max)
        .shrink2(vec2(0.0, (HEIGHT - 26.0) / 2.0));
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        switch(ui, on, end.switch).on_hover_text(end.switch_hint);
    });
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{}\n{}", end.label, end.hint))
}
