//! Colours, fonts and egui style.

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, Style, TextStyle, Theme, Vec2, Visuals,
    style::{ScrollAnimation, ScrollStyle, WidgetVisuals},
    vec2,
};

/// Behind everything. The title bar of Windows has it, too.
pub const CANVAS: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
/// Groups of rows on a page.
pub const CARD: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1c);
/// What is written into is darker than what is around it.
pub const WELL: Color32 = Color32::from_black_alpha(0x4c);
pub const TOOLTIP: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x2c);

/// Glass takes the colour of what is behind it, too.
pub const GLASS: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
pub const GLASS_SHEET: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
/// The edge of glass where the shaders do not work.
pub const RIM: Color32 = white(0x1c);

/// Controls lighten what is below them, be it glass or a card.
pub const FILL: Color32 = white(0x12);
pub const FILL_HOVER: Color32 = white(0x1e);
pub const FILL_PRESSED: Color32 = white(0x2a);
pub const LINE: Color32 = white(0x12);
pub const TRACK: Color32 = white(0x20);
/// Of sliders and switches.
pub const KNOB: Color32 = Color32::from_rgb(0xf2, 0xf0, 0xed);

pub const TEXT: Color32 = Color32::from_rgb(0xec, 0xeb, 0xe9);
pub const MUTED: Color32 = Color32::from_rgb(0xa9, 0xa6, 0xa3);
/// Too dark for text that somebody has to read.
pub const FAINT: Color32 = Color32::from_rgb(0x78, 0x75, 0x72);

pub const ACCENT: Color32 = Color32::from_rgb(0xe0, 0x8a, 0x4c);
/// The curve that is heard, where it isn't the one of the preset.
pub const HEARD: Color32 = Color32::from_rgb(0xd2, 0xcf, 0xcb);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x1f, 0x14, 0x0c);
pub const WARNING: Color32 = Color32::from_rgb(0xd6, 0xc0, 0x6c);
pub const DANGER: Color32 = Color32::from_rgb(0xe0, 0x82, 0x7c);
/// Nobody hears the user.
pub const ALARM: Color32 = Color32::from_rgb(0xdc, 0x48, 0x40);
/// Small text on glass with that colour, which leaves less contrast.
pub const ON_ALARM: Color32 = Color32::from_rgb(0xcb, 0xc9, 0xc6);

pub const CARD_RADIUS: f32 = 22.0;
/// Of fields and rows. Buttons are round.
pub const RADIUS: f32 = 11.0;
pub const CONTROL_HEIGHT: f32 = 34.0;

/// White that lets most of what is below through.
const fn white(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}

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
            (TextStyle::Name("small".into()), regular(13.0)),
        ]
        .into();
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(8.0, 8.0);
        spacing.button_padding = vec2(12.0, 6.0);
        spacing.interact_size = Vec2::new(40.0, CONTROL_HEIGHT);
        spacing.menu_margin = Margin::symmetric(12, 8);
        spacing.scroll = ScrollStyle {
            bar_width: 5.0,
            floating_width: 3.0,
            bar_inner_margin: 2.0,
            bar_outer_margin: 3.0,
            // The text colour, made faint.
            foreground_color: true,
            active_handle_opacity: 0.25,
            interact_handle_opacity: 0.4,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            ..ScrollStyle::floating()
        };
        animate(style, true);
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.35;
    });
}

/// Whether egui moves what it draws by itself: tooltips and lists that scroll.
pub fn animate(style: &mut Style, moves: bool) {
    style.animation_time = if moves { 0.12 } else { 0.0 };
    style.scroll_animation = if moves {
        ScrollAnimation::default()
    } else {
        ScrollAnimation::none()
    };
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
    let round = CornerRadius::from(RADIUS);
    let widget = |fill: Color32, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::NONE,
        corner_radius: round,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    let mut v = Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = CANVAS;
    v.window_fill = TOOLTIP;
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, RIM);
    v.window_corner_radius = round;
    v.menu_corner_radius = round;
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    v.extreme_bg_color = WELL;
    v.text_edit_bg_color = Some(WELL);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.30);
    // For the selected letters only. What has the focus gets a `focus_ring`.
    v.selection.stroke = Stroke::new(0.0, TEXT);
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
    v.widgets.noninteractive = widget(CARD, TEXT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive = widget(FILL, TEXT);
    v.widgets.hovered = widget(FILL_HOVER, TEXT);
    v.widgets.active = widget(FILL_PRESSED, TEXT);
    v.widgets.open = widget(FILL_HOVER, TEXT);
    v
}
