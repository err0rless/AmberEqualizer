//! What the menu of the icon in the notification area shows. It has a window of its own.

use eframe::egui::{
    Align, Area, Context, CornerRadius, Id, Image, Order, Rect, ScrollArea, Sense, TextStyle,
    TextureHandle, Ui, UiBuilder, Vec2, pos2, style::ScrollAnimation, vec2,
};
use eq_core::tr;

use super::menus;
use super::widgets::{elided_text, endless, even_button, switch};
use crate::backend::TrayCommand;
use crate::theme;

const WIDTH: f32 = 264.0;
const MARGIN: f32 = 12.0;
const HEAD: f32 = 30.0;
const SWITCH_ROW: f32 = 38.0;
const PRESET_ROW: f32 = 28.0;
const GAP: f32 = 10.0;
/// Of the list. A row that is cut in half shows that there are more.
const LONGEST: f32 = 6.4 * PRESET_ROW;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Menu {
    /// What can be heard right now.
    pub state: String,
    pub equalizer: bool,
    pub microphone: bool,
    /// Id of the current preset.
    pub preset: Option<String>,
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// May be empty.
    pub title: &'static str,
    /// Ids and names.
    pub presets: Vec<(String, String)>,
}

impl Menu {
    /// The window has to have this size.
    pub fn size(&self) -> Vec2 {
        let height = 2.0 * MARGIN + HEAD + 2.0 * SWITCH_ROW + self.list_height();
        let height = height + theme::CONTROL_HEIGHT + 3.0 * GAP;
        vec2(WIDTH, height)
    }

    fn list_height(&self) -> f32 {
        let height = |group: &Group| {
            let title = if group.title.is_empty() {
                0.0
            } else {
                menus::HEADING_HEIGHT
            };
            title + group.presets.len() as f32 * PRESET_ROW
        };
        let all: f32 = self.groups.iter().map(height).sum();
        all.min(LONGEST)
    }
}

/// Fills the window. What the user picks is shown at once. `is_new` lets the list start
/// at the current preset.
pub fn show(
    ctx: &Context,
    menu: &mut Menu,
    logo: &TextureHandle,
    is_new: bool,
) -> Option<TrayCommand> {
    let size = menu.size();
    let area = Area::new(Id::new("tray menu"))
        .order(Order::Foreground)
        .fade_in(false)
        .fixed_pos(ctx.content_rect().max - size);
    let response = area.show(ctx, |ui| {
        let (window, _) = ui.allocate_exact_size(size, Sense::click_and_drag());
        // The window can be a pixel larger.
        ui.painter()
            .rect_filled(window.expand(2.0), 0.0, theme::GLASS_SHEET);
        let mut picked = None;
        let mut rest = window.shrink(MARGIN);
        head(ui, take(&mut rest, HEAD), &menu.state, logo);
        if let Some(command) = switches(ui, take(&mut rest, 2.0 * SWITCH_ROW), menu) {
            picked = Some(command);
        }
        let list = take(&mut rest, menu.list_height());
        if let Some(id) = presets(ui, list, menu, is_new) {
            menu.preset = Some(id.clone());
            picked = Some(TrayCommand::Preset(id));
        }
        buttons(ui, rest).or(picked)
    });
    response.inner
}

/// Cuts a strip from the top, with the gap below it.
fn take(rest: &mut Rect, height: f32) -> Rect {
    let mut strip = *rest;
    strip.set_height(height);
    rest.min.y += height + GAP;
    strip
}

fn head(ui: &Ui, rect: Rect, state: &str, logo: &TextureHandle) {
    let picture = Rect::from_min_size(rect.min, Vec2::splat(HEAD));
    Image::new(logo).paint_at(ui, picture);
    let left = picture.right() + 9.0;
    let width = rect.right() - left;
    for (y, words, font, color) in [
        (-7.5, crate::logo::NAME, theme::semibold(14.0), theme::TEXT),
        (8.0, state, theme::regular(12.0), theme::MUTED),
    ] {
        let at = pos2(left, rect.center().y + y);
        elided_text(ui, at, width, words, font, color);
    }
}

fn switches(ui: &mut Ui, rect: Rect, menu: &mut Menu) -> Option<TrayCommand> {
    const PADDING: f32 = 12.0;
    let mut picked = None;
    ui.painter()
        .rect_filled(rect, CornerRadius::from(14.0), theme::FILL);
    let line = Rect::from_center_size(rect.center(), vec2(rect.width() - 2.0 * PADDING, 1.0));
    ui.painter().rect_filled(line, 0.0, theme::LINE);
    let (upper, lower) = rect.split_top_bottom_at_fraction(0.5);
    for (row, name, on, command) in [
        (
            upper,
            tr("이퀄라이저", "Equalizer"),
            &mut menu.equalizer,
            TrayCommand::Equalizer,
        ),
        (
            lower,
            tr("마이크 소음 제거", "Microphone noise removal"),
            &mut menu.microphone,
            TrayCommand::Microphone,
        ),
    ] {
        // The words belong to the switch.
        let whole = ui.interact(row, ui.id().with(name), Sense::click());
        let inner = row.shrink2(vec2(PADDING, 0.0));
        let (font, color) = (theme::regular(13.0), theme::TEXT);
        let room = inner.width() - 50.0;
        elided_text(ui, inner.left_center(), room, name, font, color);
        let place =
            Rect::from_center_size(pos2(inner.right() - 25.0, row.center().y), vec2(50.0, 26.0));
        let was_on = *on;
        *on ^= whole.clicked();
        let builder = UiBuilder::new().id_salt(name).max_rect(place);
        ui.scope_builder(builder, |ui| switch(ui, on, name));
        if *on != was_on {
            picked = Some(command);
        }
    }
    picked
}

/// Returns the id of the one that was picked.
fn presets(ui: &mut Ui, rect: Rect, menu: &Menu, is_new: bool) -> Option<String> {
    let mut picked = None;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().interact_size.y = PRESET_ROW;
        let font = theme::regular(13.0);
        ui.style_mut().text_styles.insert(TextStyle::Button, font);
        let list = ScrollArea::vertical().auto_shrink(false);
        endless(ui, list, |ui| {
            for group in &menu.groups {
                if !group.title.is_empty() {
                    menus::heading(ui, group.title);
                }
                for (id, name) in &group.presets {
                    let is_current = menu.preset.as_ref() == Some(id);
                    let row = menus::choice(ui, name, is_current);
                    if row.clicked() {
                        picked = Some(id.clone());
                    }
                    if is_new && is_current {
                        let still = ScrollAnimation::none();
                        ui.scroll_to_rect_animation(row.rect, Some(Align::Center), still);
                    }
                }
            }
        });
    });
    picked
}

fn buttons(ui: &mut Ui, rect: Rect) -> Option<TrayCommand> {
    let width = (rect.width() - 8.0) / 2.0;
    let mut picked = None;
    for (x, name, command) in [
        (rect.left(), tr("열기", "Open"), TrayCommand::Open),
        (rect.right() - width, tr("종료", "Quit"), TrayCommand::Quit),
    ] {
        let place = Rect::from_min_size(pos2(x, rect.top()), vec2(width, rect.height()));
        let builder = UiBuilder::new().id_salt(name).max_rect(place);
        let button = ui.scope_builder(builder, |ui| even_button(ui, name, width));
        if button.inner.clicked() {
            picked = Some(command);
        }
    }
    picked
}
