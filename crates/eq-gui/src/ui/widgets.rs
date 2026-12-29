//! Small flat building blocks shared by all views.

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
    Warning,
    Check,
    Close,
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
        Icon::Output => {
            line(&[
                (2.5, 6.0),
                (5.0, 6.0),
                (8.5, 3.0),
                (8.5, 13.0),
                (5.0, 10.0),
                (2.5, 10.0),
                (2.5, 6.0),
            ]);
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
    Danger,
}

pub fn button(ui: &mut Ui, text: &str, emphasis: Emphasis, enabled: bool) -> Response {
    let (fill, color) = match emphasis {
        _ if !enabled => (theme::SURFACE, theme::FAINT),
        Emphasis::Primary => (theme::ACCENT, theme::ON_ACCENT),
        Emphasis::Normal => (theme::RAISED, theme::TEXT),
        Emphasis::Danger => (theme::DANGER, theme::BG),
    };
    let button = Button::new(RichText::new(text).color(color).font(theme::semibold(13.0)))
        .corner_radius(theme::RADIUS)
        .min_size(vec2(0.0, theme::CONTROL_HEIGHT));
    // Filled buttons keep their colour, normal ones get the hover shade.
    let button = match emphasis {
        Emphasis::Normal if enabled => button,
        _ => button.fill(fill),
    };
    ui.add_enabled(enabled, button)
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
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(13),
            Stroke::new(1.5, theme::ACCENT),
            egui::StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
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
