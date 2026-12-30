//! Choosing the model of the headphones.

use eframe::egui::{
    Align, Align2, Color32, CornerRadius, Key, Label, Layout, Margin, Modifiers, Rect, RichText,
    ScrollArea, Sense, Shape, Stroke, TextEdit, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use eq_audio::Device;
use eq_core::{Band, Coeffs, tr};

use super::dialogs::well;
use super::presets::sparkline;
use super::widgets::{
    Icon, Touch, elided_text, endless, focus_ring, icon_button, paint_sized_icon, switch, text,
    whole_on_hover,
};
use crate::headphones::{self, Correction, Model};
use crate::model::Session;
use crate::theme;

/// More than anyone looks through.
const MOST: usize = 100;
const ROW_HEIGHT: f32 = 46.0;
const CARD_HEIGHT: f32 = 128.0;
/// Of everything but the list, and of the margins around the dialog.
const REST: f32 = 412.0;

/// What the user is looking for.
pub struct Search {
    query: String,
    /// Found for this query.
    found_for: String,
    found: Vec<&'static Model>,
    /// For the name of the output.
    suggested: Vec<&'static Model>,
    /// The row that Enter chooses, counted without the headings.
    marked: usize,
}

impl Search {
    pub fn new(device: &str) -> Self {
        Self {
            query: String::new(),
            found_for: String::new(),
            found: Vec::new(),
            suggested: headphones::suggest(device),
            marked: 0,
        }
    }
}

/// Lets the user find a model. A click applies it at once, so that it can be heard.
pub fn choose(
    ui: &mut Ui,
    search: &mut Search,
    session: &mut Session,
    device: Option<&Device>,
    take_focus: bool,
) {
    let Some(device) = device else {
        muted(
            ui,
            tr(
                "출력 장치가 없습니다. 헤드폰을 연결하세요.",
                "There is no output device. Connect your headphones.",
            ),
        );
        return;
    };
    muted(
        ui,
        &tr!(
            "{}에 연결한 모델을 고르세요. 모델 고유의 치우친 소리를 고르게 맞추고, 어떤 프리셋을 써도 함께 적용됩니다.",
            "Choose what you listen with on {}. This evens out how the model sounds and works together with every preset.",
            device.name
        ),
    );
    ui.add_space(2.0);
    card(ui, session, device);
    ui.add_space(2.0);
    let entered = field(ui, search, take_focus);
    if search.found_for != search.query {
        search.found = headphones::search(&search.query);
        search.found_for.clone_from(&search.query);
        search.marked = 0;
    }
    let chosen = list(ui, search, session, device, entered);
    if let Some(model) = chosen {
        let correction = Some(model.correction());
        session.outputs.set_headphones(device, correction);
    }
    let note = if !session.enabled {
        tr(
            "이퀄라이저가 꺼져 있습니다. 켜면 적용됩니다.",
            "The equalizer is off. The correction applies when you turn it on.",
        )
    } else {
        tr(
            "목록에 없으면 비슷한 이름의 다른 모델을 고르지 마세요. 소리가 더 나빠질 수 있습니다.",
            "If yours isn't listed, don't pick another one with a similar name. It can make the sound worse.",
        )
    };
    let color = if session.enabled {
        theme::MUTED
    } else {
        theme::WARNING
    };
    ui.add(Label::new(RichText::new(note).color(color).size(12.5)).wrap());
}

fn muted(ui: &mut Ui, words: &str) {
    ui.add(Label::new(RichText::new(words).color(theme::MUTED)).wrap());
}

/// The kind of a model and who has measured it.
fn about(model: &Model) -> String {
    tr!(
        "{} · {} 측정",
        "{} · measured by {}",
        model.kind(),
        model.source
    )
}

/// The present choice. It has the same height without one, so that the list stays.
fn card(ui: &mut Ui, session: &mut Session, device: &Device) {
    let size = vec2(ui.available_width(), CARD_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let round = CornerRadius::same(16);
    ui.painter().rect_filled(rect, round, theme::WELL);
    let Some(correction) = session.outputs.headphones_mut(device) else {
        let center = rect.center();
        let icon = center - vec2(0.0, 16.0);
        paint_sized_icon(ui.painter(), icon, 26.0, Icon::Headphones, theme::FAINT);
        let words = tr("아직 고른 모델이 없습니다", "No model chosen yet");
        let at = center + vec2(0.0, 20.0);
        let font = theme::regular(13.5);
        text(
            ui.painter(),
            at,
            Align2::CENTER_CENTER,
            words,
            font,
            theme::MUTED,
        );
        return;
    };
    let inner = rect.shrink2(vec2(16.0, 10.0));
    let (head, plot) = inner.split_top_bottom_at_y(inner.top() + 42.0);
    let layout = Layout::right_to_left(Align::Center);
    let builder = UiBuilder::new().max_rect(head).layout(layout);
    // A scope would put what follows right below it.
    let mut child = ui.new_child(builder);
    let is_removed = {
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 6.0;
        let label = tr("헤드폰 보정 사용", "Use the headphone correction");
        switch(ui, &mut correction.enabled, label);
        let label = tr("헤드폰 보정 제거", "Remove the headphone correction");
        let is_removed = icon_button(ui, Icon::Trash, label, true).clicked();
        let room = ui.cursor().right() - head.left() - 6.0;
        let at = pos2(head.left(), head.top() + 11.0);
        let color = if correction.enabled {
            theme::TEXT
        } else {
            theme::MUTED
        };
        let name = &correction.name;
        let font = theme::semibold(15.0);
        let is_cut = elided_text(ui, at, room, name, font, color);
        let model = headphones::find(name).filter(|model| model.is(correction));
        let note = model.map_or_else(|| correction.source.clone(), about);
        let below = at + vec2(0.0, 19.0);
        let font = theme::regular(12.5);
        elided_text(ui, below, room, &note, font, theme::MUTED);
        let place = Rect::from_min_size(head.min, vec2(room.max(0.0), head.height()));
        let response = ui.interact(place, ui.id().with("chosen"), Sense::hover());
        let label = tr!("고른 모델: {name}", "Chosen model: {name}");
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
        whole_on_hover(response, is_cut, name);
        is_removed
    };
    curve(ui, plot, correction);
    if is_removed {
        session.outputs.set_headphones(device, None);
    }
}

/// What the correction does.
fn curve(ui: &Ui, rect: Rect, correction: &Correction) {
    const LABELS: f32 = 14.0;
    const LOUDEST: f32 = 14.0;
    const RATE: f32 = 48_000.0;
    let painter = ui.painter();
    let plot = rect.with_max_y(rect.bottom() - LABELS);
    let x = |freq: f32| plot.left() + (freq / 20.0).log10() / 3.0 * plot.width();
    painter.hline(
        plot.x_range(),
        plot.center().y,
        Stroke::new(1.0, theme::LINE),
    );
    for (freq, name) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
        let line = Stroke::new(1.0, theme::LINE.gamma_multiply(0.7));
        painter.vline(x(freq), plot.y_range(), line);
        let at = pos2(x(freq), rect.bottom() + 1.0);
        let font = theme::regular(10.5);
        text(painter, at, Align2::CENTER_BOTTOM, name, font, theme::FAINT);
    }
    let profile = correction.curve();
    let design = |band: &Band| Coeffs::new(band, RATE);
    let filters: Vec<Coeffs> = profile.bands.iter().map(design).collect();
    let steps = (plot.width() / 3.0) as usize;
    let points = (0..=steps).map(|i| {
        let t = i as f32 / steps as f32;
        let freq = 20.0 * 1000f32.powf(t);
        let gain: f32 = filters.iter().map(|f| f.response_db(freq, RATE)).sum();
        let height = (gain / LOUDEST).clamp(-1.0, 1.0) * plot.height() / 2.0;
        pos2(plot.left() + t * plot.width(), plot.center().y - height)
    });
    let color = if correction.enabled {
        theme::ACCENT
    } else {
        theme::FAINT
    };
    painter.add(Shape::line(points.collect(), Stroke::new(2.0, color)));
}

/// The search field. Returns whether Enter was pressed.
fn field(ui: &mut Ui, search: &mut Search, take_focus: bool) -> bool {
    // A field with one line would take these for itself.
    let pressed = |ui: &Ui, key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let has_focus = ui.memory(|m| m.has_focus(field_id()));
    let entered = has_focus && pressed(ui, Key::Enter);
    if has_focus {
        if pressed(ui, Key::ArrowDown) {
            search.marked += 1;
        }
        if pressed(ui, Key::ArrowUp) {
            search.marked = search.marked.saturating_sub(1);
        }
    }
    let output = TextEdit::singleline(&mut search.query)
        .id(field_id())
        .hint_text(tr(
            "브랜드나 모델 이름 (예: HD 600, 에어팟 프로)",
            "Brand or model, for example HD 600 or AirPods Pro",
        ))
        .char_limit(60)
        .margin(Margin::symmetric(14, 11))
        .font(theme::regular(15.0))
        .desired_width(f32::INFINITY)
        .show(ui);
    let response = output.response;
    if take_focus {
        response.request_focus();
    }
    response.widget_info(|| {
        let label = tr("모델 검색", "Search for a model");
        WidgetInfo::labeled(WidgetType::TextEdit, true, label)
    });
    focus_ring(ui, &response, response.rect, theme::RADIUS);
    entered
}

fn field_id() -> eframe::egui::Id {
    eframe::egui::Id::new("model search")
}

/// Shows the models to choose from. Returns the one that was chosen.
fn list(
    ui: &mut Ui,
    search: &mut Search,
    session: &Session,
    device: &Device,
    entered: bool,
) -> Option<&'static Model> {
    let is_searching = !search.query.trim().is_empty();
    let groups = if is_searching {
        let found: Vec<_> = search.found.iter().copied().take(MOST).collect();
        vec![(String::new(), found)]
    } else {
        let recent = session.outputs.recent().iter();
        vec![
            (
                tr(
                    "장치 이름과 비슷한 모델",
                    "Similar to the name of the device",
                )
                .into(),
                search.suggested.clone(),
            ),
            (
                tr("최근에 고른 모델", "Chosen recently").into(),
                recent.filter_map(|name| headphones::find(name)).collect(),
            ),
        ]
    };
    let count: usize = groups.iter().map(|(_, models)| models.len()).sum();
    let last = search.marked;
    search.marked = search.marked.min(count.saturating_sub(1));
    let has_moved = ui.input(|i| i.key_down(Key::ArrowDown) || i.key_down(Key::ArrowUp));
    let height = (ui.ctx().content_rect().height() - REST).clamp(170.0, 330.0);
    let present = session.outputs.headphones(device);
    let mut chosen = None;
    well(4).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if count == 0 {
            empty(ui, height, &search.query);
            return;
        }
        let area = ScrollArea::vertical()
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            // Each search starts at the top.
            .id_salt(&search.found_for);
        endless(ui, area, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut index = 0;
            for (heading, models) in &groups {
                if models.is_empty() {
                    continue;
                }
                if !heading.is_empty() {
                    line(ui, heading);
                }
                for model in models {
                    let is_marked = index == search.marked;
                    let is_present = present.is_some_and(|c| model.is(c));
                    let (rect, clicked) = row(ui, model, is_present, is_marked);
                    if is_marked && (has_moved || last != search.marked) {
                        ui.scroll_to_rect(rect, None);
                    }
                    if clicked {
                        search.marked = index;
                    }
                    if clicked || is_marked && entered {
                        chosen = Some(*model);
                    }
                    index += 1;
                }
            }
            let all = search.found.len();
            if is_searching && all > MOST {
                line(
                    ui,
                    &tr!(
                        "{all}개 중 {MOST}개만 보입니다. 이름을 더 입력하세요.",
                        "Showing {MOST} of {all}. Type more of the name."
                    ),
                );
            }
        });
    });
    chosen
}

fn line(ui: &mut Ui, words: &str) {
    let size = vec2(ui.available_width(), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, words));
    let at = pos2(rect.left() + 12.0, rect.center().y + 2.0);
    let font = theme::semibold(12.0);
    elided_text(ui, at, rect.width() - 24.0, words, font, theme::MUTED);
}

/// Instead of the list.
fn empty(ui: &mut Ui, height: f32, query: &str) {
    let (title, note) = if query.trim().is_empty() {
        (
            tr!(
                "{}개 모델에서 찾습니다",
                "Search {} models",
                headphones::all().len()
            ),
            tr(
                "이름은 제품 상자나 헤드밴드 안쪽에 적혀 있습니다. 측정값은 AutoEq에서 가져왔습니다.",
                "The name is on the box or inside the headband. The measurements come from AutoEq.",
            ),
        )
    } else if headphones::has_unknown_korean(query) {
        (
            tr("찾지 못했습니다", "Nothing found").into(),
            tr("영어 이름으로 찾아 보세요.", "Try the English name."),
        )
    } else {
        (
            tr("찾지 못했습니다", "Nothing found").into(),
            tr(
                "모델 번호만 입력해 보세요. 그래도 없으면 측정된 적이 없는 모델입니다.",
                "Try only the model number. If that doesn't help, nobody has measured it.",
            ),
        )
    };
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Center), |ui| {
        ui.set_min_height(height);
        ui.add_space(height / 2.0 - 34.0);
        ui.label(RichText::new(title).font(theme::semibold(14.5)));
        let note = RichText::new(note).color(theme::MUTED).size(13.0);
        ui.scope(|ui| {
            ui.set_max_width(size.x - 60.0);
            ui.add(Label::new(note).wrap());
        });
    });
}

fn row(ui: &mut Ui, model: &'static Model, is_present: bool, is_marked: bool) -> (Rect, bool) {
    const CURVE: f32 = 46.0;
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::RadioButton, true, is_present, model.name)
    });
    if !ui.is_rect_visible(rect) {
        return (rect, response.clicked());
    }
    let touch = Touch::of(ui, &response);
    let mark = if is_marked { 0.6 } else { 0.0 };
    let veil = theme::FILL_HOVER.gamma_multiply(touch.hover.max(mark));
    let round = CornerRadius::from(theme::RADIUS + 1.0);
    ui.painter().rect_filled(rect, round, veil);
    let left = rect.left() + 34.0;
    if is_present {
        let at = pos2(rect.left() + 18.0, rect.center().y);
        paint_sized_icon(ui.painter(), at, 13.0, Icon::Check, theme::ACCENT);
    }
    let picture = Rect::from_center_size(
        pos2(rect.right() - 16.0 - CURVE / 2.0, rect.center().y),
        vec2(CURVE, 20.0),
    );
    let room = picture.left() - 12.0 - left;
    let at = pos2(left, rect.center().y - 8.5);
    let is_cut = elided_text(ui, at, room, model.name, theme::semibold(14.0), theme::TEXT);
    let below = at + vec2(0.0, 18.0);
    let font = theme::regular(12.0);
    elided_text(ui, below, room, &about(model), font, theme::MUTED);
    let color: Color32 = if is_present {
        theme::ACCENT
    } else {
        theme::FAINT
    };
    let profile = model.correction().curve();
    sparkline(ui, picture, model.name, &profile, color);
    focus_ring(ui, &response, rect.shrink(2.0), theme::RADIUS - 1.0);
    (rect, whole_on_hover(response, is_cut, model.name).clicked())
}
