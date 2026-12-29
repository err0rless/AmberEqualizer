//! Preset list.

use eframe::egui::{
    Align, Color32, CornerRadius, Layout, Popup, Rect, Response, RichText, ScrollArea, Sense,
    Shape, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use eq_core::{Category, Preset, Profile};

use super::widgets::{Icon, elided_text, focus_ring, icon_button, paint_icon};
use crate::model::{Model, NEUTRAL};
use crate::theme;

const ROW_HEIGHT: f32 = 36.0;

/// What the user wants to do with a preset.
pub enum Action {
    Select(String),
    New,
    Import,
    Rename(String),
    Duplicate(String),
    Export(String),
    Delete(String),
}

pub fn show(ui: &mut Ui, model: &Model) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("프리셋").font(theme::semibold(15.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, Icon::Plus, "현재 설정을 새 프리셋으로 저장", true).clicked()
            {
                action = Some(Action::New);
            }
            if icon_button(ui, Icon::Import, "가져오기 (Equalizer APO, AutoEq)", true).clicked()
            {
                action = Some(Action::Import);
            }
        });
    });
    ui.add_space(4.0);
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(neutral) = model.library().get(NEUTRAL)
                && let Some(a) = row(ui, model, neutral)
            {
                action = Some(a);
            }
            section(ui, model, Category::User, "내 프리셋", &mut action);
            section(ui, model, Category::Game, "게임", &mut action);
            section(ui, model, Category::Music, "음악", &mut action);
        });
    action
}

fn section(
    ui: &mut Ui,
    model: &Model,
    category: Category,
    title: &str,
    action: &mut Option<Action>,
) {
    ui.add_space(8.0);
    ui.label(
        RichText::new(title)
            .font(theme::semibold(12.0))
            .color(theme::MUTED),
    );
    ui.add_space(2.0);
    let mut empty = true;
    for preset in model.library().in_category(category) {
        if preset.id == NEUTRAL {
            continue;
        }
        empty = false;
        if let Some(a) = row(ui, model, preset) {
            *action = Some(a);
        }
    }
    if empty {
        ui.label(
            RichText::new("소리를 조절한 뒤 + 버튼으로 저장하세요")
                .small()
                .color(theme::MUTED),
        );
    }
    ui.add_space(6.0);
}

fn row(ui: &mut Ui, model: &Model, preset: &Preset) -> Option<Action> {
    let mut action = None;
    let selected = model.session.preset_id.as_ref() == Some(&preset.id);
    let modified = selected && model.is_modified();
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &preset.name)
    });

    let trailing = Rect::from_min_max(pos2(rect.right() - 52.0, rect.top()), rect.max);
    // The menu button sits on top of the row, so the row is not "hovered" then.
    let hovered = ui.rect_contains_pointer(rect);
    let menu = Popup::is_id_open(ui.ctx(), menu_id(&response));
    let show_menu = preset.is_user() && (hovered || menu);

    let fill = match (selected, hovered) {
        (true, _) => theme::RAISED,
        (false, true) => theme::RAISED.gamma_multiply(0.55),
        (false, false) => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, theme::RADIUS, fill);
    if selected {
        let mark =
            Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, 16.0));
        ui.painter()
            .rect_filled(mark, CornerRadius::same(2), theme::ACCENT);
    }
    let left = rect.left() + 14.0;
    let color = if selected { theme::TEXT } else { theme::MUTED };
    let font = if selected {
        theme::semibold(14.0)
    } else {
        theme::regular(14.0)
    };
    let name = elided_text(
        ui,
        pos2(left, rect.center().y),
        trailing.left() - left - 12.0,
        &preset.name,
        font,
        color,
    );
    if modified {
        ui.painter().circle_filled(
            pos2(name.right() + 8.0, rect.center().y),
            3.0,
            theme::WARNING,
        );
    }
    focus_ring(ui, &response, rect);

    if show_menu {
        let button =
            Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(28.0, 28.0));
        let dots = ui.interact(button, menu_id(&response).with("button"), Sense::click());
        let label = format!("{} 메뉴", preset.name);
        dots.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
        if dots.hovered() {
            ui.painter()
                .rect_filled(button, theme::RADIUS, theme::HOVER);
        }
        paint_icon(ui, button, Icon::Dots, theme::TEXT);
        Popup::menu(&dots).id(menu_id(&response)).show(|ui| {
            menu_items(ui, preset, &mut action);
        });
    } else {
        let color = if selected {
            theme::ACCENT
        } else {
            theme::FAINT
        };
        sparkline(ui, trailing.shrink2(vec2(8.0, 9.0)), &preset.profile, color);
    }
    response.context_menu(|ui| menu_items(ui, preset, &mut action));
    if response.clicked() {
        action = Some(Action::Select(preset.id.clone()));
    }
    if !preset.description.is_empty() {
        response.on_hover_text(&preset.description);
    }
    action
}

fn menu_id(row: &Response) -> eframe::egui::Id {
    row.id.with("menu")
}

fn menu_items(ui: &mut Ui, preset: &Preset, action: &mut Option<Action>) {
    ui.set_min_width(132.0);
    let id = || preset.id.clone();
    if preset.is_user() && ui.button("이름 변경").clicked() {
        *action = Some(Action::Rename(id()));
    }
    if ui.button("복제").clicked() {
        *action = Some(Action::Duplicate(id()));
    }
    if ui.button("내보내기").clicked() {
        *action = Some(Action::Export(id()));
    }
    if preset.is_user() {
        ui.separator();
        if ui
            .button(RichText::new("삭제").color(theme::DANGER))
            .clicked()
        {
            *action = Some(Action::Delete(id()));
        }
    }
}

/// Miniature of the preset's curve.
fn sparkline(ui: &Ui, rect: Rect, profile: &Profile, color: Color32) {
    const POINTS: usize = 28;
    let painter = ui.painter().with_clip_rect(rect.expand(1.0));
    let points = (0..=POINTS)
        .map(|i| {
            let t = i as f32 / POINTS as f32;
            let db = profile.response_db(20.0 * 1000f32.powf(t), 48_000.0);
            pos2(
                rect.left() + t * rect.width(),
                rect.center().y - (db / 9.0).clamp(-1.0, 1.0) * rect.height() / 2.0,
            )
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(1.5, color)));
}
