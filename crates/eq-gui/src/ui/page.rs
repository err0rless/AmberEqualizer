//! The layout shared by the pages with groups of rows.

use std::hash::Hash;

use eframe::egui::{
    Align, Color32, CornerRadius, Frame, Id, Label, Layout, Margin, Mesh, Painter, Rect, RichText,
    ScrollArea, Sense, Shape, Ui, UiBuilder, emath::TSTransform, pos2, vec2,
};
use eq_core::tr;

use super::chrome;
use super::clicks;
use super::motion::{self, Spring};
use super::widgets::{Emphasis, Icon, button, paint_icon, switch};
use crate::finding::{Finding, Remedy, Verdict};
use crate::theme;

const WIDTH: f32 = 720.0;
/// Between the edge of a group and what is in it.
const INSET: f32 = 20.0;

/// A scrolling column in the middle, with its title and what belongs next to it. It
/// goes on below the bar at the bottom.
pub fn column(ui: &mut Ui, title: &str, controls: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui)) {
    const EDGE: f32 = 32.0;
    let window = ui.max_rect();
    let scrolled = ScrollArea::vertical()
        // Each page has its own position.
        .id_salt(title)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            let width = (area.width() - 40.0).min(WIDTH);
            let left = (area.center().x - width / 2.0).round();
            let column = Rect::from_min_size(pos2(left, area.top()), vec2(width, area.height()));
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.add_space(10.0);
                let size = vec2(width, 44.0);
                ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                    controls(ui);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new(title).font(theme::semibold(30.0)));
                    });
                });
                add(ui);
                clicks::watch_height(ui.ctx(), Id::new("column"), ui.min_rect().height());
                ui.add_space(chrome::COVERED - 8.0);
            });
        });
    let below = window.with_min_y(window.bottom() - chrome::COVERED - 20.0);
    fade_out(ui.painter(), below, [0.0, 0.94]);
    let hidden = (scrolled.state.offset.y / EDGE).min(1.0);
    let above = window.with_max_y(window.top() + EDGE);
    fade_out(ui.painter(), above, [0.94 * hidden, 0.0]);
}

/// Covers what is below, more or less at the upper and the lower edge.
fn fade_out(painter: &Painter, rect: Rect, cover: [f32; 2]) {
    let mut mesh = Mesh::default();
    let [top, bottom] = cover.map(|share| theme::CANVAS.gamma_multiply(share));
    for (at, color) in [
        (rect.left_top(), top),
        (rect.right_top(), top),
        (rect.left_bottom(), bottom),
        (rect.right_bottom(), bottom),
    ] {
        mesh.colored_vertex(at, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Rows on a common background. The group glides when something above it takes another
/// height, and unfolds when its own one changes.
pub fn group<R>(ui: &mut Ui, name: impl Hash, add: impl FnOnce(&mut Ui) -> R) -> R {
    filled_group(ui, name, theme::CARD, add)
}

/// The same on another colour.
pub fn filled_group<R>(
    ui: &mut Ui,
    name: impl Hash,
    fill: Color32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let ctx = ui.ctx().clone();
    let id = ui.id().with(name);
    let top = ui.cursor().top();
    // Scrolling is no movement of its own.
    let way = motion::lag(
        &ctx,
        id.with("top"),
        top - ui.min_rect().top(),
        Spring::SMOOTH,
    );
    let known: Option<f32> = ctx.data(|data| data.get_temp(id));
    let height = known.map(|h| motion::follow(&ctx, id.with("height"), h, Spring::SMOOTH));
    let shift = TSTransform::from_translation(vec2(0.0, way));
    motion::moved(ui, shift, |ui| {
        let slot = ui.painter().add(Shape::Noop);
        let inner = ui.scope(|ui| {
            if let (Some(height), Some(known)) = (height, known)
                && (height - known).abs() > 0.5
            {
                let clip = ui.clip_rect();
                ui.set_clip_rect(clip.with_max_y(clip.bottom().min(top + height)));
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            // Rows of text are as high as the text.
            ui.spacing_mut().interact_size.y = 0.0;
            ui.set_width(ui.available_width());
            add(ui)
        });
        let mut rect = inner.response.rect;
        ctx.data_mut(|data| data.insert_temp(id, rect.height()));
        rect.max.y = rect.top() + height.unwrap_or(rect.height());
        let round = CornerRadius::from(theme::CARD_RADIUS);
        ui.painter()
            .set(slot, Shape::rect_filled(rect, round, fill));
        inner.inner
    })
}

/// The space of a row in a group.
pub fn cell<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::NONE
        .inner_margin(Margin::symmetric(INSET as i8, 13))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            add(ui)
        })
        .inner
}

/// A line between two rows. It starts where their text does.
pub fn separator(ui: &mut Ui, inset: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let line = rect.with_min_x(rect.left() + INSET + inset);
    ui.painter().rect_filled(line, 0.0, theme::LINE);
}

/// Names the group below.
pub fn caption(ui: &mut Ui, text: &str) {
    // Clearly closer to that group than to the one above.
    ui.add_space(14.0);
    let margin = Margin::symmetric(INSET as i8, 0);
    Frame::NONE.inner_margin(margin).show(ui, |ui| {
        let text = RichText::new(text).font(theme::semibold(13.0));
        ui.label(text.color(theme::MUTED));
    });
    ui.add_space(-4.0);
}

/// Explains the group above.
pub fn footnote(ui: &mut Ui, text: &str) {
    ui.add_space(-4.0);
    let margin = Margin::symmetric(INSET as i8, 0);
    Frame::NONE.inner_margin(margin).show(ui, |ui| {
        let text = RichText::new(text).color(theme::MUTED).size(12.5);
        ui.add(Label::new(text).wrap());
    });
}

/// Title and explanation with controls on the right.
pub fn heading(ui: &mut Ui, title: &str, text: &str, controls: impl FnOnce(&mut Ui)) {
    let title = RichText::new(title).font(theme::semibold(15.0));
    row(ui, title, text, controls);
}

pub fn row(ui: &mut Ui, title: RichText, text: &str, controls: impl FnOnce(&mut Ui)) {
    // As high as two lines of text. The controls are centred in it.
    let height = if text.is_empty() { 34.0 } else { 40.0 };
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        controls(ui);
        ui.add_space(8.0);
        if text.is_empty() {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(title).truncate());
            });
            return;
        }
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add(Label::new(title).truncate());
            note(ui, text);
        });
    });
}

/// A row with a switch.
pub fn switch_row(ui: &mut Ui, on: &mut bool, title: &str, text: &str) {
    cell(ui, |ui| {
        heading(ui, title, text, |ui| {
            switch(ui, on, &tr!("{title} 사용", "Use: {title}"));
        });
    });
}

/// Whether something works, with a button for what helps. Returns whether that was
/// clicked.
pub fn state(ui: &mut Ui, is_good: bool, text: &str, remedy: Option<&str>) -> bool {
    let size = vec2(ui.available_width(), theme::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        let clicked = remedy.is_some_and(|name| button(ui, name, Emphasis::Normal, true).clicked());
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            let (icon, color) = if is_good {
                (Icon::Check, theme::ACCENT)
            } else {
                (Icon::Warning, theme::WARNING)
            };
            paint_icon(ui.painter(), rect, icon, color);
            ui.add_space(2.0);
            ui.add(Label::new(text).wrap());
        });
        clicked
    })
    .inner
}

/// Small text that wraps.
pub fn note(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).color(theme::MUTED).size(13.0)).wrap());
}

/// A list of findings. Returns the remedy that was chosen.
pub fn findings(ui: &mut Ui, findings: &[Finding]) -> Option<Remedy> {
    let mut used = None;
    for (i, finding) in findings.iter().enumerate() {
        // Past the marks, but the first one is below a heading.
        separator(ui, if i == 0 { 0.0 } else { 32.0 });
        cell(ui, |ui| used = show_finding(ui, finding).or(used));
    }
    used
}

fn show_finding(ui: &mut Ui, finding: &Finding) -> Option<Remedy> {
    let mut used = None;
    // A single line is centred next to the button.
    let is_line = finding.text.is_empty() && finding.remedy.is_some();
    let (align, height) = if is_line {
        (Align::Center, theme::CONTROL_HEIGHT)
    } else {
        (Align::Min, 0.0)
    };
    ui.horizontal(|ui| {
        ui.set_min_height(height);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(remedy) = finding.remedy
                && button(ui, remedy.label(), Emphasis::Normal, true).clicked()
            {
                used = Some(remedy);
            }
            ui.with_layout(Layout::left_to_right(align), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(24.0, 18.0), Sense::hover());
                let place = Rect::from_min_size(rect.min, vec2(18.0, 18.0));
                let (icon, color) = match finding.verdict {
                    Verdict::Good => (Icon::Check, theme::ACCENT),
                    Verdict::Bad => (Icon::Warning, theme::WARNING),
                    Verdict::Note => (Icon::Dots, theme::MUTED),
                };
                paint_icon(ui.painter(), place, icon, color);
                if is_line {
                    ui.add(Label::new(&finding.title).wrap());
                    return;
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(&finding.title);
                    if !finding.text.is_empty() {
                        note(ui, &finding.text);
                    }
                });
            });
        });
    });
    used
}
