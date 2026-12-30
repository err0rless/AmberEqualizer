//! The bar at the bottom, messages and most pages.

use std::time::Duration;

use eframe::egui::{
    Align, Area, ColorImage, Id, Label, Layout, Order, Rect, Response, RichText, UiBuilder,
    emath::TSTransform, pos2, vec2,
};
use eq_core::tr;

use super::*;
use crate::games::{FOOTSTEPS, Game};
use crate::ui::chrome::{self, End, GAP};
use crate::ui::glass::{self, Look};
use crate::ui::motion::{self, Picture, Spring};
use crate::ui::widgets::{Emphasis, Icon, button, tools};
use crate::ui::{games, page, presets, settings};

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
const LIST: f32 = 244.0;
/// Height of the name of the preset and what lies below it.
const TITLE: f32 = 60.0;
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
        let start = shapes();
        ui.scope(|ui| self.turn_to_page(ui, window));
        let end = shapes();
        let is_fading = motion::fade(&ctx, Order::Background);
        // The first page has done so, and has nothing below the bar since then.
        if self.page != Page::Sound || is_fading {
            glass::capture(ui.painter());
        }
        let before = self.page;
        self.bar(ui, window);
        if self.page != before {
            let picture = Picture::of(&ctx, layer, start..end);
            motion::leave(&ctx, picture);
            let is_further = self.page as u8 > before as u8;
            self.turn = if is_further { 1.0 } else { -1.0 };
        }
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
        chrome::tab_bar(ui, tabs, &mut self.page, &pages);
        self.microphone_end(ui, microphone);
        self.output_end(ui, output);
    }

    /// Shows where the sound goes and opens the output dialog.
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
            hint: tr("출력 설정 열기", "Open output setup"),
            is_broken,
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
        let response = chrome::end(ui, rect, &end, &mut self.model.session.enabled);
        if response.clicked() {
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
            let description = RichText::new(description).color(theme::MUTED).size(13.0);
            ui.add(Label::new(description).truncate());
        });
    }

    /// Runs from right to left. What comes and goes is on the left, so nothing moves.
    fn preset_tools(&mut self, ui: &mut Ui, modified: bool) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.x = 8.0;
        let session = &self.model.session;
        let differs = session.enabled && !session.profile.is_neutral();
        let compare = button(
            ui,
            tr("원래 소리 듣기", "Hear original"),
            Emphasis::Floating,
            differs,
        )
        .on_hover_text(tr(
            "누르고 있는 동안 원래 소리를 같은 음량으로 들려줍니다",
            "Hold to hear the original sound at the same volume",
        ));
        self.comparing = compare.is_pointer_button_down_on();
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
                let undo = Some(ToastUndo::Edit(self.model.revision()));
                self.notify(
                    &ctx,
                    tr("변경을 모두 취소했습니다", "Reverted all changes"),
                    undo,
                );
            }
            None => {}
        }
        if self.model.can_overwrite() {
            if button(ui, tr("저장", "Save"), Emphasis::Primary, true)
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
                Emphasis::Primary,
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
        self.graph.show(
            ui,
            (window, canvas),
            &mut self.model,
            self.analyzer.as_ref(),
            self.follower.as_ref(),
            self.comparing,
        );
        glass::capture(ui.painter());
        self.title(ui, title);
        self.banner = self.sound_banner(ui, right.with_min_y(title.bottom() + 2.0));
        if let Some(action) = presets::panel(ui, list, &self.model) {
            self.preset_action(ui.ctx(), action);
        }
        let width = (panels.width() - GAP - EDITOR).min(LOUDNESS);
        let (band, loudness) = panels.split_left_right_at_x(panels.right() - width - GAP);
        let loudness = loudness.with_min_x(loudness.left() + GAP);
        bands::editor(ui, band, &mut self.model, self.follower.as_ref());
        bands::loudness(ui, loudness, &mut self.model, &self.meter);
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

    pub(super) fn games_view(&mut self, ui: &mut Ui) {
        let presets = self.model.library().iter();
        let presets: Vec<_> = presets.map(|p| (p.id.clone(), p.name.clone())).collect();
        let view = games::View {
            presets: presets.iter().map(|(i, n)| (&**i, &**n)).collect(),
            programs: &self.programs,
            is_bypassed: !self.model.session.enabled,
            measuring: self.measuring.as_ref().map(|m| (&*m.program, m.view())),
            profile: &|id| self.model.library().get(id).map(|p| p.profile.clone()),
        };
        let mut games = self.model.session.games.clone();
        let action = games::show(ui, &mut games, &view);
        self.model.session.games = games;
        match action {
            None => {}
            Some(games::Action::ListPrograms) => self.programs = self.backend.open_programs(),
            Some(games::Action::Add(program)) => {
                self.add_game(ui.ctx(), program.title, program.name);
            }
            Some(games::Action::OpenMeasuring(program)) => {
                self.measuring = Some(Measuring::new(program));
            }
            Some(games::Action::CloseMeasuring) => self.measuring = None,
            Some(games::Action::Measure) => {
                if let Some(measuring) = &mut self.measuring {
                    let result = measuring.start(&mut *self.backend);
                    self.report(
                        ui.ctx(),
                        tr("측정을 시작하지 못했습니다", "Couldn't start measuring"),
                        result,
                    );
                }
            }
            Some(games::Action::UseSuggestion(profile)) => self.use_suggestion(ui.ctx(), profile),
            Some(games::Action::Browse) => {
                if let Some(path) = self.backend.pick_program() {
                    let part = |part: Option<&std::ffi::OsStr>| {
                        part.unwrap_or_default().to_string_lossy().into_owned()
                    };
                    self.add_game(ui.ctx(), part(path.file_stem()), part(path.file_name()));
                }
            }
        }
    }

    /// Makes a measured profile the preset of its game.
    fn use_suggestion(&mut self, ctx: &Context, profile: Profile) {
        let Some(program) = self.measuring.take().map(|m| m.program) else {
            return;
        };
        let games = &self.model.session.games;
        let Some(index) = games.list.iter().position(|g| g.program == program) else {
            return;
        };
        let (name, enabled) = (games.list[index].title().to_string(), games.enabled);
        let (id, result) =
            self.model
                .store_preset(&tr!("{name} 측정", "{name} measured"), profile, false);
        let preset = self.model.library().get(&id).map(|p| p.name.clone());
        let preset = preset.unwrap_or_default();
        self.model.session.games.list[index].preset = id;
        let failed = tr(
            "프리셋을 추가했지만 아직 파일에 저장하지 못했습니다. 다시 시도합니다",
            "The preset was added but isn't on disk yet. Trying again",
        );
        if self.report(ctx, failed, result) {
            let text = if enabled {
                tr!(
                    "'{preset}' 프리셋을 저장했습니다. 이 게임을 켜면 자동으로 적용합니다.",
                    "Saved '{preset}'. It will be used whenever this game runs."
                )
            } else {
                tr!(
                    "'{preset}' 프리셋을 저장했습니다. 소리 화면에서 고를 수 있습니다.",
                    "Saved '{preset}'. You can pick it on the Sound page."
                )
            };
            self.notify(ctx, text, None);
        }
    }

    fn add_game(&mut self, ctx: &Context, name: String, program: String) {
        let games = &mut self.model.session.games;
        if let Some(game) = games.find(&program) {
            let text = tr!(
                "이미 목록에 있습니다: {}",
                "Already in the list: {}",
                game.title()
            );
            self.notify(ctx, text, None);
        } else {
            let game = Game::new(name, program, FOOTSTEPS.into());
            games.list.insert(0, game);
        }
    }

    pub(super) fn settings_view(&mut self, ui: &mut Ui) {
        self.paint_logos(ui.ctx());
        let view = settings::View {
            logos: &self.logos,
            autostart: self.autostart,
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

    /// A message that drops out of the upper edge.
    pub(super) fn show_toast(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let Some(toast) = self.toast.take() else {
            return;
        };
        // After another edit the button would undo that one.
        let is_done = match &toast.undo {
            Some(ToastUndo::Edit(at)) => at.is_none() || *at != self.model.revision(),
            // It is back already.
            Some(ToastUndo::Deleted(id)) => self.model.library().get(id).is_some(),
            None => false,
        };
        let window = ctx.content_rect();
        // In the graph, below the numbers, or where the title of a page has room.
        let at = if self.page == Page::Sound {
            const NUMBERS: f32 = 44.0;
            let middle = (window.left() + LIST + GAP).midpoint(window.right());
            pos2(middle, window.top() + GAP + TITLE + self.banner + NUMBERS)
        } else {
            pos2(window.center().x, window.top() + GAP)
        };
        let id = Id::new("toast");
        // It goes along when the page changes.
        let way = vec2(
            motion::lag(ctx, id.with("x"), at.x, Spring::SMOOTH),
            motion::lag(ctx, id.with("y"), at.y, Spring::SMOOTH),
        );
        let from = Rect::from_center_size(at + vec2(0.0, 6.0), vec2(80.0, 12.0));
        let shown = Area::new(id)
            .order(Order::Foreground)
            .fade_in(false)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(at)
            .show(ctx, |ui| {
                let look = Look::MENU.radius(22.0);
                motion::moved(ui, TSTransform::from_translation(way), |ui| {
                    motion::emerge(ui, id.with("drop"), Some(from), look, |ui| {
                        message(ui, &toast)
                    })
                })
            });
        let undo = shown.inner;
        let is_over = is_done || toast.until <= now || undo.as_ref().is_some_and(Response::clicked);
        if !is_over {
            ctx.request_repaint_after(Duration::from_secs_f64(toast.until - now));
            self.toast = Some(toast);
            return;
        }
        // It shrinks back from then on.
        ctx.request_repaint();
        clicks::note_change(ctx);
        if is_done || !undo.is_some_and(|undo| undo.clicked()) {
            return;
        }
        match toast.undo {
            Some(ToastUndo::Edit(_)) => self.undo(ctx),
            Some(ToastUndo::Deleted(id)) => {
                let result = self.model.restore_deleted(&id);
                self.report(ctx, tr("복원하지 못했습니다", "Couldn't restore"), result);
            }
            None => {}
        }
    }
}

/// The text of a message, and the button that takes back what it is about.
fn message(ui: &mut Ui, toast: &Toast) -> Option<Response> {
    /// In the smallest window it leaves the title of every page free.
    const WIDEST: f32 = 340.0;
    let margin = Margin {
        left: 18,
        right: if toast.undo.is_some() { 5 } else { 18 },
        top: 5,
        bottom: 5,
    };
    let frame = Frame::NONE.inner_margin(margin);
    let shown = frame.show(ui, |ui| {
        ui.set_max_width(WIDEST);
        ui.horizontal(|ui| {
            ui.set_min_height(theme::CONTROL_HEIGHT);
            let room = if toast.undo.is_some() { 100.0 } else { 0.0 };
            ui.scope(|ui| {
                ui.set_max_width(WIDEST - room);
                ui.add(Label::new(&toast.text).wrap());
            });
            let undo = toast.undo.as_ref();
            undo.map(|_| button(ui, tr("실행 취소", "Undo"), Emphasis::Normal, true))
        })
        .inner
    });
    shown.inner
}
