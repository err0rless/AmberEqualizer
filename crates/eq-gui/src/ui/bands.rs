//! Band sliders, the editor for the selected band and the preamp.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, CornerRadius, DragValue, EventFilter, Frame, Layout,
    Margin, Rect, Response, RichText, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, WidgetType,
    pos2, vec2,
};
use eq_core::{Band, FilterKind, Follower, Profile, gain_to_db, ranges};

use super::graph::{momentary, tidy_gain};
use super::widgets::{
    Emphasis, Icon, button, focus_ring, icon_button, short_freq, signed_db, switch, tabs,
    threshold_slider, wheel_notches,
};
use crate::model::Model;
use crate::theme;

pub const STRIP_HEIGHT: f32 = 184.0;
/// Always two rows, so that nothing moves when a band is selected.
pub const EDITOR_HEIGHT: f32 = 2.0 * theme::CONTROL_HEIGHT + 8.0 + 20.0;
/// Lets ten bands fit into the smallest window.
const MIN_COLUMN: f32 = 40.0;
const MAX_COLUMN: f32 = 92.0;
const LEVELS_WIDTH: f32 = 252.0;
/// Of the wheel and the arrow keys.
const STEP_DB: f32 = 0.5;

pub fn kind_name(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Peak => "주변만",
        FilterKind::LowShelf => "아래 전체",
        FilterKind::HighShelf => "위 전체",
        FilterKind::HighPass => "아래 자르기",
        FilterKind::LowPass => "위 자르기",
        FilterKind::Notch => "한 점 제거",
    }
}

fn kind_hint(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Peak => "지정한 주파수 주변만 올리거나 내립니다",
        FilterKind::LowShelf => "지정한 주파수 아래를 전체적으로 조절합니다",
        FilterKind::HighShelf => "지정한 주파수 위를 전체적으로 조절합니다",
        FilterKind::HighPass => "지정한 주파수 아래를 잘라냅니다",
        FilterKind::LowPass => "지정한 주파수 위를 잘라냅니다",
        FilterKind::Notch => "지정한 주파수만 좁게 제거합니다",
    }
}

/// Controls for the selected band.
pub fn editor(ui: &mut Ui, model: &mut Model, live: Option<&Follower>) {
    Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(theme::CARD_RADIUS)
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::CONTROL_HEIGHT);
                match model.selected_band {
                    Some(index) if index < model.session.profile.bands.len() => {
                        band_controls(ui, model, index);
                    }
                    _ => hint(ui, "점을 위로 끌면 그 소리가 커지고, 아래로 끌면 작아집니다. 휠로 범위를 넓히거나 좁힙니다."),
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_add = model.can_add_band();
                    // Next to the controls of a band there is little room.
                    let add = if model.selected_band.is_some() {
                        icon_button(ui, Icon::Plus, "조절점 추가", can_add)
                    } else {
                        button(ui, "조절점 추가", Emphasis::Normal, can_add)
                    }
                    .on_disabled_hover_text("조절점은 최대 20개입니다");
                    if add.clicked() {
                        model.add_band_in_gap();
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.set_min_height(theme::CONTROL_HEIGHT);
                let selected = model.selected_band;
                match selected.and_then(|i| model.session.profile.bands.get_mut(i)) {
                    Some(band) => {
                        let level = selected
                            .and_then(|i| live.map(|live| live.level_db(i)))
                            .filter(|_| band.is_dynamic());
                        when(ui, band, level);
                    }
                    None => hint(ui, "점을 고르면 큰 소리가 날 때만 줄이거나, 조용할 때만 키우게 할 수 있습니다."),
                }
            });
        });
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::MUTED));
}

/// Whether the gain depends on the sound, and on which level.
fn when(ui: &mut Ui, band: &mut Band, level_db: Option<f32>) {
    if !band.kind.has_gain() {
        return hint(ui, "이 종류는 소리 크기와 상관없이 항상 적용됩니다.");
    }
    let was_dynamic = band.threshold_db.is_some();
    let mut is_dynamic = was_dynamic;
    Frame::new()
        .fill(theme::BG)
        .corner_radius(theme::RADIUS)
        .show(ui, |ui| {
            let options = [(false, "항상"), (true, "소리에 따라")];
            tabs(ui, &mut is_dynamic, &options);
        });
    if is_dynamic != was_dynamic {
        band.threshold_db = is_dynamic.then_some(Band::DEFAULT_THRESHOLD);
    }
    ui.add_space(8.0);
    let raises = band.gain_db > 0.0;
    let Some(threshold) = &mut band.threshold_db else {
        return hint(ui, "소리 크기와 상관없이 항상 적용합니다.");
    };
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let text = if raises {
            "이보다 작을 때만 키웁니다"
        } else {
            "이보다 클 때만 줄입니다"
        };
        // Both texts take the same room.
        ui.allocate_ui_with_layout(
            vec2(148.0, theme::CONTROL_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(148.0);
                hint(ui, text);
            },
        );
        let value = DragValue::new(threshold)
            .range(ranges::THRESHOLD)
            .speed(0.2)
            .fixed_decimals(0)
            .suffix(" dB");
        ui.add_sized([72.0, theme::CONTROL_HEIGHT], value);
        ui.add_space(4.0);
        threshold_slider(
            ui,
            threshold,
            &ranges::THRESHOLD,
            level_db,
            raises,
            "기준 크기",
        )
        .on_hover_text("막대는 지금 이 소리의 크기입니다. 손잡이를 끌어 기준을 정합니다");
    });
}

fn band_controls(ui: &mut Ui, model: &mut Model, index: usize) {
    let mut band = model.session.profile.bands[index];
    let mut kind = band.kind;

    switch(ui, &mut band.enabled, "조절점 사용").on_hover_text("이 조절점 켜기/끄기");
    ui.add_space(4.0);
    ComboBox::from_id_salt("kind")
        .selected_text(kind_name(kind))
        .width(108.0)
        .show_ui(ui, |ui| {
            for option in FilterKind::ALL {
                ui.selectable_value(&mut kind, option, kind_name(option))
                    .on_hover_text(kind_hint(option));
            }
        });
    ui.add_space(8.0);

    let field = |ui: &mut Ui, name: &str, value: DragValue| {
        let label = ui.label(RichText::new(name).color(theme::MUTED));
        ui.add_sized([84.0, theme::CONTROL_HEIGHT], value)
            .labelled_by(label.id);
        ui.add_space(8.0);
    };
    let freq_speed = band.freq as f64 * 0.004;
    field(
        ui,
        "주파수",
        DragValue::new(&mut band.freq)
            .range(ranges::FREQ)
            .speed(freq_speed)
            .max_decimals(0)
            .suffix(" Hz"),
    );
    if band.kind.has_gain() {
        field(
            ui,
            "크기",
            DragValue::new(&mut band.gain_db)
                .range(ranges::GAIN)
                .speed(0.05)
                .fixed_decimals(1)
                .suffix(" dB"),
        );
    }
    field(
        ui,
        "좁기",
        DragValue::new(&mut band.q)
            .range(ranges::Q)
            .speed(0.01)
            .fixed_decimals(2),
    );

    model.session.profile.bands[index] = band;
    model.set_kind(index, kind);
    if icon_button(ui, Icon::Trash, "조절점 삭제 (Delete)", true).clicked() {
        model.remove_band(index);
    }
}

/// Context menu of a band.
pub fn band_menu(ui: &mut Ui, model: &mut Model, index: usize) {
    let band = &mut model.session.profile.bands[index];
    let toggle = if band.enabled {
        "조절점 끄기"
    } else {
        "조절점 켜기"
    };
    if ui.button(toggle).clicked() {
        band.enabled = !band.enabled;
    }
    if band.kind.has_gain() {
        if ui.button("크기 0으로").clicked() {
            band.gain_db = 0.0;
        }
        let (text, threshold) = match band.threshold_db {
            Some(_) => ("항상 적용", None),
            None => ("소리에 따라 적용", Some(Band::DEFAULT_THRESHOLD)),
        };
        if ui.button(text).clicked() {
            band.threshold_db = threshold;
        }
    }
    let current = band.kind;
    ui.menu_button("적용 범위", |ui| {
        for kind in FilterKind::ALL {
            if ui
                .selectable_label(kind == current, kind_name(kind))
                .clicked()
            {
                model.set_kind(index, kind);
                ui.close();
            }
        }
    });
    ui.separator();
    if ui.button("삭제").clicked() {
        model.remove_band(index);
    }
}

/// Output level display with peak decay.
pub struct LevelMeter {
    level_db: f32,
    limiting: f32,
}

impl Default for LevelMeter {
    fn default() -> Self {
        Self {
            level_db: Self::FLOOR_DB,
            limiting: 0.0,
        }
    }
}

impl LevelMeter {
    const FLOOR_DB: f32 = -60.0;

    /// Position in the meter, 0 to 1.
    pub fn level(&self) -> f32 {
        (1.0 - self.level_db / Self::FLOOR_DB).clamp(0.0, 1.0)
    }

    pub fn update(&mut self, peak: f32, limiter_gain: f32, dt: f32) {
        let fallen = self.level_db - 24.0 * dt;
        self.level_db = gain_to_db(peak).max(fallen).max(Self::FLOOR_DB);
        // Hold the indicator long enough to notice it.
        self.limiting = if limiter_gain < 0.99 {
            1.0
        } else {
            (self.limiting - dt).max(0.0)
        };
    }
}

/// All band sliders and the preamp.
pub fn strip(ui: &mut Ui, model: &mut Model, meter: &LevelMeter, live: Option<&Follower>) {
    const GAP: f32 = 12.0;
    let size = vec2(ui.available_width(), STRIP_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let split = rect.right() - LEVELS_WIDTH;
    let left = Rect::from_min_max(rect.min, pos2(split - GAP, rect.bottom()));
    let right = Rect::from_min_max(pos2(split, rect.top()), rect.max);
    for card in [left, right] {
        ui.painter()
            .rect_filled(card, theme::CARD_RADIUS, theme::SURFACE);
    }
    ui.scope_builder(UiBuilder::new().max_rect(left.shrink(8.0)), |ui| {
        band_sliders(ui, model, live);
    });
    let inner = right.shrink2(vec2(14.0, 10.0));
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        levels(ui, model, meter);
    });
}

fn band_sliders(ui: &mut Ui, model: &mut Model, live: Option<&Follower>) {
    let count = model.session.profile.bands.len();
    if count == 0 {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("조절점이 없습니다").color(theme::MUTED));
        });
        return;
    }
    let fitting = ui.available_width() / count as f32;
    let width = fitting.clamp(MIN_COLUMN, MAX_COLUMN);
    let scrolls = fitting < MIN_COLUMN;
    let height = ui.available_height() - if scrolls { 10.0 } else { 0.0 };
    // A hidden scroll bar would hide that there are more bands.
    ui.spacing_mut().scroll.dormant_handle_opacity = 0.6;
    ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let free = ui.available_width() - width * count as f32;
                ui.add_space((free / 2.0).max(0.0));
                for index in 0..count {
                    // The menu of a column can delete its band.
                    if index < model.session.profile.bands.len() {
                        band_column(ui, model, index, live, vec2(width, height));
                    }
                }
            });
        });
}

fn band_column(
    ui: &mut Ui,
    model: &mut Model,
    index: usize,
    live: Option<&Follower>,
    size: egui::Vec2,
) {
    let band = model.session.profile.bands[index];
    let selected = model.selected_band == Some(index);
    let on = model.session.enabled && band.enabled;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    let mut gain = band.gain_db;
    let track = rect.shrink2(vec2(0.0, 30.0));
    if band.kind.has_gain() {
        slider_input(ui, &response, track.height(), &GAIN, &mut gain);
    }
    if response.clicked() || response.drag_started() || gain != band.gain_db {
        model.selected_band = Some(index);
    }
    model.session.profile.bands[index].gain_db = gain;
    let name = format!("{} Hz {}", short_freq(band.freq), kind_name(band.kind));
    response.widget_info(|| WidgetInfo::slider(true, gain as f64, &name));

    let painter = ui.painter();
    if selected || response.hovered() {
        let fill = if selected {
            theme::RAISED
        } else {
            theme::RAISED.gamma_multiply(0.5)
        };
        painter.rect_filled(rect.shrink2(vec2(2.0, 0.0)), theme::RADIUS, fill);
    }
    let value = match band.kind {
        FilterKind::Notch => "제거".into(),
        kind if !kind.has_gain() => "자름".into(),
        _ => signed_db(gain),
    };
    let value_color = match (on, gain != 0.0 || !band.kind.has_gain()) {
        (false, _) => theme::FAINT,
        (true, true) => theme::TEXT,
        (true, false) => theme::MUTED,
    };
    painter.text(
        pos2(rect.center().x, rect.top() + 15.0),
        Align2::CENTER_CENTER,
        value,
        theme::semibold(12.0),
        value_color,
    );
    painter.text(
        pos2(rect.center().x, rect.bottom() - 14.0),
        Align2::CENTER_CENTER,
        short_freq(band.freq),
        theme::regular(12.0),
        if on { theme::MUTED } else { theme::FAINT },
    );
    let handle = band.kind.has_gain().then(|| position(gain, ranges::GAIN));
    paint_slider(ui, track, handle, 0.5, slider_color(on));
    if band.is_dynamic() {
        // The part of the gain that applies at the moment stays bright.
        let now = momentary(&model.session.profile.bands[index], index, live).gain_db;
        let y = |gain: f32| egui::lerp(track.bottom()..=track.top(), position(gain, ranges::GAIN));
        let edge = y(gain) + if gain > 0.0 { 5.0 } else { -5.0 };
        let idle = Rect::from_two_pos(
            pos2(track.center().x - 2.0, y(now)),
            pos2(track.center().x + 2.0, edge),
        );
        if (y(now) - edge) * gain > 0.0 {
            ui.painter().rect_filled(idle, 0.0, theme::FAINT);
        }
    }
    focus_ring(ui, &response, rect.shrink(2.0));

    if response.secondary_clicked() {
        model.selected_band = Some(index);
    }
    response.context_menu(|ui| band_menu(ui, model, index));
}

/// How a slider changes its value.
struct Steps {
    range: RangeInclusive<f32>,
    /// Of the wheel and the arrow keys.
    step: f32,
    round: fn(f32) -> f32,
}

const GAIN: Steps = Steps {
    range: ranges::GAIN,
    step: STEP_DB,
    round: tidy_gain,
};
const PREAMP: Steps = Steps {
    range: ranges::PREAMP,
    ..GAIN
};
const PERCENT: Steps = Steps {
    range: 0.0..=100.0,
    step: 5.0,
    round: f32::round,
};

/// Relative dragging, wheel, arrow keys and double click to reset.
fn slider_input(ui: &Ui, response: &Response, height: f32, steps: &Steps, value: &mut f32) {
    let Steps { range, step, round } = steps;
    let id = response.id.with("raw");
    if response.drag_started_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(id, *value));
    }
    let span = range.end() - range.start();
    if response.dragged_by(egui::PointerButton::Primary) {
        // The exact position is kept aside, the setting gets the rounded value.
        let raw = ui.data(|d| d.get_temp(id)).unwrap_or(*value);
        let raw = raw - response.drag_delta().y / height * span;
        ui.data_mut(|d| d.insert_temp(id, raw));
        *value = round(raw);
    }
    if response.double_clicked() {
        *value = 0.0;
    }
    if response.hovered() {
        *value += wheel_notches(ui) * step;
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        ui.input(|i| {
            *value += i.num_presses(egui::Key::ArrowUp) as f32 * step;
            *value -= i.num_presses(egui::Key::ArrowDown) as f32 * step;
        });
    }
    *value = value.clamp(*range.start(), *range.end());
}

fn slider_color(on: bool) -> Color32 {
    if on { theme::ACCENT } else { theme::FAINT }
}

/// Vertical slider. `t` is the position from the bottom, the bar starts at
/// `origin`.
fn paint_slider(ui: &Ui, rect: Rect, t: Option<f32>, origin: f32, color: Color32) {
    let painter = ui.painter();
    let x = rect.center().x;
    let round = CornerRadius::same(2);
    let y = |t: f32| egui::lerp(rect.bottom()..=rect.top(), t);
    let bar = |from: f32, to: f32| {
        Rect::from_min_max(pos2(x - 2.0, from.min(to)), pos2(x + 2.0, from.max(to)))
    };
    painter.rect_filled(bar(rect.top(), rect.bottom()), round, theme::TRACK);
    let Some(t) = t else { return };
    painter.rect_filled(bar(y(origin), y(t)), round, color);
    let handle = Rect::from_center_size(pos2(x, y(t)), vec2(20.0, 10.0));
    painter.rect_filled(handle, CornerRadius::same(5), color);
}

/// Position of a value in its range, 0 to 1.
fn position(gain: f32, range: RangeInclusive<f32>) -> f32 {
    ((gain - range.start()) / (range.end() - range.start())).clamp(0.0, 1.0)
}

/// Preamp, leveling and the output meter.
fn levels(ui: &mut Ui, model: &mut Model, meter: &LevelMeter) {
    let rect = ui.max_rect();
    let column = |i: f32, width: f32| {
        let left = rect.left() + rect.width() * i;
        Rect::from_x_y_ranges(left..=left + rect.width() * width, rect.y_range())
    };
    preamp(ui, model, column(0.0, 0.38));
    leveling(ui, model, column(0.38, 0.38));
    output_meter(ui, meter, column(0.76, 0.24));
}

/// Texts above and below a column, returns the space in between.
fn labelled(ui: &Ui, rect: Rect, title: &str, value: &str) -> Rect {
    let x = rect.center().x;
    let text = |y: f32, text: &str, font, color| {
        ui.painter()
            .text(pos2(x, y), Align2::CENTER_CENTER, text, font, color);
    };
    text(rect.top() + 10.0, title, theme::regular(12.0), theme::MUTED);
    text(
        rect.bottom() - 10.0,
        value,
        theme::semibold(12.0),
        theme::TEXT,
    );
    rect.shrink2(vec2(0.0, 28.0))
}

fn preamp(ui: &mut Ui, model: &mut Model, rect: Rect) {
    let enabled = model.session.enabled;
    let profile = &mut model.session.profile;
    let effective = profile.effective_preamp_db();
    let value = format!("{} dB", signed_db(effective));
    let mut body = labelled(ui, rect, "전체 음량", &value);

    let row = Rect::from_min_max(body.min, pos2(body.right(), body.top() + 22.0));
    body.min.y = row.bottom() + 12.0;
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(row.shrink2(vec2(2.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if switch(ui, &mut profile.auto_preamp, "전체 음량 자동").changed() {
                // Continue from the automatic value instead of jumping.
                profile.preamp_db = (effective * 10.0).floor() / 10.0;
            }
            ui.label(RichText::new("자동").small().color(theme::MUTED));
        },
    )
    .response
    .on_hover_text("올린 만큼 전체 음량을 낮춰 소리가 깨지지 않게 합니다");

    if profile.auto_preamp {
        let response = ui.interact(body, ui.id().with("preamp"), Sense::hover());
        if effective == 0.0 {
            return;
        }
        for (i, line) in ["깨짐을 막으려고", "낮췄습니다"].into_iter().enumerate() {
            ui.painter().text(
                body.center() + vec2(0.0, (i as f32 - 0.5) * 16.0),
                Align2::CENTER_CENTER,
                line,
                theme::regular(12.0),
                theme::MUTED,
            );
        }
        response.on_hover_text(
            "키운 소리가 한계를 넘지 않게 전체를 낮췄습니다. 작게 들리면 Windows 볼륨을 올리세요.",
        );
        return;
    }
    let response = ui.interact(body, ui.id().with("preamp"), Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::slider(true, effective as f64, "전체 음량"));
    let mut gain = effective;
    slider_input(ui, &response, body.height(), &PREAMP, &mut gain);
    profile.preamp_db = gain;
    let safe = Profile {
        auto_preamp: true,
        ..profile.clone()
    };
    let too_loud = gain > safe.effective_preamp_db() + 0.05;
    let color = match (enabled, too_loud) {
        (false, _) => theme::FAINT,
        (true, true) => theme::WARNING,
        (true, false) => theme::ACCENT,
    };
    paint_slider(
        ui,
        body,
        Some(position(gain, ranges::PREAMP)),
        position(0.0, ranges::PREAMP),
        color,
    );
    focus_ring(ui, &response, body);
    if too_loud {
        response.on_hover_text("큰 소리가 깨질 수 있습니다. 낮추거나 자동으로 두세요.");
    }
}

fn leveling(ui: &mut Ui, model: &mut Model, rect: Rect) {
    let enabled = model.session.enabled;
    let amount = &mut model.session.profile.leveling;
    let value = if *amount == 0.0 {
        "꺼짐".into()
    } else {
        format!("{:.0}%", *amount * 100.0)
    };
    let body = labelled(ui, rect, "작은 소리 키우기", &value);
    let response = ui.interact(rect, ui.id().with("leveling"), Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::slider(true, *amount as f64, "작은 소리 키우기"));
    let mut percent = *amount * 100.0;
    slider_input(ui, &response, body.height(), &PERCENT, &mut percent);
    *amount = percent / 100.0;
    let color = slider_color(enabled && *amount > 0.0);
    paint_slider(ui, body, Some(*amount), 0.0, color);
    focus_ring(ui, &response, rect);
    response.on_hover_text("발소리처럼 작은 소리는 키우고 큰 소리는 그대로 둡니다");
}

fn output_meter(ui: &mut Ui, meter: &LevelMeter, rect: Rect) {
    let limiting = meter.limiting > 0.0;
    let value = if meter.level_db <= LevelMeter::FLOOR_DB {
        "-".into()
    } else {
        format!("{:.0} dB", meter.level_db)
    };
    let body = labelled(ui, rect, "출력", &value);
    let bar = Rect::from_center_size(body.center(), vec2(8.0, body.height()));
    let painter = ui.painter();
    painter.rect_filled(bar, CornerRadius::same(4), theme::TRACK);
    let mut filled = bar;
    filled.min.y = egui::lerp(bar.bottom()..=bar.top(), meter.level());
    let color = if limiting {
        theme::WARNING
    } else {
        theme::ACCENT
    };
    painter.rect_filled(filled, CornerRadius::same(4), color);
    let response = ui.interact(rect, ui.id().with("meter"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "출력 레벨"));
    response.on_hover_text(if limiting {
        "소리가 너무 커서 리미터가 줄이고 있습니다. 전체 음량을 낮추세요."
    } else {
        "현재 출력 크기입니다"
    });
}

/// Gain change used by keyboard shortcuts.
pub fn nudge(band: &mut Band, steps: f32) {
    if band.kind.has_gain() {
        let gain = band.gain_db + steps * STEP_DB;
        band.gain_db = gain.clamp(*ranges::GAIN.start(), *ranges::GAIN.end());
    }
}
