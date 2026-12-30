//! Interactive frequency response.

use eframe::egui::{
    self, Align2, CursorIcon, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};
use eq_core::{Analyzer, Band, Coeffs, Follower, Profile, ranges};

use super::bands::band_menu;
use super::widgets::{area, short_freq, signed_db, wheel_notches};
use crate::model::Model;
use crate::theme;

const SAMPLE_RATE: f32 = 48_000.0;
/// Displayed gain range.
const SPAN_DB: f32 = 18.0;
const GRAB_RADIUS: f32 = 18.0;
const MIN_FREQ: f32 = 20.0;
const MAX_FREQ: f32 = 20_000.0;

#[derive(Default)]
pub struct Graph {
    /// Band being dragged and the offset from the pointer to its node.
    drag: Option<(usize, egui::Vec2)>,
    menu_band: Option<usize>,
}

#[derive(Clone, Copy)]
struct Scale {
    rect: Rect,
}

impl Scale {
    fn x(&self, freq: f32) -> f32 {
        let t = (freq / MIN_FREQ).ln() / (MAX_FREQ / MIN_FREQ).ln();
        self.rect.left() + t * self.rect.width()
    }

    fn y(&self, db: f32) -> f32 {
        self.rect.center().y - db / SPAN_DB * self.rect.height() / 2.0
    }

    fn freq(&self, x: f32) -> f32 {
        let t = (x - self.rect.left()) / self.rect.width();
        (MIN_FREQ * (MAX_FREQ / MIN_FREQ).powf(t)).clamp(MIN_FREQ, MAX_FREQ)
    }

    fn gain(&self, y: f32) -> f32 {
        let db = (self.rect.center().y - y) / (self.rect.height() / 2.0) * SPAN_DB;
        db.clamp(*ranges::GAIN.start(), *ranges::GAIN.end())
    }

    fn node(&self, band: &Band) -> Pos2 {
        let gain = if band.kind.has_gain() {
            band.gain_db
        } else {
            0.0
        };
        pos2(self.x(band.freq), self.y(gain))
    }

    fn curve(&self, response: impl Fn(f32) -> f32) -> Vec<Pos2> {
        let steps = (self.rect.width() / 2.0).max(2.0) as usize;
        (0..=steps)
            .map(|i| {
                let x = self.rect.left() + self.rect.width() * i as f32 / steps as f32;
                let db = response(self.freq(x)).clamp(-2.0 * SPAN_DB, 2.0 * SPAN_DB);
                pos2(x, self.y(db))
            })
            .collect()
    }
}

/// Rounds to values that are pleasant to read.
fn tidy_freq(freq: f32) -> f32 {
    let step = match freq {
        f if f < 100.0 => 1.0,
        f if f < 1000.0 => 5.0,
        f if f < 10_000.0 => 50.0,
        _ => 100.0,
    };
    (freq / step).round() * step
}

pub fn tidy_gain(gain: f32) -> f32 {
    if gain.abs() < 0.25 {
        0.0
    } else {
        (gain * 10.0).round() / 10.0
    }
}

impl Graph {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        model: &mut Model,
        spectrum: Option<&Analyzer>,
        live: Option<&Follower>,
        height: f32,
    ) {
        let size = vec2(ui.available_width(), height);
        let (outer, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "주파수 응답 그래프"));
        let scale = Scale {
            rect: Rect::from_min_max(outer.min + vec2(40.0, 14.0), outer.max - vec2(18.0, 28.0)),
        };

        let hovered = self.interact(ui, &response, scale, model);

        let painter = ui.painter_at(outer);
        painter.rect_filled(outer, theme::CARD_RADIUS, theme::SURFACE);
        paint_grid(&painter, scale);
        // Curves may leave the range, the labels must stay readable.
        let plot = ui.painter_at(scale.rect.expand2(vec2(1.0, 8.0)).intersect(outer));
        if let Some(spectrum) = spectrum {
            paint_spectrum(&plot, scale, spectrum);
        }
        let profile = &model.session.profile;
        let enabled = model.session.enabled;
        paint_curve(&plot, scale, profile, live, model.selected_band, enabled);
        paint_travel(&plot, scale, profile, live, enabled);
        paint_nodes(
            &painter,
            scale,
            profile,
            model.selected_band,
            hovered,
            enabled,
        );

        if let Some(band) = hovered.and_then(|i| profile.bands.get(i)) {
            paint_readout(ui, scale, band);
        } else if profile.bands.is_empty() {
            painter.text(
                scale.rect.center() - vec2(0.0, 24.0),
                Align2::CENTER_CENTER,
                "더블클릭하면 조절점이 추가됩니다",
                theme::regular(14.0),
                theme::MUTED,
            );
        }

        let menu_band = self.menu_band;
        response.context_menu(|ui| match menu_band {
            Some(index) if index < model.session.profile.bands.len() => {
                band_menu(ui, model, index);
            }
            _ => {
                if ui.button("모두 0으로").clicked() {
                    model.reset_gains();
                }
            }
        });
    }

    /// Applies pointer input and returns the highlighted band.
    fn interact(
        &mut self,
        ui: &Ui,
        response: &Response,
        scale: Scale,
        model: &mut Model,
    ) -> Option<usize> {
        let nearest = |model: &Model, at: Pos2| {
            let bands = model.session.profile.bands.iter().enumerate();
            bands
                .map(|(i, b)| {
                    // Prefer the selected band where nodes overlap.
                    let bonus = if model.selected_band == Some(i) {
                        4.0
                    } else {
                        0.0
                    };
                    (i, scale.node(b).distance(at) - bonus)
                })
                .filter(|(_, distance)| *distance < GRAB_RADIUS)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        };
        let pressed_at = ui.input(|i| i.pointer.press_origin());
        let pointer = response.interact_pointer_pos().or(response.hover_pos());

        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = pressed_at
            && let Some(index) = nearest(model, origin)
        {
            let node = scale.node(&model.session.profile.bands[index]);
            self.drag = Some((index, node - origin));
            model.selected_band = Some(index);
        }
        // The band may have been deleted in the meantime.
        self.drag
            .take_if(|(index, _)| !response.dragged() || model.selected_band != Some(*index));
        if let (Some((index, offset)), Some(pointer)) = (self.drag, pointer)
            && let Some(band) = model.session.profile.bands.get_mut(index)
        {
            let target = pointer + offset;
            band.freq = tidy_freq(scale.freq(target.x));
            if band.kind.has_gain() {
                band.gain_db = tidy_gain(scale.gain(target.y));
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            return Some(index);
        }

        let at = pointer?;
        let hovered = nearest(model, at);
        if response.secondary_clicked() {
            self.menu_band = hovered;
            if hovered.is_some() {
                model.selected_band = hovered;
            }
        }
        if response.double_clicked() {
            match hovered {
                Some(index) => model.session.profile.bands[index].gain_db = 0.0,
                None if scale.rect.contains(at) => {
                    model.add_band(tidy_freq(scale.freq(at.x)), tidy_gain(scale.gain(at.y)));
                }
                None => {}
            }
        } else if response.clicked() {
            model.selected_band = hovered;
        }
        if let Some(index) = hovered
            && response.hovered()
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            let notches = wheel_notches(ui);
            if notches != 0.0 {
                let band = &mut model.session.profile.bands[index];
                band.q = scroll_q(band.q, notches);
                model.selected_band = Some(index);
            }
        }
        hovered
    }
}

/// Scrolling up makes the band wider.
fn scroll_q(q: f32, notches: f32) -> f32 {
    let q = (q * 1.12f32.powf(-notches)).clamp(*ranges::Q.start(), *ranges::Q.end());
    (q * 100.0).round() / 100.0
}

fn paint_grid(painter: &egui::Painter, scale: Scale) {
    let rect = scale.rect;
    let font = theme::regular(11.0);
    for freq in [
        20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0, 20_000.0,
    ] {
        let x = scale.x(freq);
        painter.vline(x, rect.y_range(), Stroke::new(1.0, theme::LINE));
        painter.text(
            pos2(x, rect.bottom() + 8.0),
            Align2::CENTER_TOP,
            short_freq(freq),
            font.clone(),
            theme::MUTED,
        );
    }
    // Rough guide for people who do not think in frequencies.
    for (low, high, name) in [
        (20.0, 150.0, "저음·폭발음"),
        (300.0, 2000.0, "목소리"),
        (2000.0, 5000.0, "발소리"),
        (7000.0, 20_000.0, "고음"),
    ] {
        painter.text(
            pos2((scale.x(low) + scale.x(high)) / 2.0, rect.top() + 2.0),
            Align2::CENTER_TOP,
            name,
            font.clone(),
            theme::FAINT,
        );
    }
    for db in [-12.0, -6.0, 0.0, 6.0, 12.0f32] {
        let y = scale.y(db);
        let color = if db == 0.0 { theme::HOVER } else { theme::LINE };
        painter.hline(rect.x_range(), y, Stroke::new(1.0, color));
        let label = if db == 0.0 {
            "0".into()
        } else {
            format!("{db:+.0}")
        };
        painter.text(
            pos2(rect.left() - 10.0, y),
            Align2::RIGHT_CENTER,
            label,
            font.clone(),
            theme::MUTED,
        );
    }
}

fn paint_spectrum(painter: &egui::Painter, scale: Scale, spectrum: &Analyzer) {
    if spectrum.is_silent() {
        return;
    }
    const CEILING_DB: f32 = -6.0;
    let bottom = scale.rect.bottom();
    let points: Vec<Pos2> = spectrum
        .levels()
        .iter()
        .enumerate()
        .map(|(i, level)| {
            let t = (level - Analyzer::FLOOR_DB) / (CEILING_DB - Analyzer::FLOOR_DB);
            let height = t.clamp(0.0, 1.0) * scale.rect.height();
            pos2(scale.x(spectrum.frequency(i)), bottom - height)
        })
        .collect();
    painter.add(area(&points, bottom, theme::RAISED));
}

/// A band with the gain it has at the moment.
pub fn momentary(band: &Band, index: usize, live: Option<&Follower>) -> Band {
    let mut band = *band;
    if band.is_dynamic() {
        band.gain_db *= live.map_or(0.0, |live| live.share(index));
    }
    band
}

/// The curve at the moment. A dashed one shows how far dynamic bands can take it.
fn paint_curve(
    painter: &egui::Painter,
    scale: Scale,
    profile: &Profile,
    live: Option<&Follower>,
    selected: Option<usize>,
    enabled: bool,
) {
    let zero = scale.y(0.0);
    let color = if enabled { theme::ACCENT } else { theme::FAINT };

    let sum = |bands: &mut dyn Iterator<Item = Band>| {
        let sections: Vec<Coeffs> = bands
            .filter(Band::is_active)
            .map(|b| Coeffs::new(&b, SAMPLE_RATE))
            .collect();
        scale.curve(|f| sections.iter().map(|c| c.response_db(f, SAMPLE_RATE)).sum())
    };
    let bands = profile.bands.iter().enumerate();
    let total = sum(&mut bands.map(|(i, b)| momentary(b, i, live)));

    painter.add(area(&total, zero, color.gamma_multiply(0.10)));
    if profile.bands.iter().any(Band::is_dynamic) {
        let full = sum(&mut profile.bands.iter().copied());
        let stroke = Stroke::new(1.0, color.gamma_multiply(0.55));
        painter.extend(Shape::dashed_line(&full, stroke, 4.0, 4.0));
    }
    if let Some(band) = selected.and_then(|i| profile.bands.get(i))
        && band.is_active()
    {
        let own = scale.curve(|f| band.response_db(f, SAMPLE_RATE));
        painter.add(Shape::line(
            own,
            Stroke::new(1.0, color.gamma_multiply(0.45)),
        ));
    }
    painter.add(Shape::line(total, Stroke::new(2.0, color)));
}

/// Shows on dynamic bands where the gain is between zero and the node.
fn paint_travel(
    painter: &egui::Painter,
    scale: Scale,
    profile: &Profile,
    live: Option<&Follower>,
    enabled: bool,
) {
    let color = if enabled { theme::ACCENT } else { theme::FAINT };
    let bands = profile.bands.iter().enumerate();
    for (i, band) in bands.filter(|(_, b)| b.is_dynamic()) {
        let node = scale.node(band);
        let now = scale.node(&momentary(band, i, live));
        let zero = pos2(node.x, scale.y(0.0));
        painter.line_segment([zero, node], Stroke::new(3.0, theme::TRACK));
        painter.line_segment([zero, now], Stroke::new(3.0, color));
    }
}

fn paint_nodes(
    painter: &egui::Painter,
    scale: Scale,
    profile: &Profile,
    selected: Option<usize>,
    hovered: Option<usize>,
    enabled: bool,
) {
    // The selected node goes last so that it is never covered.
    let order = (0..profile.bands.len())
        .filter(|i| Some(*i) != selected)
        .chain(selected);
    for index in order {
        let Some(band) = profile.bands.get(index) else {
            continue;
        };
        let center = scale.node(band);
        let color = if enabled && band.enabled {
            theme::ACCENT
        } else {
            theme::FAINT
        };
        if Some(index) == selected {
            painter.circle_filled(center, 13.0, color.gamma_multiply(0.22));
            painter.circle_filled(center, 7.0, color);
        } else {
            let radius = if Some(index) == hovered { 7.0 } else { 5.5 };
            painter.circle(center, radius, theme::SURFACE, Stroke::new(2.0, color));
            if band.is_dynamic() {
                painter.circle_filled(center, radius - 3.0, color);
            }
        }
    }
}

fn paint_readout(ui: &Ui, scale: Scale, band: &Band) {
    let mut text = format!("{} Hz", short_freq(band.freq));
    if band.kind.has_gain() {
        text += &format!("   {} dB", signed_db(band.gain_db));
    }
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text, theme::semibold(12.0), theme::TEXT);
    let size = galley.size() + vec2(20.0, 12.0);
    let node = scale.node(band);
    let above = node.y - 22.0 - size.y;
    let y = if above > scale.rect.top() {
        above
    } else {
        node.y + 22.0
    };
    let x = (node.x - size.x / 2.0).clamp(scale.rect.left(), scale.rect.right() - size.x);
    let rect = Rect::from_min_size(pos2(x, y), size);
    painter.rect_filled(rect, theme::RADIUS, theme::HOVER);
    painter.galley(rect.min + vec2(10.0, 6.0), galley, theme::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_round_trips() {
        let scale = Scale {
            rect: Rect::from_min_size(pos2(10.0, 20.0), vec2(700.0, 300.0)),
        };
        for freq in [20.0, 440.0, 20_000.0] {
            assert!((scale.freq(scale.x(freq)) / freq - 1.0).abs() < 1e-3);
        }
        assert!((scale.gain(scale.y(-7.5)) + 7.5).abs() < 1e-3);
        assert_eq!(scale.gain(-1000.0), 15.0);
    }

    #[test]
    fn tidy_values() {
        assert_eq!(tidy_freq(63.4), 63.0);
        assert_eq!(tidy_freq(1234.0), 1250.0);
        assert_eq!(tidy_gain(0.2), 0.0);
        assert_eq!(tidy_gain(-3.16), -3.2);
        assert_eq!(scroll_q(12.0, -3.0), 12.0);
        assert!(scroll_q(1.0, 1.0) < 1.0);
    }
}
