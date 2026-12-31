//! The bar that floats at the bottom of every page: the pages in the middle, and what
//! is at the ends of the sound at the sides.

use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, Rect, Response, Sense, Shape, Stroke, Ui,
    UiBuilder, WidgetInfo, WidgetType, lerp, pos2, vec2,
};

use super::clicks;
use super::glass::{self, Look};
use super::icons::{Icon, paint_sized_icon};
use super::motion::{self, Spring};
use super::widgets::{
    Emphasis, SWITCH, Touch, button_width, elided_text, focus_ring, named_button, switch, text,
};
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

/// One of them has the accent colour and lies on a drop that flows to it. There is
/// something new in the marked one.
pub fn tab_bar<T: Copy + PartialEq>(
    ui: &mut Ui,
    rect: Rect,
    current: &mut T,
    tabs: &[(T, Icon, &str)],
    marked: Option<T>,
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
            if marked == Some(value) {
                let at = pos2(x + 13.0, area.top() + 10.0);
                painter.circle_filled(at, 3.5, theme::ACCENT);
            }
        });
        focus_ring(ui, &response, area.shrink(2.0), radius - 2.0);
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("Ctrl+{}", i + 1));
    }
    let Some(selected) = tabs.iter().position(|(value, ..)| value == current) else {
        return;
    };
    let target = place(selected);
    let drop = motion::slide(ui.ctx(), id.with("drop"), target, rect.min);
    let fill = Shape::rect_filled(drop, CornerRadius::from(radius), theme::FILL_HOVER);
    ui.painter().set(slot, fill);
    // On its way, or under the pointer, it rises and bends what it passes.
    let way = (drop.center().x - target.center().x).abs();
    let risen = (way / 14.0).min(1.0).max(pressed);
    let drop = drop.expand2(vec2(3.0, 5.0) * risen);
    glass::lens(ui.painter(), drop, drop.height() / 2.0, risen);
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
    /// Nothing gets through at all. Takes the place of the switch.
    pub alarm: Option<Alarm<'a>>,
    pub switch: &'a str,
    pub switch_hint: &'a str,
}

/// How much red lies on the glass while there is an alarm.
pub const ALARM_COVER: f32 = 0.30;

/// The button that ends it.
pub struct Alarm<'a> {
    pub button: &'a str,
    /// For screen readers.
    pub name: &'a str,
}

/// Returns the response of everything besides the switch, and whether the alarm is to
/// be ended. The first line is the device while everything is as it should be, and
/// otherwise what is not.
pub fn end(ui: &mut Ui, rect: Rect, end: &End, on: &mut bool) -> (Response, bool) {
    const ICON: f32 = 36.0;
    let radius = HEIGHT / 2.0;
    let edge = (HEIGHT - theme::CONTROL_HEIGHT) / 2.0;
    let control = match &end.alarm {
        Some(alarm) => button_width(ui, alarm.button) + edge + 2.0,
        None => SWITCH.x + 20.0,
    };
    let area = rect.with_max_x(rect.right() - control);
    let id = Id::new(end.switch);
    ui.interact(rect, id.with("bar"), Sense::click_and_drag());
    let response = ui.interact(area, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, end.label));
    let touch = Touch::of(ui, &response);
    let flag = |name: &str, is_on: bool, spring| {
        motion::on(ui.ctx(), id.with(name), is_on, spring).clamp(0.0, 1.0)
    };
    let lit = flag("lit", *on, Spring::QUICK);
    let red = flag("red", end.alarm.is_some(), Spring::SMOOTH);
    let is_fine = *on && !end.is_broken && end.alarm.is_none();
    let fine = flag("fine", is_fine, Spring::QUICK);
    glass::panel(ui.painter(), rect, Look::BAR.radius(radius));
    let round = CornerRadius::from(radius);
    if red > 0.0 {
        // It flows out of the icon.
        let width = lerp(HEIGHT..=rect.width(), red);
        let wash = rect.with_max_x(rect.left() + width);
        let color = theme::ALARM.gamma_multiply(ALARM_COVER * (3.0 * red).min(1.0));
        ui.painter().rect_filled(wash, round, color);
    }
    let veil = theme::FILL.gamma_multiply(touch.hover.max(touch.press) * 0.8);
    ui.painter().rect_filled(rect, round, veil);
    motion::scaled(ui, area.center(), 1.0 - 0.02 * touch.press, |ui| {
        let center = pos2(rect.left() + 10.0 + ICON / 2.0, rect.center().y);
        let shine = if end.is_broken {
            theme::WARNING
        } else {
            theme::ACCENT
        };
        // An empty ring while it is off.
        let fill = Color32::TRANSPARENT
            .lerp_to_gamma(shine, lit)
            .lerp_to_gamma(theme::ALARM, red);
        let color = theme::MUTED
            .lerp_to_gamma(theme::ON_ACCENT, lit)
            .lerp_to_gamma(Color32::WHITE, red);
        let painter = ui.painter();
        painter.circle_filled(center, ICON / 2.0, fill);
        let ring = theme::FILL_PRESSED.gamma_multiply((1.0 - lit) * (1.0 - red));
        painter.circle_stroke(center, ICON / 2.0 - 0.75, Stroke::new(1.5, ring));
        paint_sized_icon(painter, center, 18.0, end.icon, color);
        let left = center.x + ICON / 2.0 + 10.0;
        let width = area.right() - left;
        // The lines change places while they cannot be seen.
        ui.multiply_opacity((2.0 * fine - 1.0).abs());
        let line = |y: f32, text: &str, font, color: Color32| {
            elided_text(ui, pos2(left, rect.top() + y), width, text, font, color);
        };
        let [first, second] = if fine > 0.5 {
            [end.name, end.state]
        } else {
            [end.state, end.name]
        };
        let is_warning = end.is_broken && *on && end.alarm.is_none();
        let color = if is_warning && fine <= 0.5 {
            theme::WARNING
        } else {
            theme::TEXT
        };
        line(20.0, first, theme::semibold(13.5), color);
        let color = theme::MUTED.lerp_to_gamma(theme::ON_ALARM, red);
        line(37.5, second, theme::regular(12.0), color);
    });
    focus_ring(ui, &response, rect.shrink(2.0), radius - 2.0);
    let mut is_ended = false;
    if let Some(alarm) = &end.alarm {
        let place = Rect::from_min_max(pos2(area.right(), rect.top()), rect.max);
        let place = place.shrink2(vec2(0.0, edge)).translate(vec2(2.0, 0.0));
        let builder = UiBuilder::new().id_salt("alarm").max_rect(place);
        ui.scope_builder(builder, |ui| {
            ui.multiply_opacity(red);
            let button = named_button(ui, alarm.button, alarm.name, Emphasis::Bright);
            is_ended = button.clicked();
            if is_ended {
                // The switch comes back below the pointer.
                clicks::note_change(ui.ctx());
            }
        });
    } else {
        let place = Rect::from_min_max(pos2(area.right() + 6.0, rect.top()), rect.max)
            .shrink2(vec2(0.0, (HEIGHT - 26.0) / 2.0));
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            switch(ui, on, end.switch).on_hover_text(end.switch_hint);
        });
    }
    let response = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{}\n{}", end.label, end.hint));
    (response, is_ended)
}
