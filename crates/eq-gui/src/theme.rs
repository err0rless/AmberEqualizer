//! Colours, fonts and egui style.

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Theme, Vec2, Visuals, style::WidgetVisuals, vec2,
};

pub const BG: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x17, 0x17, 0x17);
pub const SURFACE: Color32 = Color32::from_rgb(0x1b, 0x1b, 0x1b);
pub const RAISED: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
pub const HOVER: Color32 = Color32::from_rgb(0x31, 0x31, 0x31);
pub const LINE: Color32 = Color32::from_rgb(0x29, 0x29, 0x29);
pub const TRACK: Color32 = Color32::from_rgb(0x36, 0x36, 0x36);

pub const TEXT: Color32 = Color32::from_rgb(0xec, 0xeb, 0xe9);
pub const MUTED: Color32 = Color32::from_rgb(0xa6, 0xa3, 0xa0);
pub const FAINT: Color32 = Color32::from_rgb(0x78, 0x75, 0x72);

pub const ACCENT: Color32 = Color32::from_rgb(0xe0, 0x8a, 0x4c);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x1f, 0x14, 0x0c);
pub const WARNING: Color32 = Color32::from_rgb(0xd6, 0xc0, 0x6c);
pub const DANGER: Color32 = Color32::from_rgb(0xd8, 0x72, 0x6e);

pub const RADIUS: CornerRadius = CornerRadius::same(8);
pub const CARD_RADIUS: CornerRadius = CornerRadius::same(12);
pub const CONTROL_HEIGHT: f32 = 32.0;

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.visuals = visuals();
        style.text_styles = [
            (TextStyle::Heading, semibold(20.0)),
            (TextStyle::Body, regular(14.0)),
            (TextStyle::Button, regular(14.0)),
            (TextStyle::Small, regular(12.0)),
            (TextStyle::Monospace, regular(14.0)),
        ]
        .into();
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(8.0, 8.0);
        spacing.button_padding = vec2(12.0, 6.0);
        spacing.interact_size = Vec2::new(40.0, CONTROL_HEIGHT);
        spacing.menu_margin = Margin::same(6);
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.35;
    });
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let mut add = |name: &str, bytes: &'static [u8], families: &[FontFamily]| {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        for family in families {
            fonts
                .families
                .entry(family.clone())
                .or_default()
                .push(name.into());
        }
    };
    add(
        "regular",
        include_bytes!("../assets/fonts/Pretendard-Regular.otf"),
        &[FontFamily::Proportional, FontFamily::Monospace],
    );
    add(
        "semibold",
        include_bytes!("../assets/fonts/Pretendard-SemiBold.otf"),
        &[FontFamily::Name("semibold".into())],
    );
    fonts
}

fn visuals() -> Visuals {
    let widget = |fill: Color32, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::NONE,
        corner_radius: RADIUS,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    let mut v = Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_corner_radius = CARD_RADIUS;
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    v.extreme_bg_color = BG;
    v.text_edit_bg_color = Some(BG);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.30);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.widgets.noninteractive = widget(SURFACE, TEXT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive = widget(RAISED, TEXT);
    v.widgets.hovered = widget(HOVER, TEXT);
    v.widgets.active = widget(HOVER, TEXT);
    v.widgets.open = widget(HOVER, TEXT);
    v
}
