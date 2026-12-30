//! Small flat building blocks shared by all views.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align2, Button, Color32, CornerRadius, Event, Mesh, MouseWheelUnit, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Plus,
    Dots,
    Undo,
    Redo,
    Trash,
    Import,
    Output,
    Muted,
    Warning,
    Check,
    Close,
    Mic,
    Play,
    Stop,
}

/// Draws an icon of 16 points centred in `rect`.
pub fn paint_icon(ui: &Ui, rect: Rect, icon: Icon, color: Color32) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.5, color);
    let at = |x: f32, y: f32| rect.center() + vec2(x - 8.0, y - 8.0);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        painter.add(Shape::line(points, stroke));
    };
    match icon {
        Icon::Plus => {
            line(&[(8.0, 3.0), (8.0, 13.0)]);
            line(&[(3.0, 8.0), (13.0, 8.0)]);
        }
        Icon::Dots => {
            for x in [3.5, 8.0, 12.5] {
                painter.circle_filled(at(x, 8.0), 1.4, color);
            }
        }
        Icon::Undo | Icon::Redo => {
            let flip = |x: f32| if icon == Icon::Undo { x } else { 16.0 - x };
            let arc: Vec<(f32, f32)> = (0..=12)
                .map(|i| {
                    let a = (-90.0 + 180.0 * i as f32 / 12.0).to_radians();
                    (flip(9.0 + 4.0 * a.cos()), 9.0 + 4.0 * a.sin())
                })
                .collect();
            line(&[(flip(3.0), 5.0), (flip(9.0), 5.0)]);
            line(&arc);
            line(&[(flip(9.0), 13.0), (flip(5.5), 13.0)]);
            line(&[(flip(5.8), 2.2), (flip(3.0), 5.0), (flip(5.8), 7.8)]);
        }
        Icon::Trash => {
            line(&[(3.0, 4.5), (13.0, 4.5)]);
            line(&[(6.2, 4.5), (6.2, 2.5), (9.8, 2.5), (9.8, 4.5)]);
            line(&[(4.3, 4.5), (4.9, 13.5), (11.1, 13.5), (11.7, 4.5)]);
        }
        Icon::Import => {
            line(&[(8.0, 2.5), (8.0, 10.0)]);
            line(&[(5.0, 7.2), (8.0, 10.2), (11.0, 7.2)]);
            line(&[(3.0, 10.5), (3.0, 13.5), (13.0, 13.5), (13.0, 10.5)]);
        }
        Icon::Output | Icon::Muted => {
            line(&[
                (2.5, 6.0),
                (5.0, 6.0),
                (8.5, 3.0),
                (8.5, 13.0),
                (5.0, 10.0),
                (2.5, 10.0),
                (2.5, 6.0),
            ]);
            if icon == Icon::Muted {
                line(&[(10.8, 6.0), (14.8, 10.0)]);
                line(&[(14.8, 6.0), (10.8, 10.0)]);
                return;
            }
            let arc: Vec<(f32, f32)> = (0..=8)
                .map(|i| {
                    let a = (-50.0 + 100.0 * i as f32 / 8.0).to_radians();
                    (8.5 + 4.5 * a.cos(), 8.0 + 4.5 * a.sin())
                })
                .collect();
            line(&arc);
        }
        Icon::Warning => {
            line(&[(8.0, 2.5), (14.2, 13.0), (1.8, 13.0), (8.0, 2.5)]);
            line(&[(8.0, 6.5), (8.0, 9.5)]);
            painter.circle_filled(at(8.0, 11.3), 0.9, color);
        }
        Icon::Check => line(&[(3.5, 8.5), (6.7, 11.5), (12.5, 4.8)]),
        Icon::Close => {
            line(&[(4.0, 4.0), (12.0, 12.0)]);
            line(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Mic => {
            let capsule = Rect::from_center_size(at(8.0, 5.8), vec2(5.0, 8.4));
            painter.rect_stroke(
                capsule,
                CornerRadius::same(3),
                stroke,
                egui::StrokeKind::Middle,
            );
            let arc: Vec<(f32, f32)> = (0..=12)
                .map(|i| {
                    let a = (180.0 * i as f32 / 12.0).to_radians();
                    (8.0 + 4.8 * a.cos(), 7.2 + 4.6 * a.sin())
                })
                .collect();
            line(&arc);
            line(&[(8.0, 11.8), (8.0, 14.2)]);
        }
        Icon::Play => {
            let points = vec![at(5.0, 3.0), at(13.0, 8.0), at(5.0, 13.0)];
            painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Icon::Stop => {
            let square = Rect::from_center_size(rect.center(), Vec2::splat(9.0));
            painter.rect_filled(square, CornerRadius::same(2), color);
        }
    }
}

pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> Response {
    let size = Vec2::splat(theme::CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, sense(enabled));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(rect, theme::RADIUS, theme::HOVER);
    }
    let color = match (enabled, response.hovered()) {
        (false, _) => theme::TRACK,
        (true, false) => theme::MUTED,
        (true, true) => theme::TEXT,
    };
    paint_icon(ui, rect, icon, color);
    focus_ring(ui, &response, rect);
    response.on_hover_text(label)
}

fn sense(enabled: bool) -> Sense {
    if enabled {
        Sense::click()
    } else {
        Sense::hover()
    }
}

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            theme::RADIUS,
            Stroke::new(1.5, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Emphasis {
    Primary,
    Normal,
}

pub fn button(ui: &mut Ui, text: &str, emphasis: Emphasis, enabled: bool) -> Response {
    styled_button(ui, None, text, emphasis, enabled)
}

/// A button with an icon in front of the text.
pub fn labelled_icon_button(
    ui: &mut Ui,
    icon: Icon,
    text: &str,
    emphasis: Emphasis,
    enabled: bool,
) -> Response {
    styled_button(ui, Some(icon), text, emphasis, enabled)
}

fn styled_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    text: &str,
    emphasis: Emphasis,
    enabled: bool,
) -> Response {
    let (fill, color, icon_color) = match emphasis {
        _ if !enabled => (theme::SURFACE, theme::FAINT, theme::FAINT),
        Emphasis::Primary => (theme::ACCENT, theme::ON_ACCENT, theme::ON_ACCENT),
        Emphasis::Normal => (theme::RAISED, theme::TEXT, theme::ACCENT),
    };
    let text = RichText::new(text).color(color).font(theme::semibold(13.0));
    let style = |button: Button<'static>| match emphasis {
        // Filled buttons keep their colour, normal ones get the hover shade.
        Emphasis::Normal if enabled => button,
        _ => button.fill(fill),
    };
    let add = |ui: &mut Ui| match icon {
        Some(icon) => with_icon(ui, icon, icon_color, text, style),
        None => ui.add(style(control(text))),
    };
    let response = ui.add_enabled_ui(enabled, add).inner;
    outer_ring(ui, &response, theme::RADIUS);
    response
}

/// A button with the usual shape.
fn control(content: impl egui::IntoAtoms<'static>) -> Button<'static> {
    Button::new(content)
        .corner_radius(theme::RADIUS)
        .min_size(vec2(0.0, theme::CONTROL_HEIGHT))
}

/// Adds a button with an icon at its left.
fn with_icon(
    ui: &mut Ui,
    icon: Icon,
    color: Color32,
    text: RichText,
    style: impl FnOnce(Button<'static>) -> Button<'static>,
) -> Response {
    const PADDING: f32 = 13.0;
    const SIZE: f32 = 16.0;
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = PADDING;
        ui.spacing_mut().icon_spacing = 8.0;
        let room = egui::Atom::custom(egui::Id::new("icon"), Vec2::splat(SIZE));
        let response = ui.add(style(control((room, text))));
        let center = pos2(
            response.rect.left() + PADDING + SIZE / 2.0,
            response.rect.center().y,
        );
        let rect = Rect::from_center_size(center, Vec2::splat(SIZE));
        paint_icon(ui, rect, icon, color);
        response
    })
    .inner
}

/// Marks the keyboard focus around filled controls.
fn outer_ring(ui: &Ui, response: &Response, radius: impl Into<CornerRadius>) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            radius.into() + CornerRadius::same(2),
            Stroke::new(1.5, theme::ACCENT),
            egui::StrokeKind::Outside,
        );
    }
}

/// An on/off switch.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, label));
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let track = egui::lerp(
        egui::Rgba::from(theme::TRACK)..=egui::Rgba::from(theme::ACCENT),
        t,
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(11), Color32::from(track));
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    let knob = if *on { theme::ON_ACCENT } else { theme::MUTED };
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), 7.0, knob);
    outer_ring(ui, &response, CornerRadius::same(11));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small button that stays pressed.
pub fn chip(ui: &mut Ui, text: &str, on: bool, label: &str) -> Response {
    let (fill, color) = if on {
        (theme::ACCENT.gamma_multiply(0.22), theme::ACCENT)
    } else {
        (theme::RAISED, theme::MUTED)
    };
    let button = Button::new(RichText::new(text).color(color).font(theme::semibold(13.0)))
        .fill(fill)
        .corner_radius(theme::RADIUS)
        .min_size(vec2(0.0, 30.0));
    let response = ui.add(button);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, label));
    outer_ring(ui, &response, theme::RADIUS);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A device in the header. Its name may be too long for the space next to the tabs.
pub fn device_button(ui: &mut Ui, name: &str, icon: Icon, color: Color32, hint: &str) -> Response {
    let text = RichText::new(name).font(theme::regular(13.0));
    let response = with_icon(ui, icon, color, text, Button::truncate);
    response.on_hover_text(format!("{name}\n{hint}"))
}

/// Moves the value of a horizontal slider with the pointer and the arrow keys.
/// `snap` keeps it at allowed values.
fn slide(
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
    if response.has_focus() {
        let filter = egui::EventFilter {
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        ui.input(|i| {
            let presses = |key| i.num_presses(key) as f32;
            *value += (presses(egui::Key::ArrowRight) - presses(egui::Key::ArrowLeft)) * step;
        });
    }
    if *value != before {
        *value = snap(*value);
        response.mark_changed();
    }
}

/// A horizontal slider from 0 to 1 in percent steps. The wheel scrolls the page.
pub fn slider(ui: &mut Ui, value: &mut f32, label: &str, on: bool) -> Response {
    const HANDLE: f32 = 10.0;
    let size = vec2(ui.available_width(), 24.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let track = rect.shrink2(vec2(HANDLE / 2.0, 0.0));
    let percent = |value: f32| (value.clamp(0.0, 1.0) * 100.0).round() / 100.0;
    slide(
        ui,
        &mut response,
        value,
        (track, &(0.0..=1.0)),
        0.05,
        percent,
    );
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value as f64, label));

    let color = if on { theme::ACCENT } else { theme::FAINT };
    let x = egui::lerp(track.x_range(), *value);
    let y = rect.center().y;
    let bar = |to: f32| Rect::from_min_max(pos2(track.left(), y - 2.0), pos2(to, y + 2.0));
    let painter = ui.painter();
    painter.rect_filled(bar(track.right()), CornerRadius::same(2), theme::TRACK);
    painter.rect_filled(bar(x), CornerRadius::same(2), color);
    let handle = Rect::from_center_size(pos2(x, y), vec2(HANDLE, 20.0));
    painter.rect_filled(handle, CornerRadius::same(5), color);
    focus_ring(ui, &response, rect);
    response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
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
    const HANDLE: f32 = 6.0;
    let size = vec2(ui.available_width(), 24.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - HANDLE, 8.0));
    let whole = |value: f32| value.round().clamp(*range.start(), *range.end());
    slide(ui, &mut response, value, (track, range), 1.0, whole);
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value as f64, label));

    let painter = ui.painter();
    let round = CornerRadius::same(4);
    let x = |db: f32| egui::remap_clamp(db, range.clone(), track.x_range());
    let at = x(*value);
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
    let handle = Rect::from_center_size(pos2(at, rect.center().y), vec2(HANDLE, 20.0));
    painter.rect_filled(handle.expand(2.0), CornerRadius::same(5), theme::SURFACE);
    painter.rect_filled(handle, CornerRadius::same(3), theme::TEXT);
    focus_ring(ui, &response, rect);
    response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
}

/// A level or progress bar, `t` from 0 to 1.
pub fn progress(ui: &mut Ui, t: f32, color: Color32) -> Response {
    let size = vec2(ui.available_width(), 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let round = CornerRadius::same(4);
    ui.painter().rect_filled(rect, round, theme::TRACK);
    let mut filled = rect;
    filled.max.x = egui::lerp(rect.x_range(), t.clamp(0.0, 1.0));
    ui.painter().rect_filled(filled, round, color);
    response
}

/// Two or more exclusive choices next to each other.
pub fn tabs<T: Copy + PartialEq>(ui: &mut Ui, current: &mut T, options: &[(T, &str)]) {
    ui.spacing_mut().item_spacing.x = 4.0;
    for &(value, text) in options {
        let selected = *current == value;
        let color = if selected { theme::TEXT } else { theme::MUTED };
        let fill = if selected {
            theme::RAISED
        } else {
            Color32::TRANSPARENT
        };
        let text = RichText::new(text).font(theme::semibold(14.0)).color(color);
        let button = Button::new(text)
            .fill(fill)
            .corner_radius(theme::RADIUS)
            .min_size(vec2(64.0, theme::CONTROL_HEIGHT));
        if ui.add(button.selected(false)).clicked() {
            *current = value;
        }
    }
}

/// Fills the area between a curve and a horizontal line.
pub fn area(points: &[Pos2], base: f32, color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    for (i, p) in points.iter().enumerate() {
        mesh.colored_vertex(*p, color);
        mesh.colored_vertex(pos2(p.x, base), color);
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

/// Paints one line of text cut off with an ellipsis at `width`.
pub fn elided_text(
    ui: &Ui,
    left_center: Pos2,
    width: f32,
    text: &str,
    font: egui::FontId,
    color: Color32,
) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let rect = Align2::LEFT_CENTER.anchor_size(left_center, galley.size());
    ui.painter().galley(rect.min, galley, color);
    rect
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
