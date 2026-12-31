//! What the menu of the icon in the notification area shows. It has a window of its own.

use eframe::egui::{
    Align, Area, Context, CornerRadius, Id, Image, Order, Rect, ScrollArea, Sense, TextStyle,
    TextureHandle, Ui, UiBuilder, Vec2, ViewportId, lerp, pos2, style::ScrollAnimation, vec2,
};
use eq_core::tr;

use super::glass::{self, Look};
use super::menus;
use super::motion::{self, Spring};
use super::widgets::{SWITCH, elided_text, endless, even_button, tinted_switch};
use crate::backend::{Edge, TrayCommand};
use crate::theme;

const WIDTH: f32 = 264.0;
const MARGIN: f32 = 12.0;
const LOOK: Look = Look::PANEL.radius(18.0).small();
/// Of the window, with room for the shadow.
pub const EDGE: Edge = Edge {
    width: 16.0,
    radius: LOOK.radius + 16.0,
};
const HEAD: f32 = 30.0;
const SWITCH_ROW: f32 = 38.0;
const SWITCHES: f32 = 3.0 * SWITCH_ROW;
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
    pub is_muted: bool,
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
    /// Without the room around it.
    pub fn size(&self) -> Vec2 {
        let height = 2.0 * MARGIN + HEAD + SWITCHES + self.list_height();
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

pub struct View<'a> {
    /// Another one each time the menu opens.
    pub id: Id,
    pub logo: &'a TextureHandle,
    /// What the window covers.
    pub behind: &'a TextureHandle,
    /// The list starts at the current preset.
    pub is_new: bool,
}

/// Where the menu lies in its window.
pub fn place(ctx: &Context, menu: &Menu) -> Rect {
    let corner = ctx.content_rect().max - Vec2::splat(EDGE.width);
    Rect::from_min_max(corner - menu.size(), corner)
}

/// Fills the window. What the user picks is shown at once.
pub fn show(ctx: &Context, menu: &mut Menu, view: &View) -> Option<TrayCommand> {
    let place = place(ctx, menu);
    let area = Area::new(Id::new("tray menu"))
        .order(Order::Foreground)
        .fade_in(false)
        .fixed_pos(place.min);
    let response = area.show(ctx, |ui| {
        let (menu_rect, _) = ui.allocate_exact_size(place.size(), Sense::click_and_drag());
        ui.set_clip_rect(ctx.content_rect());
        if ctx.viewport_id() == ViewportId::ROOT {
            // A test, which has the app behind it.
            glass::capture(ui.painter());
        } else {
            glass::put_on(ui.painter(), view.behind);
        }
        let t = motion::appear(ctx, view.id, Spring::SNAPPY);
        ui.multiply_opacity(t.clamp(0.0, 1.0));
        // It grows out of the icon below.
        let hinge = menu_rect.center_bottom();
        motion::scaled(ui, hinge, lerp(0.9..=1.0, t), |ui| {
            glass::panel(ui.painter(), menu_rect, LOOK);
            contents(ui, menu_rect.shrink(MARGIN), menu, view)
        })
    });
    response.inner
}

fn contents(ui: &mut Ui, mut rest: Rect, menu: &mut Menu, view: &View) -> Option<TrayCommand> {
    let mut picked = None;
    head(ui, take(&mut rest, HEAD), &menu.state, view.logo);
    if let Some(command) = switches(ui, take(&mut rest, SWITCHES), menu) {
        picked = Some(command);
    }
    let list = take(&mut rest, menu.list_height());
    if let Some(id) = presets(ui, list, menu, view.is_new) {
        menu.preset = Some(id.clone());
        picked = Some(TrayCommand::Preset(id));
    }
    buttons(ui, rest).or(picked)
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
    let switches = [
        (
            tr("이퀄라이저", "Equalizer"),
            &mut menu.equalizer,
            theme::ACCENT,
            TrayCommand::Equalizer,
        ),
        (
            tr("마이크 소음 제거", "Microphone noise removal"),
            &mut menu.microphone,
            theme::ACCENT,
            TrayCommand::Microphone,
        ),
        (
            tr("마이크 음소거", "Mute the microphone"),
            &mut menu.is_muted,
            theme::ALARM,
            TrayCommand::Mute,
        ),
    ];
    for (i, (name, on, tint, command)) in switches.into_iter().enumerate() {
        let top = rect.top() + i as f32 * SWITCH_ROW;
        let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), SWITCH_ROW));
        if i > 0 {
            let line = vec2(rect.width() - 2.0 * PADDING, 1.0);
            let line = Rect::from_center_size(row.center_top(), line);
            ui.painter().rect_filled(line, 0.0, theme::LINE);
        }
        // The words belong to the switch.
        let whole = ui.interact(row, ui.id().with(name), Sense::click());
        let inner = row.shrink2(vec2(PADDING, 0.0));
        let (font, color) = (theme::regular(13.0), theme::TEXT);
        let room = inner.width() - SWITCH.x;
        elided_text(ui, inner.left_center(), room, name, font, color);
        let place =
            Rect::from_center_size(pos2(inner.right() - SWITCH.x / 2.0, row.center().y), SWITCH);
        let was_on = *on;
        *on ^= whole.clicked();
        let builder = UiBuilder::new().id_salt(name).max_rect(place);
        ui.scope_builder(builder, |ui| tinted_switch(ui, on, name, tint));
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
