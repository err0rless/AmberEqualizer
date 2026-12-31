//! The list of presets.

use std::sync::Arc;

use eframe::egui::{
    Align2, Color32, CornerRadius, Id, Popup, Rect, RectAlign, Response, ScrollArea, Sense, Shape,
    Stroke, Tooltip, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use eq_core::{Category, Preset, Profile, tr};

use super::glass::{self, Look};
use super::menus::{context_menu, danger, item, separator, show};
use super::motion::{self, Spring};
use super::widgets::{
    Icon, Touch, elided, elided_text, endless, focus_ring, icon_button, paint_icon, text,
    whole_on_hover,
};
use crate::headphones::Correction;
use crate::model::Model;
use crate::theme;

const ROW_HEIGHT: f32 = 36.0;
const TITLE_HEIGHT: f32 = 54.0;
const INSET: f32 = 8.0;
const HEADPHONES_HEIGHT: f32 = 62.0;

/// What the user wants to do with a preset.
pub enum Action {
    Select(String),
    New,
    Import,
    Rename(String),
    Duplicate(String),
    Export(String),
    Delete(String),
    Headphones,
}

pub fn panel(
    ui: &mut Ui,
    rect: Rect,
    model: &Model,
    headphones: Option<&Correction>,
) -> Option<Action> {
    let mut action = None;
    glass::panel(ui.painter(), rect, Look::PANEL);
    // Nothing below it can be clicked.
    ui.interact(rect, Id::new("presets"), Sense::click_and_drag());
    let middle = rect.top() + TITLE_HEIGHT / 2.0 + 1.0;
    text(
        ui.painter(),
        pos2(rect.left() + 20.0, middle),
        Align2::LEFT_CENTER,
        tr("프리셋", "Presets"),
        theme::semibold(17.0),
        theme::TEXT,
    );
    let size = theme::CONTROL_HEIGHT;
    let mut right = rect.right() - 10.0;
    for (icon, name, what) in [
        (
            Icon::Plus,
            tr(
                "현재 설정을 새 프리셋으로 저장",
                "Save current settings as a new preset",
            ),
            Action::New,
        ),
        (
            Icon::Import,
            tr(
                "가져오기 (Equalizer APO, AutoEq)",
                "Import (Equalizer APO, AutoEq)",
            ),
            Action::Import,
        ),
    ] {
        let place = Rect::from_center_size(pos2(right - size / 2.0, middle), vec2(size, size));
        let builder = UiBuilder::new().max_rect(place);
        let response = ui.scope_builder(builder, |ui| icon_button(ui, icon, name, true));
        if response.inner.clicked() {
            action = Some(what);
        }
        right -= size + 2.0;
    }
    let (rect, bottom) = rect.split_top_bottom_at_y(rect.bottom() - HEADPHONES_HEIGHT);
    if headphones_row(ui, bottom, headphones, model.session.enabled) {
        action = Some(Action::Headphones);
    }
    // The scroll bar lies between the rows and the edge.
    let list = Rect::from_min_max(
        pos2(rect.left() + INSET, rect.top() + TITLE_HEIGHT),
        pos2(rect.right(), rect.bottom() - 1.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
        rows(ui, model, &mut action);
    });
    action
}

/// What applies together with every preset. What it does stands out more than the
/// model, or it would seem to choose the output. Returns whether it was clicked.
fn headphones_row(
    ui: &mut Ui,
    rect: Rect,
    headphones: Option<&Correction>,
    is_enabled: bool,
) -> bool {
    let line = Rect::from_center_size(rect.center_top(), vec2(rect.width() - 24.0, 1.0));
    ui.painter().rect_filled(line, 0.0, theme::LINE);
    let rect = rect.shrink2(vec2(INSET, 7.0));
    let response = ui.interact(rect, Id::new("headphones"), Sense::click());
    let title = tr("헤드폰 보정", "Headphone correction");
    let off;
    let note = match headphones {
        None => tr("모델에 맞춰 소리를 고르게", "Evens out their sound"),
        Some(h) if h.enabled => &h.name,
        Some(h) => {
            off = tr!("꺼짐 · {}", "Off · {}", h.name);
            &off
        }
    };
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, title);
        info.current_text_value = Some(note.into());
        info
    });
    let touch = Touch::of(ui, &response);
    let round = rect.height() / 2.0;
    let veil = theme::FILL.gamma_multiply(touch.hover.max(touch.press));
    ui.painter()
        .rect_filled(rect, CornerRadius::from(round), veil);
    let is_on = is_enabled && headphones.is_some_and(|h| h.enabled);
    let t = motion::on(ui.ctx(), response.id, is_on, Spring::QUICK);
    let place =
        Rect::from_center_size(pos2(rect.left() + round, rect.center().y), vec2(34.0, 34.0));
    let lit = theme::ACCENT.gamma_multiply(0.24);
    let fill = theme::FILL.lerp_to_gamma(lit, t);
    ui.painter().circle_filled(place.center(), 17.0, fill);
    let color = theme::MUTED.lerp_to_gamma(theme::ACCENT, t);
    paint_icon(ui.painter(), place, Icon::Correction, color);
    let left = place.right() + 10.0;
    let middle = rect.center().y;
    let arrow = Rect::from_center_size(pos2(rect.right() - 16.0, middle), vec2(16.0, 16.0));
    let hint = theme::FAINT.lerp_to_gamma(theme::TEXT, touch.hover);
    paint_icon(ui.painter(), arrow, Icon::Forward, hint);
    let room = arrow.left() - 4.0 - left;
    let at = pos2(left, middle - 8.5);
    elided_text(ui, at, room, title, theme::semibold(13.5), theme::TEXT);
    let at = pos2(left, middle + 9.0);
    let is_cut = elided_text(ui, at, room, note, theme::regular(12.0), theme::MUTED);
    focus_ring(ui, &response, rect.shrink(2.0), round - 2.0);
    whole_on_hover(response, is_cut, note).clicked()
}

/// The name of a group.
pub fn title(category: Option<Category>) -> &'static str {
    match category {
        None => "",
        Some(Category::User) => tr("내 프리셋", "My presets"),
        Some(Category::Game) => tr("게임", "Games"),
        Some(Category::Music) => tr("음악", "Music"),
    }
}

/// The preset that the list has shown last.
#[derive(Clone)]
struct Chosen {
    id: Option<String>,
    /// It may still lie at the edge.
    was_clicked: bool,
}

fn rows(ui: &mut Ui, model: &Model, action: &mut Option<Action>) {
    let place = ui.max_rect();
    let width = place.width() - INSET;
    let id = ui.id().with("rows");
    let list = ScrollArea::vertical().auto_shrink([false, false]);
    endless(ui, list, |ui| {
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing.y = 2.0;
        let top = ui.cursor().min;
        let slot = ui.painter().add(Shape::Noop);
        let mut selected = None;
        for (category, presets) in model.preset_groups() {
            section(ui, model, title(category), &presets, &mut selected, action);
        }
        // It may also be chosen by a game, the tray or an undo.
        let present = &model.session.preset_id;
        let last: Option<Chosen> = ui.data(|data| data.get_temp(id));
        let is_new = last.as_ref().is_none_or(|last| last.id != *present);
        // As long as the pointer is there, the next click would hit another row.
        let is_free = !ui.rect_contains_pointer(place) && !Popup::is_any_open(ui.ctx());
        let was_clicked = !is_new && last.is_some_and(|last| last.was_clicked);
        if let Some(rect) = selected {
            let pill = motion::slide(ui.ctx(), id.with("pill"), rect, top);
            let round = CornerRadius::from(ROW_HEIGHT / 2.0);
            let pill = Shape::rect_filled(pill, round, theme::FILL_HOVER);
            ui.painter().set(slot, pill);
            if is_new || was_clicked && is_free {
                ui.scroll_to_rect(rect.expand(ROW_HEIGHT), None);
            }
        }
        let chosen = match action {
            Some(Action::Select(id)) => Chosen {
                id: Some(id.clone()),
                was_clicked: true,
            },
            _ => Chosen {
                id: present.clone(),
                was_clicked: was_clicked && !is_free,
            },
        };
        ui.data_mut(|data| data.insert_temp(id, chosen));
    });
}

fn section(
    ui: &mut Ui,
    model: &Model,
    title: &str,
    presets: &[&Preset],
    selected: &mut Option<Rect>,
    action: &mut Option<Action>,
) {
    let mut line = |height: f32, words: &str, font| {
        let size = vec2(ui.available_width(), height);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let at = pos2(rect.left() + 12.0, rect.bottom() - 5.0);
        let place = Align2::LEFT_BOTTOM;
        text(ui.painter(), at, place, words, font, theme::MUTED);
    };
    if !title.is_empty() {
        line(32.0, title, theme::semibold(12.0));
    }
    if presets.is_empty() {
        line(
            22.0,
            tr(
                "소리를 조절한 뒤 +를 눌러 저장하세요",
                "Shape the sound, then save it with +",
            ),
            theme::regular(12.0),
        );
    }
    for preset in presets {
        let (rect, wanted) = row(ui, model, preset);
        if model.session.preset_id.as_ref() == Some(&preset.id) {
            *selected = Some(rect);
        }
        if wanted.is_some() {
            *action = wanted;
        }
    }
}

fn row(ui: &mut Ui, model: &Model, preset: &Preset) -> (Rect, Option<Action>) {
    let mut action = None;
    let selected = model.session.preset_id.as_ref() == Some(&preset.id);
    let modified = selected && model.is_modified();
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &preset.name)
    });

    // The menu button sits on top of the row, so the row is not "hovered" then.
    let hovered = ui.rect_contains_pointer(rect);
    let menu = Popup::is_id_open(ui.ctx(), menu_id(&response));
    let show_menu = preset.is_user() && (hovered || menu);

    let touch = Touch::of(ui, &response);
    let round = ROW_HEIGHT / 2.0;
    let veil = theme::FILL.gamma_multiply(touch.hover.max(touch.press));
    ui.painter()
        .rect_filled(rect, CornerRadius::from(round), veil);
    let picture = Rect::from_min_max(pos2(rect.right() - 60.0, rect.top()), rect.max);
    let left = rect.left() + 14.0;
    let color = if selected {
        theme::TEXT
    } else {
        theme::MUTED.lerp_to_gamma(theme::TEXT, 0.35 + 0.65 * touch.hover)
    };
    let font = if selected {
        theme::semibold(14.0)
    } else {
        theme::regular(14.0)
    };
    let room = picture.left() - left - if modified { 14.0 } else { 0.0 };
    let galley = elided(ui, &preset.name, font, room);
    let is_cut = galley.elided;
    let at = pos2(left, rect.center().y);
    let name = Align2::LEFT_CENTER.anchor_size(at, galley.size());
    ui.painter().galley(name.min, galley, color);
    if modified {
        let at = pos2(name.right() + 9.0, rect.center().y);
        ui.painter().circle_filled(at, 3.0, theme::WARNING);
    }
    focus_ring(ui, &response, rect.shrink(2.0), round - 2.0);

    if show_menu {
        let center = pos2(rect.right() - 20.0, rect.center().y);
        let button = Rect::from_center_size(center, vec2(30.0, 30.0));
        let dots = ui.interact(button, menu_id(&response).with("button"), Sense::click());
        let label = tr!("{} 메뉴", "Menu of {}", preset.name);
        dots.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
        let touch = Touch::of(ui, &dots);
        ui.painter().circle_filled(center, 14.0, touch.fill());
        paint_icon(ui.painter(), button, Icon::Dots, theme::TEXT);
        show(Popup::menu(&dots).id(menu_id(&response)), |ui| {
            menu_items(ui, preset, &mut action);
        });
    } else {
        let color = if selected {
            let is_heard = model.session.enabled;
            let id = response.id.with("heard");
            let lit = motion::on(ui.ctx(), id, is_heard, Spring::QUICK);
            theme::MUTED.lerp_to_gamma(theme::ACCENT, lit)
        } else {
            theme::FAINT
        };
        let place =
            Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(38.0, 18.0));
        sparkline(ui, place, &preset.id, &preset.profile, color);
    }
    context_menu(&response, |ui| menu_items(ui, preset, &mut action));
    if response.clicked() {
        action = Some(Action::Select(preset.id.clone()));
    }
    let name = Some(&*preset.name).filter(|_| is_cut);
    let description = Some(&*preset.description).filter(|text| !text.is_empty());
    let lines: Vec<&str> = name.into_iter().chain(description).collect();
    if !lines.is_empty() {
        // Next to the list, so it does not cover the other rows.
        let mut tooltip = Tooltip::for_enabled(&response);
        tooltip.popup = tooltip.popup.align(RectAlign::RIGHT).gap(INSET + 8.0);
        tooltip.show(|ui| ui.label(lines.join("\n")));
    }
    (rect, action)
}

fn menu_id(row: &Response) -> Id {
    row.id.with("menu")
}

fn menu_items(ui: &mut Ui, preset: &Preset, action: &mut Option<Action>) {
    let id = || preset.id.clone();
    if preset.is_user() && item(ui, tr("이름 변경", "Rename")).clicked() {
        *action = Some(Action::Rename(id()));
    }
    if item(ui, tr("복제", "Duplicate")).clicked() {
        *action = Some(Action::Duplicate(id()));
    }
    if item(ui, tr("내보내기", "Export")).clicked() {
        *action = Some(Action::Export(id()));
    }
    if preset.is_user() {
        separator(ui);
        if danger(ui, tr("삭제", "Delete")).clicked() {
            *action = Some(Action::Delete(id()));
        }
    }
}

const POINTS: usize = 28;

/// The heights of a small curve, from -1 to 1.
#[derive(Clone)]
struct Miniature(Profile, Arc<[f32]>);

/// Miniature of a curve. The name tells what it belongs to.
pub fn sparkline(ui: &Ui, rect: Rect, name: &str, profile: &Profile, color: Color32) {
    let id = Id::new(("miniature", name));
    let known: Option<Miniature> = ui.data(|data| data.get_temp(id));
    let known = known.filter(|m| m.0 == *profile);
    let Miniature(_, heights) = known.unwrap_or_else(|| {
        let height = |i: usize| {
            let freq = 20.0 * 1000f32.powf(i as f32 / POINTS as f32);
            (profile.response_db(freq, 48_000.0) / 9.0).clamp(-1.0, 1.0)
        };
        let fresh = Miniature(profile.clone(), (0..=POINTS).map(height).collect());
        ui.data_mut(|data| data.insert_temp(id, fresh.clone()));
        fresh
    });
    let points = heights.iter().enumerate();
    let points = points.map(|(i, height)| {
        pos2(
            rect.left() + rect.width() * i as f32 / POINTS as f32,
            rect.center().y - height * rect.height() / 2.0,
        )
    });
    let line = Shape::line(points.collect(), Stroke::new(1.6, color));
    ui.painter().add(line);
}
