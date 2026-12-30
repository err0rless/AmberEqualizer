//! The panels below the graph: the selected band, and how loud everything is.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, DragValue, EventFilter, Id, Key, Label, Rect,
    Response, RichText, Sense, Ui, UiBuilder, WidgetInfo, WidgetType, lerp, pos2, vec2,
};
use eq_core::{Band, FilterKind, Follower, Profile, gain_to_db, ranges, tr};

use super::clicks::{self, double_clicked};
use super::glass::{self, Look};
use super::graph::tidy_gain;
use super::menus::{choice, danger, heading, item, picker, separator};
use super::motion::{self, Spring};
use super::widgets::{
    Emphasis, Icon, Touch, field, focus_ring, icon_button, is_held, labelled_icon_button,
    level_bar, segmented, signed_db, switch, text, threshold_slider, wheel_notches,
};
use crate::model::Model;
use crate::theme;

const ROW: f32 = theme::CONTROL_HEIGHT;
const GAP: f32 = 8.0;
const MARGIN: egui::Vec2 = vec2(14.0, 12.0);
/// Always three rows, so that nothing moves when a band is selected.
pub const PANEL_HEIGHT: f32 = 3.0 * ROW + 2.0 * GAP + 2.0 * MARGIN.y;
/// Of the wheel and the arrow keys.
pub const STEP_DB: f32 = 0.5;

pub fn kind_name(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Peak => tr("주변만", "Bell"),
        FilterKind::LowShelf => tr("아래 전체", "Low shelf"),
        FilterKind::HighShelf => tr("위 전체", "High shelf"),
        FilterKind::HighPass => tr("아래 자르기", "Low cut"),
        FilterKind::LowPass => tr("위 자르기", "High cut"),
        FilterKind::Notch => tr("한 점 제거", "Notch"),
    }
}

fn kind_hint(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Peak => tr(
            "고른 주파수 주변만 올리거나 내립니다",
            "Raises or lowers the sound around the frequency",
        ),
        FilterKind::LowShelf => tr(
            "고른 주파수 아래를 전체적으로 올리거나 내립니다",
            "Raises or lowers everything below the frequency",
        ),
        FilterKind::HighShelf => tr(
            "고른 주파수 위를 전체적으로 올리거나 내립니다",
            "Raises or lowers everything above the frequency",
        ),
        FilterKind::HighPass => tr(
            "고른 주파수 아래를 잘라냅니다",
            "Removes everything below the frequency",
        ),
        FilterKind::LowPass => tr(
            "고른 주파수 위를 잘라냅니다",
            "Removes everything above the frequency",
        ),
        FilterKind::Notch => tr(
            "고른 주파수만 좁게 없앱니다",
            "Removes just the frequency itself",
        ),
    }
}

/// The rows of a panel.
fn rows(ui: &mut Ui, rect: Rect, id: &str) -> [Rect; 3] {
    glass::panel(ui.painter(), rect, Look::PANEL);
    // Nothing below it can be clicked.
    ui.interact(rect, Id::new(id), Sense::click_and_drag());
    let inner = rect.shrink2(MARGIN);
    [0.0, 1.0, 2.0].map(|i| {
        let top = inner.top() + i * (ROW + GAP);
        Rect::from_x_y_ranges(inner.x_range(), top..=top + ROW)
    })
}

/// Lays something out from left to right or the other way round.
fn within<R>(ui: &mut Ui, rect: Rect, from_right: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let layout = if from_right {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    let builder = UiBuilder::new().max_rect(rect).layout(layout);
    ui.scope_builder(builder, add).inner
}

/// Controls for the selected band.
pub fn editor(ui: &mut Ui, rect: Rect, model: &mut Model, live: Option<&Follower>) {
    let rows = rows(ui, rect, "band");
    let selected = model.selected_band;
    let selected = selected.filter(|i| *i < model.session.profile.bands.len());
    let can_add = model.can_add_band();
    let add = within(ui, rows[0], true, |ui| {
        let add = if selected.is_some() {
            icon_button(ui, Icon::Plus, tr("조절점 추가", "Add point"), can_add)
        } else {
            labelled_icon_button(
                ui,
                Icon::Plus,
                tr("조절점 추가", "Add point"),
                Emphasis::Normal,
                can_add,
            )
        };
        let add = add.on_disabled_hover_text(tr(
            "조절점은 20개까지 추가할 수 있습니다",
            "You can have up to 20 points",
        ));
        if let Some(index) = selected
            && icon_button(
                ui,
                Icon::Trash,
                tr("조절점 삭제 (Delete)", "Delete point (Delete)"),
                true,
            )
            .clicked()
        {
            model.remove_band(index);
            clicks::note_change(ui.ctx());
        }
        add.clicked()
    });
    let still_there = selected.filter(|i| *i < model.session.profile.bands.len());
    match still_there {
        Some(index) => {
            what(ui, rows[0], model, index);
            let band = &mut model.session.profile.bands[index];
            values(ui, rows[1], band);
            let level = live.map(|live| live.level_db(index));
            let level = level.filter(|_| band.is_dynamic());
            within(ui, rows[2], false, |ui| when(ui, band, level));
        }
        None => hints(ui, rows),
    }
    if add {
        model.add_band_in_gap();
        // The other button is there now.
        clicks::note_change(ui.ctx());
    }
}

/// What can be done while no band is selected.
fn hints(ui: &mut Ui, rows: [Rect; 3]) {
    let at = rows[0].left_center() + vec2(4.0, 0.0);
    text(
        ui.painter(),
        at,
        Align2::LEFT_CENTER,
        tr(
            "점을 끌어 소리를 바꾸세요",
            "Drag a point to shape the sound",
        ),
        theme::semibold(15.0),
        theme::TEXT,
    );
    let below = Rect::from_min_max(rows[1].min + vec2(4.0, 0.0), rows[2].max);
    ui.scope_builder(UiBuilder::new().max_rect(below), |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        for hint in [
            tr(
                "위로 끌면 그 소리가 커지고 아래로 끌면 작아집니다. 점 위에서 휠을 돌리면 범위가 바뀝니다.",
                "Drag up to make that part louder, down to make it quieter. Scroll over a point to change its width.",
            ),
            tr(
                "점을 선택하면 큰 소리만 줄이거나 작은 소리만 키우게 할 수 있습니다.",
                "Select a point to make it act only on loud or only on quiet sounds.",
            ),
        ] {
            let hint = RichText::new(hint).color(theme::MUTED).size(13.0);
            ui.add(Label::new(hint).wrap());
        }
    });
}

/// Whether the band works, and on which sounds.
fn what(ui: &mut Ui, rect: Rect, model: &mut Model, index: usize) {
    let mut kind = model.session.profile.bands[index].kind;
    within(ui, rect, false, |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let band = &mut model.session.profile.bands[index];
        switch(ui, &mut band.enabled, tr("조절점 사용", "Use point"))
            .on_hover_text(tr("이 조절점 켜기/끄기", "Turn this point on or off"));
        picker(
            ui,
            tr("적용 범위", "Type"),
            kind_name(kind),
            132.0,
            |ui| {
                for option in FilterKind::ALL {
                    let response = choice(ui, kind_name(option), option == kind);
                    if response.clicked() {
                        kind = option;
                    }
                    response.on_hover_text(kind_hint(option));
                }
            },
        );
    });
    model.set_kind(index, kind);
}

fn values(ui: &mut Ui, rect: Rect, band: &mut Band) {
    let width = (rect.width() - 2.0 * GAP) / 3.0;
    within(ui, rect, false, |ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let speed = band.freq as f64 * 0.004;
        let freq = DragValue::new(&mut band.freq)
            .range(ranges::FREQ)
            .speed(speed)
            .max_decimals(0)
            .suffix(" Hz");
        field(ui, tr("주파수", "Freq."), width, freq);
        if band.kind.has_gain() {
            let gain = DragValue::new(&mut band.gain_db)
                .range(ranges::GAIN)
                .speed(0.05)
                .fixed_decimals(1)
                .suffix(" dB");
            field(ui, tr("크기", "Gain"), width, gain);
        }
        let q = DragValue::new(&mut band.q)
            .range(ranges::Q)
            .speed(0.01)
            .fixed_decimals(2);
        field(ui, tr("좁기", "Q"), width, q);
    });
}

fn hint(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).color(theme::MUTED).size(13.0);
    ui.add(Label::new(text).truncate());
}

/// Whether the gain depends on the sound, and on which level.
fn when(ui: &mut Ui, band: &mut Band, level_db: Option<f32>) {
    if !band.kind.has_gain() {
        ui.add_space(4.0);
        return hint(
            ui,
            tr(
                "이 종류는 소리 크기와 관계없이 항상 적용됩니다.",
                "This type always applies, however loud the sound is.",
            ),
        );
    }
    let was_dynamic = band.threshold_db.is_some();
    let mut is_dynamic = was_dynamic;
    let options = [
        (false, tr("항상", "Always")),
        (true, tr("소리에 따라", "By level")),
    ];
    segmented(ui, &mut is_dynamic, &options);
    if is_dynamic != was_dynamic {
        band.threshold_db = is_dynamic.then_some(Band::DEFAULT_THRESHOLD);
    }
    let raises = band.gain_db > 0.0;
    let Some(threshold) = &mut band.threshold_db else {
        ui.add_space(4.0);
        return hint(
            ui,
            tr(
                "소리 크기와 관계없이 항상 적용합니다.",
                "Applies however loud the sound is.",
            ),
        );
    };
    let rest = ui.available_rect_before_wrap();
    within(ui, rest, true, |ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let (suffix, hint) = if raises {
            (
                tr(" dB보다 작을 때", " dB and below"),
                tr(
                    "이보다 작은 소리만 키웁니다",
                    "Boosts only sounds quieter than this",
                ),
            )
        } else {
            (
                tr(" dB보다 클 때", " dB and above"),
                tr(
                    "이보다 큰 소리만 줄입니다",
                    "Lowers only sounds louder than this",
                ),
            )
        };
        let value = DragValue::new(threshold)
            .range(ranges::THRESHOLD)
            .speed(0.2)
            .fixed_decimals(0)
            .suffix(suffix);
        ui.style_mut().drag_value_text_style = egui::TextStyle::Name("small".into());
        field(ui, "", 128.0, value).on_hover_text(hint);
        threshold_slider(
            ui,
            threshold,
            &ranges::THRESHOLD,
            level_db,
            raises,
            tr("기준 크기", "Threshold"),
        )
        .on_hover_text(tr(
            "막대는 지금 나는 소리의 크기입니다. 손잡이를 끌어 기준을 정하세요",
            "The bar shows how loud this part is now. Drag the handle to set the threshold",
        ));
    });
}

/// Context menu of a band.
pub fn band_menu(ui: &mut Ui, model: &mut Model, index: usize) {
    let band = &mut model.session.profile.bands[index];
    let toggle = if band.enabled {
        tr("조절점 끄기", "Turn point off")
    } else {
        tr("조절점 켜기", "Turn point on")
    };
    if item(ui, toggle).clicked() {
        band.enabled = !band.enabled;
    }
    if band.kind.has_gain() {
        if item(ui, tr("크기 0으로", "Set gain to 0")).clicked() {
            band.gain_db = 0.0;
        }
        let (text, threshold) = match band.threshold_db {
            Some(_) => (tr("항상 적용", "Always apply"), None),
            None => (
                tr("소리에 따라 적용", "Apply by level"),
                Some(Band::DEFAULT_THRESHOLD),
            ),
        };
        if item(ui, text).clicked() {
            band.threshold_db = threshold;
        }
    }
    let mut kind = band.kind;
    separator(ui);
    heading(ui, tr("적용 범위", "Type"));
    for option in FilterKind::ALL {
        if choice(ui, kind_name(option), option == kind).clicked() {
            kind = option;
        }
    }
    model.set_kind(index, kind);
    separator(ui);
    if danger(ui, tr("삭제", "Delete")).clicked() {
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

/// How a slider changes its value.
struct Steps {
    range: RangeInclusive<f32>,
    /// Of the wheel and the arrow keys.
    step: f32,
    round: fn(f32) -> f32,
}

const PREAMP: Steps = Steps {
    range: ranges::PREAMP,
    step: STEP_DB,
    round: tidy_gain,
};
const PERCENT: Steps = Steps {
    range: 0.0..=100.0,
    step: 5.0,
    round: f32::round,
};

/// Relative dragging, wheel, arrow keys and double click to reset.
fn slider_input(ui: &Ui, response: &Response, steps: &Steps, value: &mut f32) {
    let Steps { range, step, round } = steps;
    let id = response.id.with("raw");
    if response.drag_started_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(id, *value));
    }
    let span = range.end() - range.start();
    if response.dragged_by(egui::PointerButton::Primary) {
        // The exact position is kept aside, the setting gets the rounded value.
        let raw = ui.data(|d| d.get_temp(id)).unwrap_or(*value);
        let raw = raw + response.drag_delta().x / response.rect.width() * span;
        ui.data_mut(|d| d.insert_temp(id, raw));
        *value = round(raw);
    }
    if double_clicked(response) {
        *value = 0.0;
    }
    if response.hovered() {
        *value += wheel_notches(ui) * step;
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        let presses = |key| ui.input(|i| i.num_presses(key)) as f32;
        *value += (presses(Key::ArrowUp) + presses(Key::ArrowRight)) * step;
        *value -= (presses(Key::ArrowDown) + presses(Key::ArrowLeft)) * step;
    }
    *value = value.clamp(*range.start(), *range.end());
}

/// Name and value of a row. Returns where they are.
fn labels(ui: &Ui, rect: Rect, name: &str, value: &str, color: Color32) -> [Rect; 2] {
    let y = rect.center().y;
    let at = pos2(rect.left() + 13.0, y);
    let font = theme::regular(13.0);
    let painter = ui.painter();
    let name = text(painter, at, Align2::LEFT_CENTER, name, font, theme::TEXT);
    let at = pos2(rect.right() - 13.0, y);
    let font = theme::semibold(13.0);
    let value = text(painter, at, Align2::RIGHT_CENTER, value, font, color);
    [name, value]
}

/// A slider as large as its row. Its name and value lie on it.
fn bar(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    steps: &Steps,
    value: &mut f32,
    shown: impl Fn(f32) -> String,
    color: Color32,
) -> Response {
    let response = ui.interact(rect, Id::new(name), Sense::click_and_drag());
    slider_input(ui, &response, steps, value);
    response.widget_info(|| WidgetInfo::slider(true, *value as f64, name));
    let touch = Touch::of(ui, &response);
    let (start, end) = (*steps.range.start(), *steps.range.end());
    let t = (*value - start) / (end - start);
    let held = is_held(ui, &response);
    let t = motion::glide(ui.ctx(), response.id, t, held, Spring::SNAPPY).clamp(0.0, 1.0);
    let round = CornerRadius::from(rect.height() / 2.0);
    let painter = ui.painter();
    painter.rect_filled(rect, round, touch.fill());
    let edge = lerp(rect.left()..=rect.right(), t);
    let filled = rect.with_max_x(edge);
    painter
        .with_clip_rect(filled.intersect(painter.clip_rect()))
        .rect_filled(rect, round, color.gamma_multiply(0.42));
    let texts = labels(
        ui,
        rect.with_min_x(rect.left() + 6.0),
        name,
        &shown(*value),
        theme::TEXT,
    );
    // Shows where to take it, but not across the letters.
    let x = edge.clamp(rect.left() + 12.0, rect.right() - 6.0) - 5.0;
    let distance = |text: Rect| (text.left() - x).max(x - text.right());
    let room = texts.map(distance).into_iter().fold(f32::MAX, f32::min);
    let clear = ((room - 2.0) / 5.0).clamp(0.0, 1.0);
    let size = vec2(3.0, 14.0 + 4.0 * touch.hover.max(touch.press));
    let handle = Rect::from_center_size(pos2(x, rect.center().y), size);
    let shine = color.lerp_to_gamma(theme::KNOB, 0.35 + 0.65 * touch.hover);
    painter.rect_filled(handle, CornerRadius::same(2), shine.gamma_multiply(clear));
    focus_ring(ui, &response, rect, rect.height() / 2.0);
    response
}

/// Leveling, preamp and the output meter.
pub fn loudness(ui: &mut Ui, rect: Rect, model: &mut Model, meter: &LevelMeter) {
    let rows = rows(ui, rect, "loudness");
    leveling(ui, rows[0], model);
    preamp(ui, rows[1], model);
    output_meter(ui, rows[2], meter);
}

fn leveling(ui: &mut Ui, rect: Rect, model: &mut Model) {
    let enabled = model.session.enabled;
    let amount = &mut model.session.profile.leveling;
    let mut percent = *amount * 100.0;
    let shown = |percent: f32| {
        if percent == 0.0 {
            tr("꺼짐", "Off").into()
        } else {
            format!("{percent:.0}%")
        }
    };
    let color = slider_color(enabled && *amount > 0.0);
    let name = tr("작은 소리 키우기", "Boost quiet sounds");
    let response = bar(ui, rect, name, &PERCENT, &mut percent, shown, color);
    *amount = percent / 100.0;
    response.on_hover_text(tr(
        "발소리처럼 작은 소리만 키우고 큰 소리는 그대로 둡니다",
        "Makes quiet sounds like footsteps louder and leaves loud ones alone",
    ));
}

fn slider_color(on: bool) -> Color32 {
    if on { theme::ACCENT } else { theme::FAINT }
}

fn preamp(ui: &mut Ui, rect: Rect, model: &mut Model) {
    const TOGGLE: f32 = 54.0;
    let enabled = model.session.enabled;
    let profile = &mut model.session.profile;
    let effective = profile.effective_preamp_db();
    let shown = |gain: f32| format!("{} dB", signed_db(gain));
    let (left, right) = rect.split_left_right_at_x(rect.right() - TOGGLE - 6.0);
    let place = right.with_min_x(right.left() + 6.0);
    if automatic(ui, place, &mut profile.auto_preamp) {
        // Continue from the automatic value instead of jumping.
        profile.preamp_db = (effective * 10.0).floor() / 10.0;
    }
    if profile.auto_preamp {
        let text = left.with_min_x(left.left() + 6.0);
        labels(
            ui,
            text,
            tr("전체 음량", "Output gain"),
            &shown(effective),
            theme::TEXT,
        );
        let response = ui.interact(left, Id::new("preamp"), Sense::hover());
        response.on_hover_text(if effective == 0.0 {
            tr(
                "키운 소리가 없어 전체 음량을 낮추지 않았습니다",
                "Nothing is boosted, so the volume stays as it is",
            )
        } else {
            tr(
                "소리가 깨지지 않도록 키운 만큼 전체 음량을 낮췄습니다. 작게 들리면 Windows 음량을 올리세요.",
                "Lowered by as much as you boost, to avoid distortion. If it's too quiet, turn up the Windows volume.",
            )
        });
        return;
    }
    let safe = Profile {
        auto_preamp: true,
        ..profile.clone()
    };
    let too_loud = effective > safe.effective_preamp_db() + 0.05;
    let color = match (enabled, too_loud) {
        (false, _) => theme::FAINT,
        (true, true) => theme::WARNING,
        (true, false) => theme::ACCENT,
    };
    let mut gain = effective;
    let response = bar(
        ui,
        left,
        tr("전체 음량", "Output gain"),
        &PREAMP,
        &mut gain,
        shown,
        color,
    );
    profile.preamp_db = gain;
    if too_loud {
        response.on_hover_text(tr(
            "큰 소리가 깨질 수 있습니다. 값을 낮추거나 자동으로 두세요.",
            "Loud sounds may distort. Lower this or set it to Auto.",
        ));
    }
}

/// Returns whether it was clicked.
fn automatic(ui: &mut Ui, rect: Rect, on: &mut bool) -> bool {
    let response = ui.interact(rect, Id::new("automatic"), Sense::click());
    let was_clicked = response.clicked();
    *on ^= was_clicked;
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Checkbox,
            true,
            *on,
            tr("전체 음량 자동", "Automatic output gain"),
        )
    });
    let touch = Touch::of(ui, &response);
    let t = motion::on(ui.ctx(), response.id, *on, Spring::QUICK);
    let lit = theme::ACCENT.gamma_multiply(0.24);
    let fill = touch.fill().lerp_to_gamma(lit, t);
    let radius = rect.height() / 2.0;
    ui.painter()
        .rect_filled(rect, CornerRadius::from(radius), fill);
    text(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        tr("자동", "Auto"),
        theme::semibold(13.0),
        theme::MUTED.lerp_to_gamma(theme::ACCENT, t),
    );
    focus_ring(ui, &response, rect, radius);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr(
            "소리가 깨지지 않도록 키운 만큼 전체 음량을 낮춥니다",
            "Lowers the volume by as much as you boost, to avoid distortion",
        ));
    was_clicked
}

fn output_meter(ui: &mut Ui, rect: Rect, meter: &LevelMeter) {
    let limiting = meter.limiting > 0.0;
    let value = if meter.level_db <= LevelMeter::FLOOR_DB {
        "-".into()
    } else {
        format!("{:.0} dB", meter.level_db)
    };
    let color = if limiting {
        theme::WARNING
    } else {
        theme::TEXT
    };
    labels(
        ui,
        rect.with_min_x(rect.left() + 6.0),
        tr("출력", "Level"),
        &value,
        color,
    );
    let track = Rect::from_min_max(
        pos2(rect.left() + 56.0, rect.center().y - 4.0),
        pos2(rect.right() - 66.0, rect.center().y + 4.0),
    );
    let color = if limiting {
        theme::WARNING
    } else {
        theme::ACCENT
    };
    level_bar(ui.painter(), track, meter.level(), color);
    let response = ui.interact(rect, Id::new("meter"), Sense::hover());
    response.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Other, true, tr("출력 레벨", "Output level"))
    });
    response.on_hover_text(if limiting {
        tr(
            "소리가 너무 커서 자동으로 줄이고 있습니다. 전체 음량을 낮추세요.",
            "Too loud, so the limiter is holding it back. Lower the output gain.",
        )
    } else {
        tr(
            "지금 나가는 소리의 크기입니다",
            "How loud the output is now",
        )
    });
}

/// Gain change of the wheel and the arrow keys.
pub fn nudge(band: &mut Band, steps: f32) {
    if band.kind.has_gain() {
        let gain = band.gain_db + steps * STEP_DB;
        band.gain_db = gain.clamp(*ranges::GAIN.start(), *ranges::GAIN.end());
    }
}
