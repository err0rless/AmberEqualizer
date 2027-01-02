//! The sound, the curve that shapes it, and a knob for every band.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Pos2, Rangef, Rect, Response, Sense, Shape,
    Stroke, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use eq_core::{Analyzer, Band, Coeffs, Follower, Profile, ranges, tr};

use super::bands::{band_menu, kind_name, nudge};
use super::clicks::double_clicked;
use super::glass;
use super::menus::{context_menu, item};
use super::motion::{self, Bob, Spring};
use super::widgets::{area, arrows, short_freq, signed_db, text, wheel_notches};
use crate::model::Model;
use crate::theme;

const SAMPLE_RATE: f32 = 48_000.0;
/// Displayed gain range.
const SPAN_DB: f32 = 18.0;
const MIN_FREQ: f32 = 20.0;
const MAX_FREQ: f32 = 20_000.0;
/// How far from a knob it can still be grabbed, and how far from the line below it.
const KNOB_REACH: f32 = 17.0;
const LINE_REACH: f32 = 13.0;
/// Sideways, before a knob gives in. So the frequency stays when only the gain is meant.
const STICKY: f32 = 8.0;
/// A scroll that pauses for longer is another one.
const SCROLL_PAUSE: f64 = 0.4;

/// What is under the pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grip {
    /// Changes frequency and gain, the wheel the width.
    Knob,
    /// Only changes the gain.
    Line,
}

struct Drag {
    index: usize,
    grip: Grip,
    /// From the pointer to the knob.
    offset: Vec2,
    from: Pos2,
}

#[derive(Default)]
pub struct Graph {
    drag: Option<Drag>,
    menu_band: Option<usize>,
    /// What the wheel is changing, and until when nothing else.
    scroll: Option<(usize, Grip, f64)>,
    look: Looks,
}

/// Where the parts of the graph are.
#[derive(Clone, Copy)]
struct Places {
    window: Rect,
    canvas: Rect,
    /// From the lowest to the highest frequency.
    plot: Rect,
}

/// From the edges of what can be clicked to the plot.
const LEFT: f32 = 46.0;
const RIGHT: f32 = 30.0;
const TOP: f32 = 4.0;
const BOTTOM: f32 = 24.0;
/// From the ends of the lines to the numbers and names.
const VALUES: f32 = 13.0;
const FREQUENCIES: f32 = 14.0;
const NAMES: f32 = 34.0;
/// The lines of the grid.
const GRID: [f32; 5] = [-12.0, -6.0, 0.0, 6.0, 12.0];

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

    /// Also for places beyond the range.
    fn any_freq(&self, x: f32) -> f32 {
        let t = (x - self.rect.left()) / self.rect.width();
        MIN_FREQ * (MAX_FREQ / MIN_FREQ).powf(t)
    }

    fn freq(&self, x: f32) -> f32 {
        self.any_freq(x).clamp(MIN_FREQ, MAX_FREQ)
    }

    fn gain(&self, y: f32) -> f32 {
        let db = (self.rect.center().y - y) / (self.rect.height() / 2.0) * SPAN_DB;
        db.clamp(*ranges::GAIN.start(), *ranges::GAIN.end())
    }

    fn node(&self, band: &Band) -> Pos2 {
        pos2(self.x(band.freq), self.y(height_of(band)))
    }

    /// Where the lines end that the knobs move on.
    fn ends(&self) -> [f32; 2] {
        [ranges::GAIN.end(), ranges::GAIN.start()].map(|db| self.y(*db))
    }
}

/// Of the knob, in decibels.
fn height_of(band: &Band) -> f32 {
    if band.kind.has_gain() {
        band.gain_db
    } else {
        0.0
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

/// Scrolling up makes the band wider.
fn scroll_q(q: f32, notches: f32) -> f32 {
    let q = (q * 1.12f32.powf(-notches)).clamp(*ranges::Q.start(), *ranges::Q.end());
    (q * 100.0).round() / 100.0
}

/// The way of a knob to the side. It starts slowly and catches up with the pointer.
fn unstick(way: f32) -> f32 {
    let beyond = ((way.abs() - STICKY) / (3.0 * STICKY)).clamp(0.0, 1.0);
    if way.abs() <= STICKY {
        return 0.0;
    }
    way - way.signum() * STICKY * (1.0 - beyond)
}

impl Graph {
    /// What can be clicked lies in `canvas`, but the sound and the curve go on up to the
    /// edges of the window.
    #[expect(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        (window, canvas): (Rect, Rect),
        model: &mut Model,
        spectrum: Option<&Analyzer>,
        live: Option<&Follower>,
        correction: &[Band],
        is_original: bool,
    ) {
        let plot = Rect::from_min_max(
            canvas.min + vec2(LEFT, TOP),
            canvas.max - vec2(RIGHT, BOTTOM),
        );
        let places = Places {
            window,
            canvas,
            plot,
        };
        let id = ui.id().with("graph");
        // It has no use for the keyboard, the bands have.
        let response = ui.interact(places.canvas, id, Sense::CLICK | Sense::DRAG);
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Other,
                true,
                tr("주파수 응답 그래프", "Frequency response graph"),
            )
        });
        let scale = Scale { rect: places.plot };
        let touched = self.interact(ui, &response, scale, model);
        for index in 0..model.session.profile.bands.len() {
            band_slider(ui, id.with(index), scale, model, index);
        }

        // A knob answers to the press, although it only moves with the pointer later.
        let pressed_at = ui.input(|i| {
            let origin = i.pointer.press_origin();
            origin.filter(|_| i.pointer.primary_down() && !response.dragged())
        });
        let pressed = pressed_at
            .filter(|_| response.is_pointer_button_down_on())
            .and_then(|at| Self::grip(scale, model, at));
        let held = match &self.drag {
            Some(drag) => Some(drag.index),
            None => pressed.map(|(index, _)| index),
        };
        let is_held = ui.input(|i| i.pointer.any_down() && !i.pointer.any_pressed());
        let profile = &model.session.profile;
        let state = State {
            enabled: model.session.enabled,
            is_original,
        };
        let moves = self
            .look
            .follow(ui, scale, places.window, profile, state, live, is_held);
        if moves {
            ui.ctx().request_repaint();
        }
        let is_corrected = state.enabled && !correction.is_empty();
        if is_corrected {
            // The last one stays while it goes.
            let bands = correction.iter().copied();
            self.look.correction.update(scale, places.window, bands);
        }
        let painting = Painting {
            ui,
            places,
            scale,
            profile,
            looks: &self.look,
            selected: model.selected_band,
            touched: touched.or(held),
            held,
            lit: motion::on(ui.ctx(), id.with("lit"), state.enabled, Spring::SMOOTH),
            heard: motion::on(ui.ctx(), id.with("heard"), !is_original, Spring::QUICK),
            corrected: motion::on(
                ui.ctx(),
                id.with("corrected"),
                is_corrected && !is_original,
                Spring::SMOOTH,
            ),
        };
        painting.grid();
        if let Some(spectrum) = spectrum {
            painting.spectrum(spectrum);
        }
        painting.lines(live);
        painting.corrected_curve();
        painting.curve();
        painting.knobs(id);
        painting.decibels(id);
        painting.labels();

        let menu_band = self.menu_band;
        context_menu(&response, |ui| match menu_band {
            Some(index) if index < model.session.profile.bands.len() => {
                band_menu(ui, model, index);
            }
            _ => {
                if item(ui, tr("모두 0으로", "Set all to 0")).clicked() {
                    model.reset_gains();
                }
            }
        });
    }

    /// Finds what is under the pointer. The knobs come first, then the lines.
    fn grip(scale: Scale, model: &Model, at: Pos2) -> Option<(usize, Grip)> {
        let nearest = |distance: &dyn Fn(Pos2) -> f32, reach: f32| {
            let bands = model.session.profile.bands.iter().enumerate();
            bands
                .map(|(i, band)| {
                    // Prefer the selected band where they overlap.
                    let bonus = if model.selected_band == Some(i) {
                        4.0
                    } else {
                        0.0
                    };
                    (i, distance(scale.node(band)) - bonus)
                })
                .filter(|(_, distance)| *distance < reach)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        };
        let knob = nearest(&|node| node.distance(at), KNOB_REACH);
        let line = || {
            // With the numbers above and below.
            let [top, bottom] = scale.ends();
            let is_near = (top - 2.0 * VALUES..=bottom + 2.0 * FREQUENCIES).contains(&at.y);
            nearest(&|node| (node.x - at.x).abs(), LINE_REACH).filter(|_| is_near)
        };
        knob.map(|i| (i, Grip::Knob))
            .or_else(|| line().map(|i| (i, Grip::Line)))
    }

    /// Applies pointer input and returns the band under the pointer.
    fn interact(
        &mut self,
        ui: &Ui,
        response: &Response,
        scale: Scale,
        model: &mut Model,
    ) -> Option<usize> {
        let pressed_at = ui.input(|i| i.pointer.press_origin());
        let pointer = response.interact_pointer_pos().or(response.hover_pos());

        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(from) = pressed_at
            && let Some((index, grip)) = Self::grip(scale, model, from)
        {
            self.drag = Some(Drag {
                index,
                grip,
                offset: scale.node(&model.session.profile.bands[index]) - from,
                from,
            });
            model.selected_band = Some(index);
        }
        // The band may have been deleted in the meantime.
        self.drag
            .take_if(|drag| !response.dragged() || model.selected_band != Some(drag.index));
        if let (Some(drag), Some(pointer)) = (&self.drag, pointer)
            && let Some(band) = model.session.profile.bands.get_mut(drag.index)
        {
            let has_gain = band.kind.has_gain();
            if drag.grip == Grip::Knob {
                let way = pointer.x - drag.from.x;
                // Without a gain there is only one way to go.
                let way = if has_gain { unstick(way) } else { way };
                if way != 0.0 {
                    band.freq = tidy_freq(scale.freq(drag.from.x + drag.offset.x + way));
                }
            }
            if has_gain {
                band.gain_db = tidy_gain(scale.gain(pointer.y + drag.offset.y));
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            return Some(drag.index);
        }

        let at = pointer?;
        let hovered = Self::grip(scale, model, at);
        let band = hovered.map(|(index, _)| index);
        if response.secondary_clicked() {
            self.menu_band = band;
            if band.is_some() {
                model.selected_band = band;
            }
        }
        if double_clicked(response) {
            match band {
                Some(index) => model.session.profile.bands[index].gain_db = 0.0,
                None if scale.rect.contains(at) => {
                    model.add_band(tidy_freq(scale.freq(at.x)), tidy_gain(scale.gain(at.y)));
                }
                None => {}
            }
        } else if response.clicked() {
            model.selected_band = band;
        }
        if !response.hovered() {
            return None;
        }
        if let Some((_, grip)) = hovered {
            ui.ctx().set_cursor_icon(match grip {
                Grip::Knob => CursorIcon::Grab,
                Grip::Line => CursorIcon::ResizeVertical,
            });
        }
        self.scroll(ui, hovered, model);
        band
    }

    /// The knob moves while the wheel turns, but the wheel must not do something else then.
    fn scroll(&mut self, ui: &Ui, hovered: Option<(usize, Grip)>, model: &mut Model) {
        let notches = wheel_notches(ui);
        if notches == 0.0 {
            return;
        }
        let now = ui.input(|i| i.time);
        let last = self.scroll.filter(|(index, _, until)| {
            now < *until && hovered.is_some_and(|(hovered, _)| hovered == *index)
        });
        let Some((index, grip)) = last.map(|(i, grip, _)| (i, grip)).or(hovered) else {
            return;
        };
        self.scroll = Some((index, grip, now + SCROLL_PAUSE));
        let band = &mut model.session.profile.bands[index];
        match grip {
            Grip::Knob => band.q = scroll_q(band.q, notches),
            Grip::Line => nudge(band, notches),
        }
        model.selected_band = Some(index);
    }
}

/// Makes a band reachable for the keyboard and for screen readers. The pointer belongs to
/// the graph.
fn band_slider(ui: &Ui, id: egui::Id, scale: Scale, model: &mut Model, index: usize) {
    let band = &mut model.session.profile.bands[index];
    let x = scale.node(band).x;
    let column = Rect::from_x_y_ranges(x - LINE_REACH..=x + LINE_REACH, scale.rect.y_range());
    let response = ui.interact(column, id, Sense::focusable_noninteractive());
    let name = format!("{} Hz {}", short_freq(band.freq), kind_name(band.kind));
    response.widget_info(|| WidgetInfo::slider(true, height_of(band) as f64, &name));
    if !response.has_focus() {
        return;
    }
    let steps = arrows(ui, id, [false, true]).y;
    if steps != 0.0 {
        nudge(band, steps);
    }
    if response.gained_focus() || steps != 0.0 {
        model.selected_band = Some(index);
    }
}

/// A band with the gain it has at the moment.
pub fn momentary(band: &Band, index: usize, live: Option<&Follower>) -> Band {
    let mut band = *band;
    if band.is_dynamic() {
        band.gain_db *= live.map_or(0.0, |live| live.share(index));
    }
    band
}

/// A curve that is only calculated when something has changed.
#[derive(Default)]
struct Curve {
    bands: Vec<Band>,
    places: Option<(Rect, Rect)>,
    /// Decibels at even distances.
    values: Vec<f32>,
    /// Those of the curve before.
    before: Vec<f32>,
}

impl Curve {
    /// Points between two values.
    const STEP: f32 = 3.0;

    /// Returns whether it is another one now.
    fn update(&mut self, scale: Scale, window: Rect, bands: impl Iterator<Item = Band>) -> bool {
        let bands: Vec<Band> = bands.filter(Band::is_active).collect();
        let places = Some((scale.rect, window));
        if self.bands == bands && self.places == places {
            return false;
        }
        let sections: Vec<Coeffs> = bands.iter().map(|b| Coeffs::new(b, SAMPLE_RATE)).collect();
        let count = (window.width() / Self::STEP).ceil().max(1.0) as usize;
        std::mem::swap(&mut self.values, &mut self.before);
        self.values.clear();
        self.values.extend((0..=count).map(|i| {
            let x = window.left() + i as f32 * Self::STEP;
            let freq = scale.any_freq(x).clamp(4.0, 0.499 * SAMPLE_RATE);
            let sum: f32 = sections
                .iter()
                .map(|c| c.response_db(freq, SAMPLE_RATE))
                .sum();
            // Far below the window.
            sum.clamp(-6.0 * SPAN_DB, 6.0 * SPAN_DB)
        }));
        (self.bands, self.places) = (bands, places);
        true
    }

    fn index(window: Rect, x: f32) -> usize {
        ((x - window.left()) / Self::STEP).round().max(0.0) as usize
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct State {
    enabled: bool,
    is_original: bool,
}

/// What is visible on the way from one sound to the next one.
#[derive(Default)]
struct Looks {
    now: Curve,
    /// As far as dynamic bands can take it.
    full: Curve,
    /// What the headphones need, which comes on top.
    correction: Curve,
    /// Of the last frame.
    profile: Profile,
    state: State,
    /// How far the curve is still away from where it belongs.
    ways: Vec<Bob>,
    knobs: Vec<Knob>,
}

/// How far a knob is still away.
#[derive(Clone, Copy, Default)]
struct Knob {
    /// As a share of the width, and in decibels.
    way: [Bob; 2],
    /// It is new.
    growth: Bob,
}

impl Looks {
    /// Returns whether something moves.
    #[expect(clippy::too_many_arguments)]
    fn follow(
        &mut self,
        ui: &Ui,
        scale: Scale,
        window: Rect,
        profile: &Profile,
        state: State,
        live: Option<&Follower>,
        is_held: bool,
    ) -> bool {
        let share = |freq: f32| (freq / MIN_FREQ).ln() / (MAX_FREQ / MIN_FREQ).ln();
        let jumps = self.state.is_original != state.is_original
            || (self.profile.bands != profile.bands && !is_held);
        let bands = profile.bands.iter().enumerate();
        let bands = bands.map(|(i, band)| momentary(band, i, live));
        let is_new = self.now.update(scale, window, bands);
        self.full
            .update(scale, window, profile.bands.iter().copied());
        let last = if is_new {
            &self.now.before
        } else {
            &self.now.values
        };
        let fits = last.len() == self.now.values.len() && !motion::is_still(ui.ctx());
        if !fits {
            self.ways.clear();
        } else if jumps {
            self.ways.resize(last.len(), Bob::default());
            let part = |is_original: bool| if is_original { 0.0 } else { 1.0 };
            let before = part(self.state.is_original);
            let after = part(state.is_original);
            let values = last.iter().zip(&self.now.values);
            for (way, (old, new)) in self.ways.iter_mut().zip(values) {
                way.place += before * old - after * new;
            }
        }

        if self.profile.bands != profile.bands {
            let known = self.profile.bands.iter().zip(&self.knobs);
            let known: Vec<(Band, Knob)> = known.map(|(b, k)| (*b, *k)).collect();
            let knobs = profile.bands.iter().enumerate().map(|(i, band)| {
                let is_same = |(old, _): &&(Band, Knob)| (old.freq / band.freq - 1.0).abs() < 0.01;
                let same = known.iter().find(is_same);
                let same =
                    same.or_else(|| known.get(i).filter(|_| known.len() == profile.bands.len()));
                if is_held && known.len() == profile.bands.len() {
                    return known[i].1;
                }
                let Some((old, knob)) = same.filter(|_| fits) else {
                    // It rises from the old curve.
                    let i = Curve::index(window, scale.x(band.freq));
                    let start = last.get(i).copied().unwrap_or_default();
                    let height = start - height_of(band);
                    let there = if fits { 1.0 } else { 0.0 };
                    return Knob {
                        way: [Bob::default(), Bob::at(height * there)],
                        growth: Bob::at(there),
                    };
                };
                let mut knob = *knob;
                knob.way[0].place += share(old.freq) - share(band.freq);
                knob.way[1].place += height_of(old) - height_of(band);
                knob
            });
            self.knobs = knobs.collect();
        }
        self.profile.clone_from(profile);
        self.state = state;

        let (slow, fast) = (Spring::SMOOTH.step(ui.ctx()), Spring::SNAPPY.step(ui.ctx()));
        self.ways.iter_mut().for_each(|way| way.follow(slow));
        if self.ways.iter().all(|way| way.is_at_rest(0.03)) {
            self.ways.clear();
        }
        let mut moves = !self.ways.is_empty();
        for knob in &mut self.knobs {
            let Knob {
                way: [x, y],
                growth,
            } = knob;
            for (bob, least) in [(x, 0.0002), (y, 0.03), (growth, 0.01)] {
                bob.follow(fast);
                if bob.is_at_rest(least) {
                    *bob = Bob::default();
                } else {
                    moves = true;
                }
            }
        }
        moves
    }

    /// Where the curve is painted.
    fn points(&self, curve: &Curve, scale: Scale, window: Rect) -> Vec<Pos2> {
        let points = curve.values.iter().enumerate().map(|(i, db)| {
            let db = if self.state.is_original { 0.0 } else { *db };
            let way = self.ways.get(i).map_or(0.0, |way| way.place);
            let x = window.left() + i as f32 * Curve::STEP;
            pos2(x, scale.y(db + way))
        });
        points.collect()
    }

    fn knob(&self, scale: Scale, band: &Band, index: usize) -> (Pos2, f32) {
        let knob = self.knobs.get(index).copied().unwrap_or_default();
        let [x, y] = knob.way.map(|way| way.place);
        let pixels = scale.rect.height() / 2.0 / SPAN_DB;
        let node = scale.node(band) + vec2(x * scale.rect.width(), -y * pixels);
        (node, (1.0 - knob.growth.place).clamp(0.0, 1.2))
    }
}

/// From a line of the grid to the middle of its number. That is above it, unless the
/// curve passes there and not below.
fn aside(line: f32, curve: Rangef) -> f32 {
    const WAY: f32 = 9.0;
    /// Half of the height that a number needs.
    const HALF: f32 = 8.0;
    let is_free = |way: f32| {
        let middle = line + way;
        curve.max <= middle - HALF || curve.min >= middle + HALF
    };
    if !is_free(-WAY) && is_free(WAY) {
        WAY
    } else {
        -WAY
    }
}

struct Painting<'a> {
    ui: &'a Ui,
    places: Places,
    scale: Scale,
    profile: &'a Profile,
    looks: &'a Looks,
    selected: Option<usize>,
    touched: Option<usize>,
    held: Option<usize>,
    /// The equalizer is on, 0 to 1.
    lit: f32,
    /// And it plays with these settings.
    heard: f32,
    /// And with the correction for the headphones.
    corrected: f32,
}

impl Painting<'_> {
    fn painter(&self) -> egui::Painter {
        self.ui.painter_at(self.places.window)
    }

    fn color(&self, is_on: bool) -> Color32 {
        let lit = if is_on { self.lit } else { 0.0 };
        theme::FAINT.lerp_to_gamma(theme::ACCENT, lit)
    }

    fn grid(&self) {
        let painter = self.painter();
        for db in GRID {
            let color = if db == 0.0 {
                theme::FILL_PRESSED
            } else {
                theme::LINE.gamma_multiply(0.7)
            };
            let window = self.places.window.x_range();
            painter.hline(window, self.scale.y(db), Stroke::new(1.0, color));
        }
    }

    /// The numbers of the grid. They step aside for the curve.
    fn decibels(&self, id: egui::Id) {
        let painter = self.painter();
        let right = self.scale.rect.left() - 16.0;
        let curve = self.curves_between(right - 20.0, right);
        for db in GRID {
            let line = self.scale.y(db);
            let id = id.with(("number", db as i32));
            let way = aside(line, curve);
            let way = motion::follow(self.ui.ctx(), id, way, Spring::SNAPPY);
            let at = pos2(right, line + way);
            let number = if db == 0.0 {
                "0".into()
            } else {
                format!("{db:+.0}")
            };
            let (font, color) = (theme::regular(11.0), self.shade(at));
            text(&painter, at, Align2::RIGHT_CENTER, number, font, color);
        }
    }

    /// The highest and the lowest place of the curve there, once it has arrived.
    fn curve_between(&self, left: f32, right: f32) -> Rangef {
        let [from, to] = [left, right].map(|x| Curve::index(self.places.window, x));
        let values = self.looks.full.values.get(from..=to).unwrap_or_default();
        let heights = values.iter().map(|db| {
            let is_flat = self.looks.state.is_original;
            self.scale.y(if is_flat { 0.0 } else { *db })
        });
        heights.fold(Rangef::NOTHING, |range, y| {
            Rangef::new(range.min.min(y), range.max.max(y))
        })
    }

    /// Together with the one that is heard.
    fn curves_between(&self, left: f32, right: f32) -> Rangef {
        let own = self.curve_between(left, right);
        if self.corrected < 0.5 {
            return own;
        }
        let [from, to] = [left, right].map(|x| Curve::index(self.places.window, x));
        let places = self
            .looks
            .full
            .values
            .iter()
            .zip(&self.looks.correction.values);
        let places = places.skip(from).take(to + 1 - from);
        places.fold(own, |range, (db, more)| {
            let y = self.scale.y(db + more);
            Rangef::new(range.min.min(y), range.max.max(y))
        })
    }

    /// The colour of a number. It is brighter where the one of the curve lies behind it.
    fn shade(&self, at: Pos2) -> Color32 {
        let zero = self.scale.y(0.0);
        let curve = self.curve_between(at.x, at.x);
        let is_covered = if at.y > zero {
            curve.max > at.y
        } else {
            curve.min < at.y
        };
        let more = if is_covered { 0.3 } else { 0.0 };
        theme::MUTED.lerp_to_gamma(theme::TEXT, more)
    }

    fn spectrum(&self, spectrum: &Analyzer) {
        if spectrum.is_silent() {
            return;
        }
        const CEILING_DB: f32 = -6.0;
        let window = self.places.window;
        let plot = self.scale.rect;
        let levels = spectrum.levels().iter().enumerate();
        let mut points: Vec<Pos2> = levels
            .map(|(i, level)| {
                let t = (level - Analyzer::FLOOR_DB) / (CEILING_DB - Analyzer::FLOOR_DB);
                let height = t.clamp(0.0, 1.0) * plot.height();
                pos2(self.scale.x(spectrum.frequency(i)), plot.bottom() - height)
            })
            .collect();
        // It goes on below the panels.
        if let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) {
            points.insert(0, pos2(window.left(), first.y.midpoint(plot.bottom())));
            points.push(pos2(window.right(), last.y));
        }
        let colors = [theme::FILL_PRESSED, theme::FILL.gamma_multiply(0.35)];
        self.painter().add(area(&points, window.bottom(), colors));
    }

    /// The lines that the knobs move on.
    fn lines(&self, live: Option<&Follower>) {
        let painter = self.painter();
        let ends = self.scale.ends();
        let zero = self.scale.y(0.0);
        for (i, band) in self.profile.bands.iter().enumerate() {
            let (node, growth) = self.looks.knob(self.scale, band, i);
            let bar = |from: f32, to: f32| {
                let (top, bottom) = (from.min(to), from.max(to));
                Rect::from_x_y_ranges(node.x - 2.0..=node.x + 2.0, top..=bottom)
            };
            let round = CornerRadius::same(2);
            let clear = growth.min(1.0) * (0.35 + 0.65 * self.heard);
            let is_touched = self.touched == Some(i) || self.selected == Some(i);
            let line = if is_touched {
                theme::FILL_HOVER
            } else {
                theme::FILL
            };
            painter.rect_filled(bar(ends[0], ends[1]), round, line.gamma_multiply(clear));
            if !band.kind.has_gain() {
                continue;
            }
            let color = self.color(band.enabled);
            if band.is_dynamic() {
                // The part of the gain that applies at the moment is brighter.
                let share = live.map_or(0.0, |live| live.share(i));
                let now = zero + (node.y - zero) * share;
                let rest = theme::FAINT.gamma_multiply(0.8 * clear);
                painter.rect_filled(bar(zero, node.y), round, rest);
                painter.rect_filled(bar(zero, now), round, color.gamma_multiply(clear));
            } else {
                let color = color.gamma_multiply(0.62 * clear);
                painter.rect_filled(bar(zero, node.y), round, color);
            }
        }
    }

    /// What is heard: the curve of the preset with the correction for the headphones. It
    /// comes out of the other one, which the knobs belong to.
    fn corrected_curve(&self) {
        let window = self.places.window;
        let values = &self.looks.correction.values;
        let mut points = self.looks.points(&self.looks.now, self.scale, window);
        if self.corrected < 0.01 || values.len() != points.len() {
            return;
        }
        let pixels = self.scale.y(0.0) - self.scale.y(1.0);
        for (point, more) in points.iter_mut().zip(values) {
            point.y -= more * pixels * self.corrected;
        }
        let color = theme::HEARD.gamma_multiply(self.corrected.min(1.0));
        let painter = self
            .painter()
            .with_clip_rect(window.with_min_y(self.places.canvas.top()));
        painter.add(Shape::line(points, Stroke::new(1.8, color)));
    }

    /// The curve at the moment. A dashed one shows how far dynamic bands can take it.
    fn curve(&self) {
        let window = self.places.window;
        let painter = self
            .painter()
            .with_clip_rect(window.with_min_y(self.places.canvas.top()));
        let color = self.color(true);
        let points = self.looks.points(&self.looks.now, self.scale, window);
        let fill = [color.gamma_multiply(0.26), color.gamma_multiply(0.02)];
        painter.add(area(&points, self.scale.y(0.0), fill));
        if self.profile.bands.iter().any(Band::is_dynamic) {
            let full = self.looks.points(&self.looks.full, self.scale, window);
            let stroke = Stroke::new(1.2, color.gamma_multiply(0.6));
            painter.extend(Shape::dashed_line(&full, stroke, 4.0, 5.0));
        }
        let glow = Stroke::new(8.0, color.gamma_multiply(0.10));
        painter.add(Shape::line(points.clone(), glow));
        painter.add(Shape::line(points, Stroke::new(2.4, color)));
    }

    fn knobs(&self, id: egui::Id) {
        let painter = self.painter();
        // The selected one goes last so that it is never covered.
        let order = (0..self.profile.bands.len())
            .filter(|i| Some(*i) != self.selected)
            .chain(self.selected);
        for index in order {
            let Some(band) = self.profile.bands.get(index) else {
                continue;
            };
            let (center, growth) = self.looks.knob(self.scale, band, index);
            let on = |name: &str, is_on: bool| {
                let id = id.with((name, index));
                motion::on(self.ui.ctx(), id, is_on, Spring::SNAPPY).clamp(0.0, 1.2)
            };
            let selected = on("selected", self.selected == Some(index));
            let near = on("near", self.touched == Some(index));
            let held = on("held", self.held == Some(index)).min(1.0);
            let is_on = band.enabled;
            let clear = 0.3 + 0.7 * self.heard;
            let color = self.color(is_on);
            let radius = (7.0 + 1.5 * near + 1.5 * selected) * growth;
            // It turns into glass while it is held, so the curve below it can be seen.
            if held > 0.01 {
                let place = Rect::from_center_size(center, Vec2::splat(36.0));
                glass::lens(&painter, place, 18.0, held);
                let dot = theme::KNOB.gamma_multiply(held);
                painter.circle_filled(center, 3.5, dot);
            }
            let mut painter = painter.clone();
            painter.multiply_opacity(clear * (1.0 - held));
            painter.circle_filled(
                center,
                radius + 7.0 * selected,
                color.gamma_multiply(0.28 * selected.min(1.0)),
            );
            let fill = if is_on {
                theme::MUTED.lerp_to_gamma(theme::KNOB, self.lit)
            } else {
                theme::FAINT
            };
            painter.circle_filled(center + vec2(0.0, 1.0), radius + 1.5, theme::WELL);
            painter.circle_filled(center, radius, fill);
            if band.is_dynamic() {
                // Hollow, as its gain is not always there.
                painter.circle_filled(center, (radius - 2.8).max(0.0), theme::CANVAS);
                painter.circle_filled(center, (radius - 5.0).max(0.0), color);
            } else {
                let dot = 3.0 * selected.min(1.0);
                painter.circle_filled(center, dot, color);
            }
            if self.ui.memory(|m| m.has_focus(id.with(index))) {
                let stroke = Stroke::new(2.0, theme::ACCENT);
                painter.circle_stroke(center, radius + 4.0, stroke);
            }
        }
    }

    fn labels(&self) {
        let painter = self.painter();
        let rect = self.scale.rect;
        let [top, bottom] = self.scale.ends();
        let clear = 0.3 + 0.7 * self.heard;
        let is_marked = |i: usize| self.touched == Some(i) || self.selected == Some(i);
        // Those that are looked at come first.
        let mut order: Vec<usize> = (0..self.profile.bands.len()).collect();
        order.sort_by_key(|i| !is_marked(*i));
        let mut above: Vec<f32> = Vec::new();
        let mut below: Vec<f32> = Vec::new();
        let has_room = |taken: &mut Vec<f32>, x: f32, room: f32| {
            let is_free = taken.iter().all(|other| (other - x).abs() >= room);
            if is_free {
                taken.push(x);
            }
            is_free
        };
        for i in order {
            let band = &self.profile.bands[i];
            let x = self.looks.knob(self.scale, band, i).0.x;
            let is_marked = is_marked(i);
            let value = if band.kind.has_gain() {
                signed_db(band.gain_db)
            } else if band.kind == eq_core::FilterKind::Notch {
                tr("제거", "Removed").into()
            } else {
                tr("자름", "Cut").into()
            };
            let color = |at: Pos2| {
                if is_marked && band.enabled {
                    theme::TEXT
                } else {
                    self.shade(at)
                }
            };
            let is_neutral = band.kind.has_gain() && band.gain_db == 0.0;
            if (is_marked || !is_neutral) && has_room(&mut above, x, 34.0) {
                let at = pos2(x, top - VALUES);
                let (font, color) = (theme::semibold(12.0), color(at).gamma_multiply(clear));
                text(&painter, at, Align2::CENTER_CENTER, value, font, color);
            }
            if has_room(&mut below, x, 30.0) {
                let at = pos2(x, bottom + FREQUENCIES);
                let font = if is_marked {
                    theme::semibold(12.0)
                } else {
                    theme::regular(12.0)
                };
                let freq = short_freq(band.freq);
                text(&painter, at, Align2::CENTER_CENTER, freq, font, color(at));
            }
        }
        for freq in [
            20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0, 20_000.0,
        ] {
            let at = pos2(self.scale.x(freq), bottom + FREQUENCIES);
            let curve = self.curves_between(at.x - 10.0, at.x + 10.0);
            let is_crossed = curve.min < at.y + 8.0 && curve.max > at.y - 8.0;
            if !is_crossed && has_room(&mut below, at.x, 40.0) {
                let (font, color) = (theme::regular(11.0), self.shade(at));
                let freq = short_freq(freq);
                text(&painter, at, Align2::CENTER_CENTER, freq, font, color);
            }
        }
        // Rough guide for people who do not think in frequencies.
        for (low, high, name) in [
            (24.0, 150.0, tr("저음·폭발음", "Bass, explosions")),
            (300.0, 1900.0, tr("목소리", "Voices")),
            (2100.0, 5000.0, tr("발소리", "Footsteps")),
            (7000.0, 20_000.0, tr("고음", "Treble")),
        ] {
            let (left, right) = (self.scale.x(low), self.scale.x(high));
            let y = bottom + NAMES;
            let at = pos2((left + right) / 2.0, y);
            let (font, color) = (theme::regular(11.5), self.shade(at));
            let name = text(&painter, at, Align2::CENTER_CENTER, name, font, color);
            let stroke = Stroke::new(1.0, theme::FILL_PRESSED);
            painter.hline(left..=name.left() - 8.0, y, stroke);
            painter.hline(name.right() + 8.0..=right, y, stroke);
        }
        if self.profile.bands.is_empty() {
            let at = rect.center() - vec2(0.0, 24.0);
            let hint = tr(
                "더블클릭하면 조절점이 생깁니다",
                "Double-click to add a point",
            );
            let font = theme::regular(14.0);
            text(
                &painter,
                at,
                Align2::CENTER_CENTER,
                hint,
                font,
                theme::MUTED,
            );
        }
    }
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

    #[test]
    fn a_number_steps_aside_for_the_curve() {
        let above = aside(100.0, Rangef::NOTHING);
        assert!(above < 0.0);
        // A flat curve lies on the line.
        assert_eq!(aside(100.0, Rangef::point(100.0)), above);
        assert_eq!(aside(100.0, Rangef::point(100.0 + above)), -above);
        assert_eq!(aside(100.0, Rangef::new(86.0, 99.0)), -above);
        assert_eq!(aside(100.0, Rangef::point(100.0 - above)), above);
        // It passes everywhere.
        assert_eq!(aside(100.0, Rangef::new(20.0, 180.0)), above);
    }

    #[test]
    fn a_knob_sticks_to_its_frequency_at_first() {
        assert_eq!(unstick(STICKY), 0.0);
        assert_eq!(unstick(-STICKY), 0.0);
        assert_eq!(unstick(4.0 * STICKY), 4.0 * STICKY);
        assert_eq!(unstick(-100.0), -100.0);
        let ways: Vec<f32> = (0..100).map(|i| unstick(i as f32 * 0.5)).collect();
        let steps = ways.windows(2).map(|w| w[1] - w[0]);
        for step in steps {
            assert!((0.0..1.0).contains(&step), "{step}");
        }
    }
}
