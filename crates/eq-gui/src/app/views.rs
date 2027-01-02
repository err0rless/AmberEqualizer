//! The bar at the bottom, the sound page and the settings page.

use eframe::egui::{
    Align, ColorImage, FocusDirection, Id, Label, Layout, Order, Rect, RectAlign, RichText, Sense,
    Stroke, UiBuilder, emath::TSTransform, pos2, vec2,
};
use eq_core::tr;

use super::toast::{Toast, ToastUndo};
use super::*;
use crate::model::NEUTRAL;
use crate::ui::chrome::{self, End, GAP};
use crate::ui::glass::{self, Look};
use crate::ui::menus::{item, menu, separator};
use crate::ui::motion::{self, Picture, Spring};
use crate::ui::volume::{Devices, device_choices};
use crate::ui::widgets::{Emphasis, Icon, button, tools};
use crate::ui::{page, presets, settings};

fn pages() -> [(Page, Icon, &'static str); 5] {
    [
        (Page::Sound, Icon::Equalizer, tr("소리", "Sound")),
        (Page::Volume, Icon::Output, tr("음량", "Volume")),
        (Page::Microphone, Icon::Mic, tr("마이크", "Mic")),
        (Page::Games, Icon::Game, tr("게임", "Games")),
        (Page::Settings, Icon::Gear, tr("설정", "Settings")),
    ]
}

/// Width of the list of presets.
pub(super) const LIST: f32 = 244.0;
/// Height of the name of the preset and what lies below it.
pub(super) const TITLE: f32 = 60.0;
/// The panel for the loudness, and what the one for the selected band needs at least.
const LOUDNESS: f32 = 280.0;
const EDITOR: f32 = 448.0;

impl App {
    /// The page and what floats above it.
    pub(super) fn show_page(&mut self, ui: &mut Ui) {
        clicks::ignore_late(ui);
        let window = ui.max_rect();
        let (ctx, layer) = (ui.ctx().clone(), ui.layer_id());
        let shapes = || ctx.graphics(|g| g.get(layer).map_or(0, |list| list.next_idx().0));
        let wanted = self.page_from_keys(&ctx);
        let start = shapes();
        ui.scope(|ui| self.turn_to_page(ui, window));
        let end = shapes();
        let is_fading = motion::fade(&ctx, Order::Background);
        // The first page has done so, and has nothing below the bar since then.
        if self.page != Page::Sound || is_fading {
            glass::capture(ui.painter());
        }
        let before = self.page;
        self.page = wanted.unwrap_or(before);
        self.bar(ui, window);
        if self.page != before {
            // It belongs to the page that goes.
            Popup::close_all(&ctx);
            let picture = Picture::of(&ctx, layer, start..end);
            motion::leave(&ctx, picture);
            let is_further = self.page as u8 > before as u8;
            self.turn = if is_further { 1.0 } else { -1.0 };
        }
    }

    /// Ctrl with a number opens that page. Ctrl+Tab goes to the next one, and with Shift to
    /// the previous one.
    fn page_from_keys(&self, ctx: &Context) -> Option<Page> {
        const NUMBERS: [Key; 5] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5];
        if self.dialog.is_some() {
            return None;
        }
        let pages = pages().map(|(page, ..)| page);
        let pressed = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
        let number = NUMBERS
            .iter()
            .position(|&key| pressed(Modifiers::COMMAND, key));
        if number.is_some() {
            return number.map(|index| pages[index]);
        }
        let back = pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab);
        if !back && !pressed(Modifiers::COMMAND, Key::Tab) {
            return None;
        }
        // To egui it is an ordinary Tab, which moves the focus.
        ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        let present = pages.iter().position(|&page| page == self.page)?;
        let way = if back { pages.len() - 1 } else { 1 };
        Some(pages[(present + way) % pages.len()])
    }

    /// A page that has just been opened comes from the side where its tab is.
    fn turn_to_page(&mut self, ui: &mut Ui, window: Rect) {
        const WAY: f32 = 22.0;
        let id = Id::new(("page", self.page as u8));
        let t = motion::appear(ui.ctx(), id, Spring::SMOOTH);
        let way = self.turn * WAY * (1.0 - t);
        if self.page != Page::Sound {
            self.comparing = false;
        }
        // The other one goes first.
        ui.multiply_opacity(((t - 0.15) / 0.7).clamp(0.0, 1.0));
        motion::moved(
            ui,
            TSTransform::from_translation(vec2(way, 0.0)),
            |ui| match self.page {
                Page::Sound => self.sound_view(ui, window),
                Page::Volume => self.volume_view(ui),
                Page::Microphone => self.microphone_view(ui),
                Page::Games => self.games_view(ui),
                Page::Settings => self.settings_view(ui),
            },
        );
    }

    fn bar(&mut self, ui: &mut Ui, window: Rect) {
        let pages = pages();
        let [microphone, tabs, output] = chrome::places(window, pages.len());
        let marked = self.update().map(|_| Page::Settings);
        chrome::tab_bar(ui, tabs, &mut self.page, &pages, marked);
        self.microphone_end(ui, microphone);
        self.output_end(ui, output);
    }

    /// Shows where the sound goes and lets the user choose another output.
    fn output_end(&mut self, ui: &mut Ui, rect: Rect) {
        let device = self.output();
        let name = device.map_or(tr("장치 없음", "No device").into(), |d| d.name.clone());
        let mut label = name.clone();
        let is_relay = self.model.session.method == OutputMethod::Relay && device.is_some();
        let delay = (self.status.state == State::Relaying)
            .then(|| format!("{:.0} ms", self.status.latency_ms));
        if is_relay {
            label += tr("  ·  중계", "  ·  relaying");
            if let Some(delay) = &delay {
                label += &format!(" {delay}");
            }
        }
        let is_own = device.is_some_and(|d| self.model.session.outputs.is_own(d));
        if is_own {
            label += tr("  ·  개별 설정", "  ·  own sound");
        }
        let headphones = device.and_then(|d| self.model.session.outputs.headphones(d));
        if let Some(headphones) = headphones.filter(|h| h.enabled) {
            label += &tr!("  ·  {} 보정", "  ·  corrected for {}", headphones.name);
        }
        let is_broken = self.sound_notice().is_some();
        let enabled = self.model.session.enabled;
        let mut state = match (enabled, is_broken) {
            (false, _) => tr("이퀄라이저 꺼짐", "Equalizer off"),
            (true, true) => tr("적용되지 않음", "Not working yet"),
            (true, false) if is_own => tr("개별 설정 사용 중", "Own sound"),
            (true, false) => tr("이퀄라이저 켜짐", "Equalizer on"),
        }
        .to_string();
        if enabled && !is_broken && is_relay {
            // There is not much room.
            state += " · ";
            state += delay.as_deref().unwrap_or(tr("중계", "relaying"));
        }
        let end = End {
            icon: Icon::Output,
            name: &name,
            label: &label,
            state: &state,
            hint: tr("출력 장치 바꾸기", "Change the output device"),
            is_broken,
            alarm: None,
            switch: tr("이퀄라이저", "Equalizer"),
            switch_hint: if self.page == Page::Sound {
                tr(
                    "이퀄라이저 켜기/끄기 (Space)",
                    "Turn the equalizer on or off (Space)",
                )
            } else {
                tr("이퀄라이저 켜기/끄기", "Turn the equalizer on or off")
            },
        };
        let (response, _) = chrome::end(ui, rect, &end, &mut self.model.session.enabled);
        let (mut chosen, mut is_setup) = (None, false);
        menu(&response, RectAlign::TOP_START, |ui| {
            let session = &self.model.session;
            chosen = match session.method {
                OutputMethod::Apo => {
                    let devices = Devices::new(&self.devices, self.chosen_output.as_ref());
                    let lack = tr("이퀄라이저 없음", "no equalizer");
                    device_choices(ui, &devices, lack)
                }
                OutputMethod::Relay => {
                    // It takes the sound from the default output, so it can't play there.
                    let mut others = self.devices.clone();
                    others.retain(|d| !d.is_default);
                    let devices = Devices::of_relay(&others, session.relay_output.as_deref());
                    device_choices(ui, &devices, "")
                }
            };
            if !self.devices.is_empty() {
                separator(ui);
            }
            is_setup = item(ui, tr("출력 설정", "Output setup")).clicked();
        });
        if let Some(id) = chosen {
            self.use_output(ui.ctx(), id);
        }
        if is_setup {
            self.open(Dialog::Output);
        }
    }

    /// The name of the preset and what can be done with it.
    fn title(&mut self, ui: &mut Ui, rect: Rect) {
        let (name, description) = match self.model.preset() {
            Some(p) => (p.name.clone(), p.description.clone()),
            None => (
                tr("저장하지 않은 설정", "Unsaved settings").into(),
                String::new(),
            ),
        };
        let modified = self.model.is_modified();
        let row = rect.with_max_y(rect.top() + theme::CONTROL_HEIGHT + 2.0);
        let layout = Layout::right_to_left(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(layout), |ui| {
            self.preset_tools(ui, modified);
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(6.0);
                let name = RichText::new(name).font(theme::semibold(27.0));
                ui.add(Label::new(name).truncate());
            });
        });
        let row = Rect::from_min_max(pos2(rect.left() + 7.0, row.bottom() + 3.0), rect.max);
        let layout = Layout::left_to_right(Align::Min);
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if modified {
                let note = RichText::new(tr("수정됨", "Edited")).font(theme::semibold(13.0));
                ui.label(note.color(theme::WARNING));
            }
            let mut description = description;
            if !self.model.session.enabled {
                let note = tr("이퀄라이저 꺼짐", "Equalizer off");
                ui.label(RichText::new(note).font(theme::semibold(13.0)));
                description = tr("원래 소리가 들립니다", "You hear the original sound").into();
            }
            let headphones = self.output();
            let headphones = headphones.and_then(|d| self.model.session.outputs.headphones(d));
            if let Some(headphones) = headphones.filter(|h| h.enabled && self.model.session.enabled)
            {
                // It explains the second curve.
                let (line, _) = ui.allocate_exact_size(vec2(16.0, 17.0), Sense::hover());
                let stroke = Stroke::new(1.8, theme::HEARD);
                ui.painter().hline(line.x_range(), line.center().y, stroke);
                let note = tr("헤드폰 보정 포함", "With headphone correction");
                ui.label(RichText::new(note).font(theme::semibold(13.0)));
                if self.model.session.preset_id.as_deref() == Some(NEUTRAL) && !modified {
                    let name = &headphones.name;
                    description = tr!(
                        "{name}에 맞춘 소리입니다",
                        "The sound is evened out for {name}"
                    );
                }
            }
            let description = RichText::new(description).color(theme::MUTED).size(13.0);
            ui.add(Label::new(description).truncate());
        });
    }

    /// Runs from right to left. What comes and goes is on the left, so nothing moves.
    fn preset_tools(&mut self, ui: &mut Ui, modified: bool) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.x = 8.0;
        let session = &self.model.session;
        let is_changed = !session.profile.is_neutral() || !self.correction().is_empty();
        let is_on = session.enabled;
        // The one thing to do here comes first.
        let save = if is_on {
            Emphasis::Primary
        } else {
            Emphasis::Floating
        };
        if is_on {
            let compare = button(
                ui,
                tr("원래 소리 듣기", "Hear original"),
                Emphasis::Floating,
                is_changed,
            )
            .on_hover_text(tr(
                "누르고 있는 동안 원래 소리를 같은 음량으로 들려줍니다",
                "Hold to hear the original sound at the same volume",
            ));
            self.comparing = compare.is_pointer_button_down_on();
        } else {
            // There is nothing to compare.
            self.comparing = false;
            let name = tr("이퀄라이저 켜기", "Turn on equalizer");
            if button(ui, name, Emphasis::Primary, true).clicked() {
                clicks::note_change(&ctx);
                self.model.session.enabled = true;
            }
        }
        let can_revert = self.model.preset().is_some() && modified;
        let history = [
            (
                Icon::Undo,
                tr("실행 취소 (Ctrl+Z)", "Undo (Ctrl+Z)"),
                self.model.can_undo(),
            ),
            (
                Icon::Redo,
                tr("다시 실행 (Ctrl+Y)", "Redo (Ctrl+Y)"),
                self.model.can_redo(),
            ),
            (
                Icon::Revert,
                tr("변경 모두 취소", "Revert all changes"),
                can_revert,
            ),
        ];
        match tools(ui, &history) {
            Some(0) => self.undo(&ctx),
            Some(1) => self.redo(&ctx),
            Some(_) => {
                let id = self.model.session.preset_id.clone().unwrap_or_default();
                self.step(|m| m.select_preset(&id));
                let undo = ToastUndo::Edit(self.model.revision());
                let title = tr("변경을 모두 취소했습니다", "Reverted all changes");
                self.notify(&ctx, Toast::new(Icon::Revert, title).undo(undo));
            }
            None => {}
        }
        if self.model.can_overwrite() {
            if button(ui, tr("저장", "Save"), save, true)
                .on_hover_text("Ctrl+S")
                .clicked()
            {
                self.save(&ctx);
            }
            if button(
                ui,
                tr("새 이름으로 저장", "Save as"),
                Emphasis::Floating,
                true,
            )
            .clicked()
            {
                self.ask_for_name();
            }
        } else if modified
            && button(
                ui,
                tr("새 프리셋으로 저장", "Save as new preset"),
                save,
                true,
            )
            .on_hover_text("Ctrl+S")
            .clicked()
        {
            self.ask_for_name();
        }
    }

    /// Tells what keeps the equalizer from working. Returns how much room that takes.
    fn sound_banner(&mut self, ui: &mut Ui, below: Rect) -> f32 {
        let Some(notice) = self.sound_notice() else {
            return 0.0;
        };
        let slot = ui.painter().add(egui::Shape::Noop);
        let shown = ui.scope_builder(UiBuilder::new().max_rect(below), |ui| {
            let margin = Margin {
                left: 16,
                right: 5,
                top: 5,
                bottom: 5,
            };
            let frame = Frame::NONE.inner_margin(margin);
            frame.show(ui, |ui| {
                page::state(ui, false, &notice.text, Some(notice.remedy.label()))
            })
        });
        let rect = shown.response.rect;
        let look = Look::BAR.radius(22.0).small();
        glass::fill(ui.painter(), slot, rect, look);
        if shown.inner.inner {
            self.remedy(ui.ctx(), notice.remedy);
        }
        rect.height() + GAP
    }

    fn sound_view(&mut self, ui: &mut Ui, window: Rect) {
        let bottom = window.bottom() - chrome::COVERED;
        let left = window.left() + GAP;
        let list = Rect::from_min_max(pos2(left, window.top() + GAP), pos2(left + LIST, bottom));
        let right = Rect::from_min_max(
            pos2(list.right() + GAP, list.top()),
            pos2(window.right() - GAP, bottom),
        );
        let title = right.with_max_y(right.top() + TITLE);
        let panels = right.with_min_y(bottom - bands::PANEL_HEIGHT);
        // The graph is below everything else, so it comes first.
        let id = Id::new("banner");
        let banner = motion::follow(ui.ctx(), id, self.banner, Spring::SMOOTH);
        let canvas = Rect::from_min_max(
            pos2(list.right(), title.bottom() + banner),
            pos2(window.right(), panels.top()),
        );
        let correction = self.correction().to_vec();
        self.graph.show(
            ui,
            (window, canvas),
            &mut self.model,
            self.analyzer.as_ref(),
            self.follower.as_ref(),
            &correction,
            self.comparing,
        );
        glass::capture(ui.painter());
        self.title(ui, title);
        self.banner = self.sound_banner(ui, right.with_min_y(title.bottom() + 2.0));
        let headphones = self.output();
        let headphones = headphones.and_then(|d| self.model.session.outputs.headphones(d));
        if let Some(action) = presets::panel(ui, list, &self.model, headphones) {
            self.preset_action(ui.ctx(), action);
        }
        let width = (panels.width() - GAP - EDITOR).min(LOUDNESS);
        let (band, loudness) = panels.split_left_right_at_x(panels.right() - width - GAP);
        let loudness = loudness.with_min_x(loudness.left() + GAP);
        bands::editor(ui, band, &mut self.model, self.follower.as_ref());
        bands::loudness(ui, loudness, &mut self.model, &correction, &self.meter);
    }

    pub(super) fn set_autostart(&mut self, ctx: &Context, on: bool) {
        let result = self.backend.set_autostart(on);
        self.autostart = self.backend.autostart();
        self.report(
            ctx,
            tr(
                "자동 시작 설정을 바꾸지 못했습니다",
                "Couldn't change automatic start",
            ),
            result,
        );
    }

    pub(super) fn settings_view(&mut self, ui: &mut Ui) {
        self.paint_logos(ui.ctx());
        let is_playing = self.is_playing();
        let is_heard = self.is_needed();
        let view = settings::View {
            logos: &self.logos,
            autostart: self.autostart,
            keys: &self.keys.status,
            devices: &self.devices,
            offer: self.updates.offer(is_playing, is_heard),
            search: self.updates.search(),
            check: match &self.check {
                Check::Idle => settings::CheckView::Idle,
                Check::Running(..) => settings::CheckView::Running,
                Check::Done(findings) => settings::CheckView::Done(findings),
            },
        };
        match settings::show(ui, &mut self.model.session, &view) {
            None => {}
            Some(settings::Action::Check) => self.start_check(),
            Some(settings::Action::Remedy(remedy)) => {
                self.remedy(ui.ctx(), remedy);
                // What was found may no longer be true.
                self.check = Check::Idle;
            }
            Some(settings::Action::Autostart(on)) => self.set_autostart(ui.ctx(), on),
            Some(settings::Action::Language(language)) => {
                self.model.set_language(language);
                // Written in the other one.
                self.check = Check::Idle;
                self.toast = None;
                self.measuring
                    .take_if(|m| matches!(m.view(), crate::measuring::View::Failed(_)));
            }
            Some(settings::Action::Key(shortcut, key)) => self.set_key(ui.ctx(), shortcut, key),
            Some(settings::Action::Search) => self.ask_for_version(),
            Some(settings::Action::Update) => self.start_update(),
            Some(settings::Action::CancelUpdate) => self.cancel_update(),
            Some(settings::Action::Releases) => {
                let result = self.backend.open_releases();
                self.report(
                    ui.ctx(),
                    tr("브라우저를 열지 못했습니다", "Couldn't open the browser"),
                    result,
                );
            }
            Some(settings::Action::Credits) => self.open(Dialog::Credits),
        }
    }

    /// Again if the window moves to a screen with another scale.
    fn paint_logos(&mut self, ctx: &Context) {
        let size = (settings::LOGO_SIZE * ctx.pixels_per_point()).round() as usize;
        let known = self.logos.first().map(|(_, picture)| picture.size()[0]);
        if known == Some(size) {
            return;
        }
        let load = |logo: Logo| {
            let image = ColorImage::from_rgba_unmultiplied([size; 2], &logo.paint(size));
            (
                logo,
                ctx.load_texture(format!("{logo:?}"), image, TextureOptions::LINEAR),
            )
        };
        self.logos = Logo::ALL.map(load).into();
    }
}
