//! Band sliders, the editor for the selected band and the preamp.

use eframe::egui::{
    self, Align, Align2, ComboBox, CornerRadius, DragValue, EventFilter, Frame, Layout, Margin,
    Rect, Response, RichText, ScrollArea, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use eq_core::{Band, FilterKind, gain_to_db, ranges};

use super::graph::tidy_gain;
use super::widgets::{
    Emphasis, Icon, button, focus_ring, icon_button, short_freq, signed_db, switch, wheel_notches,
};
use crate::model::Model;
use crate::theme;

pub const STRIP_HEIGHT: f32 = 184.0;
const MIN_COLUMN: f32 = 46.0;
const MAX_COLUMN: f32 = 92.0;
const PREAMP_WIDTH: f32 = 148.0;
const WHEEL_STEP_DB: f32 = 0.5;

pub fn kind_name(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Peak => "피크",
        FilterKind::LowShelf => "로우 셸프",
        FilterKind::HighShelf => "하이 셸프",
        FilterKind::HighPass => "저역 컷",
        FilterKind::LowPass => "고역 컷",
        FilterKind::Notch => "노치",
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

fn card() -> Frame {
    Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(theme::CARD_RADIUS)
}

/// Controls for the selected band.
pub fn editor(ui: &mut Ui, model: &mut Model) {
    card()
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::CONTROL_HEIGHT);
                match model.selected_band {
                    Some(index) if index < model.session.profile.bands.len() => {
                        band_controls(ui, model, index);
                    }
                    _ => {
                        ui.label(
                            RichText::new("점을 끌어 조절하고, 휠로 폭을 바꿉니다. 빈 곳을 더블클릭하면 밴드가 추가됩니다.")
                                .color(theme::MUTED),
                        );
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_add = model.can_add_band();
                    let add = button(ui, "밴드 추가", Emphasis::Normal, can_add)
                        .on_disabled_hover_text("밴드는 최대 20개입니다");
                    if add.clicked() {
                        model.add_band_in_gap();
                    }
                });
            });
        });
}

fn band_controls(ui: &mut Ui, model: &mut Model, index: usize) {
    let mut band = model.session.profile.bands[index];
    let mut kind = band.kind;

    switch(ui, &mut band.enabled, "밴드 사용").on_hover_text("이 밴드 켜기/끄기");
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
            "게인",
            DragValue::new(&mut band.gain_db)
                .range(ranges::GAIN)
                .speed(0.05)
                .fixed_decimals(1)
                .suffix(" dB"),
        );
    }
    field(
        ui,
        "Q",
        DragValue::new(&mut band.q)
            .range(ranges::Q)
            .speed(0.01)
            .fixed_decimals(2),
    );

    model.session.profile.bands[index] = band;
    model.set_kind(index, kind);
    if icon_button(ui, Icon::Trash, "밴드 삭제 (Delete)", true).clicked() {
        model.remove_band(index);
    }
}

/// Context menu of a band.
pub fn band_menu(ui: &mut Ui, model: &mut Model, index: usize) {
    let band = &mut model.session.profile.bands[index];
    let toggle = if band.enabled {
        "밴드 끄기"
    } else {
        "밴드 켜기"
    };
    if ui.button(toggle).clicked() {
        band.enabled = !band.enabled;
    }
    if band.kind.has_gain() && ui.button("게인 0으로").clicked() {
        band.gain_db = 0.0;
    }
    let current = band.kind;
    ui.menu_button("필터 종류", |ui| {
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
#[derive(Default)]
pub struct LevelMeter {
    level_db: f32,
    limiting: f32,
}

impl LevelMeter {
    const FLOOR_DB: f32 = -60.0;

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
pub fn strip(ui: &mut Ui, model: &mut Model, meter: &LevelMeter) {
    let gap = 12.0;
    let bands_width = ui.available_width() - PREAMP_WIDTH - gap;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui(vec2(bands_width, STRIP_HEIGHT), |ui| {
            card().inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.set_width(bands_width - 16.0);
                ui.set_height(STRIP_HEIGHT - 16.0);
                band_sliders(ui, model);
            });
        });
        card()
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(PREAMP_WIDTH - 28.0);
                ui.set_height(STRIP_HEIGHT - 20.0);
                preamp(ui, model, meter);
            });
    });
}

fn band_sliders(ui: &mut Ui, model: &mut Model) {
    let count = model.session.profile.bands.len();
    if count == 0 {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("밴드가 없습니다").color(theme::MUTED));
        });
        return;
    }
    let fitting = ui.available_width() / count as f32;
    let width = fitting.clamp(MIN_COLUMN, MAX_COLUMN);
    let scrolls = fitting < MIN_COLUMN;
    let height = ui.available_height() - if scrolls { 10.0 } else { 0.0 };
    ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let free = ui.available_width() - width * count as f32;
                ui.add_space((free / 2.0).max(0.0));
                for index in 0..count {
                    band_column(ui, model, index, vec2(width, height));
                }
            });
        });
}

fn band_column(ui: &mut Ui, model: &mut Model, index: usize, size: egui::Vec2) {
    let band = model.session.profile.bands[index];
    let selected = model.selected_band == Some(index);
    let on = model.session.enabled && band.enabled;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    let mut gain = band.gain_db;
    let track = rect.shrink2(vec2(0.0, 30.0));
    if band.kind.has_gain() {
        slider_input(ui, &response, track.height(), &mut gain);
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
    let value = if band.kind.has_gain() {
        signed_db(gain)
    } else {
        kind_name(band.kind).into()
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
    let value = band.kind.has_gain().then_some(gain);
    paint_slider(ui, track, value, *ranges::GAIN.end(), on);
    focus_ring(ui, &response, rect.shrink(2.0));

    if response.secondary_clicked() {
        model.selected_band = Some(index);
    }
    response.context_menu(|ui| band_menu(ui, model, index));
}

/// Relative dragging, wheel, arrow keys and double click to reset.
fn slider_input(ui: &Ui, response: &Response, height: f32, gain: &mut f32) {
    let id = response.id.with("raw");
    if response.drag_started_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(id, *gain));
    }
    let span = ranges::GAIN.end() - ranges::GAIN.start();
    if response.dragged_by(egui::PointerButton::Primary) {
        // The exact position is kept aside, the band gets the rounded value.
        let raw = ui.data(|d| d.get_temp(id)).unwrap_or(*gain);
        let raw = raw - response.drag_delta().y / height * span;
        ui.data_mut(|d| d.insert_temp(id, raw));
        *gain = tidy_gain(raw);
    }
    if response.double_clicked() {
        *gain = 0.0;
    }
    if response.hovered() {
        *gain += wheel_notches(ui) * WHEEL_STEP_DB;
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        ui.input(|i| {
            *gain += i.num_presses(egui::Key::ArrowUp) as f32 * WHEEL_STEP_DB;
            *gain -= i.num_presses(egui::Key::ArrowDown) as f32 * WHEEL_STEP_DB;
        });
    }
    *gain = gain.clamp(*ranges::GAIN.start(), *ranges::GAIN.end());
}

/// Vertical slider, symmetric around zero.
fn paint_slider(ui: &Ui, rect: Rect, value: Option<f32>, limit: f32, on: bool) {
    let painter = ui.painter();
    let x = rect.center().x;
    let round = CornerRadius::same(2);
    let bar = |from: f32, to: f32| {
        Rect::from_min_max(pos2(x - 2.0, from.min(to)), pos2(x + 2.0, from.max(to)))
    };
    painter.rect_filled(bar(rect.top(), rect.bottom()), round, theme::TRACK);
    let Some(value) = value else { return };
    let y = rect.center().y - value / limit * rect.height() / 2.0;
    let color = if on { theme::ACCENT } else { theme::FAINT };
    painter.rect_filled(bar(rect.center().y, y), round, color);
    let handle = Rect::from_center_size(pos2(x, y), vec2(20.0, 10.0));
    painter.rect_filled(handle, CornerRadius::same(5), color);
}

fn preamp(ui: &mut Ui, model: &mut Model, meter: &LevelMeter) {
    let profile = &mut model.session.profile;
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.horizontal(|ui| {
        ui.label(RichText::new("프리앰프").font(theme::semibold(13.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let limiting = meter.limiting > 0.0;
            let color = if limiting {
                theme::WARNING
            } else {
                theme::TRACK
            };
            let (rect, response) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 4.0, color);
            response.on_hover_text("리미터가 작동하면 켜집니다. 자주 켜지면 프리앰프를 낮추세요.");
        });
    });
    ui.horizontal(|ui| {
        let before = profile.effective_preamp_db();
        if switch(ui, &mut profile.auto_preamp, "프리앰프 자동").changed() {
            // Continue from the automatic value instead of jumping.
            profile.preamp_db = (before * 10.0).floor() / 10.0;
        }
        ui.label(RichText::new("자동").color(theme::MUTED))
            .on_hover_text("올린 만큼 전체 음량을 낮춰 소리가 깨지지 않게 합니다");
    });

    let rect = ui.available_rect_before_wrap();
    let value_height = 22.0;
    let body = Rect::from_min_max(rect.min, rect.max - vec2(0.0, value_height + 4.0));
    let (left, right) = body.split_left_right_at_fraction(0.5);

    let effective = profile.effective_preamp_db();
    let mut value = effective;
    let sense = if profile.auto_preamp {
        Sense::hover()
    } else {
        Sense::click_and_drag()
    };
    let response = ui.interact(left, ui.id().with("preamp"), sense);
    response.widget_info(|| WidgetInfo::slider(!profile.auto_preamp, effective as f64, "프리앰프"));
    if !profile.auto_preamp {
        slider_input(ui, &response, left.height(), &mut value);
        if value != effective {
            profile.preamp_db = value;
        }
    }
    let track = left.shrink2(vec2(0.0, 6.0));
    let shown = value.clamp(*ranges::GAIN.start(), *ranges::GAIN.end());
    let on = model.session.enabled && !model.session.profile.auto_preamp;
    paint_slider(ui, track, Some(shown), *ranges::GAIN.end(), on);
    focus_ring(ui, &response, left);

    let bar = Rect::from_center_size(right.center(), vec2(8.0, track.height()));
    let painter = ui.painter();
    painter.rect_filled(bar, CornerRadius::same(4), theme::TRACK);
    let t = 1.0 - meter.level_db / LevelMeter::FLOOR_DB;
    let color = if meter.level_db > -1.0 {
        theme::WARNING
    } else {
        theme::ACCENT
    };
    let mut filled = bar;
    filled.min.y = egui::lerp(bar.bottom()..=bar.top(), t.clamp(0.0, 1.0));
    painter.rect_filled(filled, CornerRadius::same(4), color);

    let text_y = rect.bottom() - value_height / 2.0;
    let db = signed_db(if model.session.profile.auto_preamp {
        effective
    } else {
        value
    });
    painter.text(
        pos2(left.center().x, text_y),
        Align2::CENTER_CENTER,
        format!("{db} dB"),
        theme::semibold(12.0),
        theme::TEXT,
    );
    painter.text(
        pos2(right.center().x, text_y),
        Align2::CENTER_CENTER,
        "출력",
        theme::regular(12.0),
        theme::MUTED,
    );
    let meter_response = ui.interact(right, ui.id().with("meter"), Sense::hover());
    meter_response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "출력 레벨"));
}

/// Gain change used by keyboard shortcuts.
pub fn nudge(band: &mut Band, steps: f32) {
    if band.kind.has_gain() {
        let gain = band.gain_db + steps * WHEEL_STEP_DB;
        band.gain_db = gain.clamp(*ranges::GAIN.start(), *ranges::GAIN.end());
    }
}
