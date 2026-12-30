//! The layout shared by the pages with cards.

use eframe::egui::{
    Align, Frame, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, pos2,
    vec2,
};

use super::widgets::{Emphasis, Icon, button, paint_icon, switch};
use crate::app::check::{Finding, Verdict};
use crate::app::notices::Remedy;
use crate::theme;

const WIDTH: f32 = 720.0;

/// A scrolling column in the middle.
pub fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            let width = area.width().min(WIDTH);
            let left = area.center().x - width / 2.0;
            let column = Rect::from_min_size(pos2(left, area.top()), vec2(width, area.height()));
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                add(ui);
            });
        });
}

pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(theme::CARD_RADIUS)
        .inner_margin(Margin::symmetric(20, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            // Rows of text are as high as the text.
            ui.spacing_mut().interact_size.y = 0.0;
            add(ui);
        });
}

/// Title and explanation with controls on the right.
pub fn heading(ui: &mut Ui, title: &str, text: &str, controls: impl FnOnce(&mut Ui)) {
    let title = RichText::new(title).font(theme::semibold(15.0));
    row(ui, title, text, controls);
}

pub fn row(ui: &mut Ui, title: RichText, text: &str, controls: impl FnOnce(&mut Ui)) {
    // As high as two lines of text. The controls are centred in it.
    let size = vec2(ui.available_width(), 38.0);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        controls(ui);
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add(Label::new(title).truncate());
            note(ui, text);
        });
    });
}

/// A card with a single switch.
pub fn switch_card(ui: &mut Ui, on: &mut bool, title: &str, text: &str) {
    card(ui, |ui| {
        heading(ui, title, text, |ui| {
            switch(ui, on, &format!("{title} 사용"));
        });
    });
}

/// Small text that wraps.
pub fn note(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).color(theme::MUTED).size(13.0)).wrap());
}

/// A list of findings. Returns the remedy that was chosen.
pub fn findings(ui: &mut Ui, findings: &[Finding]) -> Option<Remedy> {
    ui.add_space(4.0);
    findings.iter().filter_map(|f| show_finding(ui, f)).last()
}

fn show_finding(ui: &mut Ui, finding: &Finding) -> Option<Remedy> {
    let mut used = None;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(remedy) = finding.remedy
                && button(ui, remedy.label(), Emphasis::Normal, true).clicked()
            {
                used = Some(remedy);
            }
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                match finding.verdict {
                    Verdict::Good => paint_icon(ui, rect, Icon::Check, theme::ACCENT),
                    Verdict::Bad => paint_icon(ui, rect, Icon::Warning, theme::WARNING),
                    Verdict::Note => paint_icon(ui, rect, Icon::Dots, theme::MUTED),
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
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
