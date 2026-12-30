//! Header, banner and most pages.

use std::time::Duration;

use eframe::egui::{Align, Layout, RichText, vec2};

use super::*;
use crate::games::Game;
use crate::ui::widgets::{
    Emphasis, Icon, button, icon_button, paint_icon, switch, tabs, with_icon,
};
use crate::ui::{games, microphone, settings};

impl App {
    pub(super) fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            logo(ui);
            ui.label(RichText::new("rust-eq").font(theme::semibold(16.0)));
            ui.add_space(20.0);
            let pages = [
                (Page::Sound, "소리"),
                (Page::Volume, "음량"),
                (Page::Microphone, "마이크"),
                (Page::Games, "게임"),
                (Page::Settings, "설정"),
            ];
            tabs(ui, &mut self.page, &pages);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let session = &mut self.model.session;
                let (enabled, name, hint) = match self.page {
                    Page::Sound => (
                        &mut session.enabled,
                        "이퀄라이저",
                        "이퀄라이저 켜기/끄기 (Space)",
                    ),
                    Page::Microphone => (
                        &mut session.microphone.enabled,
                        "마이크 소음 제거",
                        "마이크 소음 제거 켜기/끄기 (Space)",
                    ),
                    Page::Games => (
                        &mut session.games.enabled,
                        "게임별 자동 전환",
                        "게임별 자동 전환 켜기/끄기",
                    ),
                    Page::Volume | Page::Settings => return,
                };
                switch(ui, enabled, name).on_hover_text(hint);
                let (text, color) = if *enabled {
                    ("켜짐", theme::TEXT)
                } else {
                    ("꺼짐", theme::MUTED)
                };
                ui.label(RichText::new(text).font(theme::semibold(14.0)).color(color));
                ui.add_space(12.0);
                match self.page {
                    Page::Sound => self.output_button(ui),
                    Page::Microphone => self.microphone_menu(ui),
                    Page::Volume | Page::Games | Page::Settings => {}
                }
            });
        });
    }

    pub(super) fn microphone_menu(&mut self, ui: &mut Ui) {
        let name = self
            .microphone()
            .map_or("마이크 없음".into(), |d| d.name.clone());
        let ok = self.notice().is_none();
        let color = if ok { theme::ACCENT } else { theme::WARNING };
        let response = header_button(ui, &name, Icon::Mic, color, "마이크 선택");
        let device = &mut self.model.session.microphone.device;
        egui::Popup::menu(&response).show(|ui| {
            ui.set_min_width(220.0);
            ui.selectable_value(device, None, "Windows 기본 마이크 따르기");
            ui.separator();
            for microphone in &self.microphones {
                let id = Some(microphone.id.clone());
                ui.selectable_value(device, id, &microphone.name);
            }
        });
    }

    /// Shows where the sound goes and opens the output dialog.
    pub(super) fn output_button(&mut self, ui: &mut Ui) {
        let text = match (self.model.session.method, self.output()) {
            (_, None) => "장치 없음".into(),
            (OutputMethod::Apo, Some(d)) => d.name.clone(),
            (OutputMethod::Relay, Some(d)) if self.status.state == State::Relaying => {
                format!("{}  ·  중계 {:.0} ms", d.name, self.status.latency_ms)
            }
            (OutputMethod::Relay, Some(d)) => format!("{}  ·  중계", d.name),
        };
        let ok = self.notice().is_none();
        let color = if ok { theme::ACCENT } else { theme::WARNING };
        if header_button(ui, &text, Icon::Output, color, "출력 설정 열기").clicked() {
            self.open(Dialog::Output);
        }
    }

    pub(super) fn banner(&mut self, ui: &mut Ui) {
        let Some(notice) = self.notice() else {
            return;
        };
        Frame::new()
            .fill(theme::RAISED)
            .corner_radius(theme::RADIUS)
            .inner_margin(Margin::symmetric(14, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                    paint_icon(ui, rect, Icon::Warning, theme::WARNING);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = notice.remedy.label();
                        if button(ui, label, Emphasis::Normal, true).clicked() {
                            self.remedy(ui.ctx(), notice.remedy);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(notice.text).truncate());
                        });
                    });
                });
            });
        ui.add_space(4.0);
    }

    pub(super) fn title_row(&mut self, ui: &mut Ui) {
        let (name, description) = match self.model.preset() {
            Some(p) => (p.name.clone(), p.description.clone()),
            None => ("저장하지 않은 설정".into(), String::new()),
        };
        let modified = self.model.is_modified();
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ctx = ui.ctx().clone();
                if self.model.can_overwrite() {
                    if button(ui, "저장", Emphasis::Primary, true)
                        .on_hover_text("Ctrl+S")
                        .clicked()
                    {
                        self.save(&ctx);
                    }
                    if button(ui, "새 이름으로 저장", Emphasis::Normal, true).clicked() {
                        self.ask_for_name();
                    }
                } else if button(ui, "새 프리셋으로 저장", Emphasis::Primary, modified)
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    self.ask_for_name();
                }
                if self.model.preset().is_some()
                    && modified
                    && button(ui, "변경 모두 취소", Emphasis::Normal, true)
                        .on_hover_text("저장된 프리셋 값으로 돌아갑니다")
                        .clicked()
                {
                    let id = self.model.session.preset_id.clone().unwrap_or_default();
                    self.step(|m| m.select_preset(&id));
                    let undo = Some(ToastUndo::Edit(self.model.revision()));
                    self.notify(&ctx, "변경을 모두 취소했습니다", undo);
                }
                let session = &self.model.session;
                let differs = session.enabled && !session.profile.is_neutral();
                let compare = button(ui, "원래 소리 듣기", Emphasis::Normal, differs)
                    .on_hover_text("누르고 있는 동안 보정 전 소리를 같은 음량으로 들려줍니다");
                self.comparing = compare.is_pointer_button_down_on();
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.x = 0.0;
                if icon_button(ui, Icon::Redo, "다시 실행 (Ctrl+Y)", self.model.can_redo())
                    .clicked()
                {
                    self.redo(&ctx);
                }
                if icon_button(ui, Icon::Undo, "실행 취소 (Ctrl+Z)", self.model.can_undo())
                    .clicked()
                {
                    self.undo(&ctx);
                }
                ui.add_space(12.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    // The note must stay visible next to a long name.
                    let reserved = if modified { 60.0 } else { 0.0 };
                    ui.scope(|ui| {
                        ui.set_max_width((ui.available_width() - reserved).max(0.0));
                        let name = RichText::new(name).font(theme::semibold(20.0));
                        ui.add(egui::Label::new(name).truncate());
                    });
                    let note = if modified {
                        RichText::new("수정됨").color(theme::WARNING)
                    } else {
                        RichText::new(description).color(theme::MUTED)
                    };
                    ui.add(egui::Label::new(note).truncate());
                });
            });
        });
    }

    pub(super) fn main_view(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 12.0;
        self.banner(ui);
        ui.allocate_ui(vec2(ui.available_width(), 36.0), |ui| self.title_row(ui));
        let below = bands::EDITOR_HEIGHT + bands::STRIP_HEIGHT + 2.0 * ui.spacing().item_spacing.y;
        let height = (ui.available_height() - below).max(160.0);
        let live = self.follower.as_ref();
        self.graph
            .show(ui, &mut self.model, self.analyzer.as_ref(), live, height);
        bands::editor(ui, &mut self.model, live);
        bands::strip(ui, &mut self.model, &self.meter, live);
    }

    pub(super) fn microphone_view(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 12.0;
        self.banner(ui);
        let view = microphone::View {
            notice: self.notice().is_some(),
            in_use: self.mic_status.streams > 0,
            lock: self.voice_status.lock,
            device: self.microphone().map(|d| d.name.clone()),
            input: self.mic_input.level(),
            output: self.mic_output.level(),
            test: self.test.state(),
            findings: self.test.findings(&self.model.session.microphone),
            autostart: self.autostart,
        };
        let settings = &mut self.model.session.microphone;
        let Some(action) = microphone::show(ui, settings, &view) else {
            return;
        };
        let device = self.microphone().map(|d| d.id.clone()).unwrap_or_default();
        let backend = &mut *self.backend;
        let result = match action {
            microphone::Action::Enroll => {
                self.enroll_error = None;
                self.open(Dialog::Enroll);
                Ok(())
            }
            microphone::Action::Remedy(remedy) => return self.remedy(ui.ctx(), remedy),
            microphone::Action::Autostart(on) => return self.set_autostart(ui.ctx(), on),
            microphone::Action::Record => {
                self.mic_reached = false;
                self.test.record(backend, &device)
            }
            microphone::Action::Stop => {
                self.test.stop();
                Ok(())
            }
            microphone::Action::Play(heard) => {
                let config = &self.model.session.microphone.voice;
                self.test.play(backend, heard, config)
            }
        };
        self.report(ui.ctx(), "녹음하거나 재생하지 못했습니다", result);
    }

    fn set_autostart(&mut self, ctx: &Context, on: bool) {
        let result = self.backend.set_autostart(on);
        self.autostart = self.backend.autostart();
        self.report(ctx, "자동 시작을 바꾸지 못했습니다", result);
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
                    self.report(ui.ctx(), "측정을 시작하지 못했습니다", result);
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
        let (name, enabled) = (games.list[index].name.clone(), games.enabled);
        let (id, result) = self.model.store_preset(&format!("{name} 측정"), profile);
        let preset = self.model.library().get(&id).map(|p| p.name.clone());
        let preset = preset.unwrap_or_default();
        self.model.session.games.list[index].preset = id;
        let failed = "프리셋을 추가했지만 아직 파일에 쓰지 못했습니다. 다시 시도합니다";
        if self.report(ctx, failed, result) {
            let text = if enabled {
                format!("'{preset}' 프리셋을 저장했습니다. 이 게임을 켜면 사용합니다.")
            } else {
                format!("'{preset}' 프리셋을 저장했습니다. 소리 화면에서 고르세요.")
            };
            self.notify(ctx, text, None);
        }
    }

    fn add_game(&mut self, ctx: &Context, name: String, program: String) {
        let games = &mut self.model.session.games;
        if let Some(game) = games.find(&program) {
            let text = format!("이미 목록에 있습니다: {}", game.name);
            self.notify(ctx, text, None);
        } else {
            let game = Game {
                name,
                program,
                preset: "factory.fps".into(),
                volumes: Default::default(),
            };
            games.list.insert(0, game);
        }
    }

    pub(super) fn settings_view(&mut self, ui: &mut Ui) {
        let view = settings::View {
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
            Some(settings::Action::Credits) => self.open(Dialog::Credits),
        }
    }

    pub(super) fn show_toast(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        // After another edit the button would undo that one.
        let revision = self.model.revision();
        let library = self.model.library();
        let is_valid = |toast: &mut Toast| {
            let is_done = match &toast.undo {
                Some(ToastUndo::Edit(at)) => at.is_none() || *at != revision,
                // It is back already.
                Some(ToastUndo::Deleted(id)) => library.get(id).is_some(),
                None => false,
            };
            toast.until > now && !is_done
        };
        let Some(toast) = self.toast.take_if(is_valid) else {
            self.toast = None;
            return;
        };
        ctx.request_repaint_after(Duration::from_secs_f64(toast.until - now));
        let (anchor, offset) = if self.page == Page::Sound {
            // On the upper part of the graph, there are controls everywhere else.
            (egui::Align2::CENTER_TOP, vec2(124.0, 140.0))
        } else {
            (egui::Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
        };
        let undo = egui::Area::new("toast".into())
            .order(egui::Order::Foreground)
            .anchor(anchor, offset)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::HOVER)
                    .corner_radius(theme::RADIUS)
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&toast.text);
                            toast.undo.is_some()
                                && ui
                                    .button(
                                        RichText::new("실행 취소")
                                            .font(theme::semibold(13.0))
                                            .color(theme::ACCENT),
                                    )
                                    .clicked()
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        if !undo {
            self.toast = Some(toast);
            return;
        }
        match toast.undo {
            Some(ToastUndo::Edit(_)) => self.undo(ctx),
            Some(ToastUndo::Deleted(id)) => {
                let result = self.model.restore_deleted(&id);
                self.report(ctx, "복원하지 못했습니다", result);
            }
            None => {}
        }
    }
}

/// A device in the header. Its name may be too long for the space next to the tabs.
fn header_button(
    ui: &mut Ui,
    name: &str,
    icon: Icon,
    color: egui::Color32,
    hint: &str,
) -> egui::Response {
    let text = RichText::new(name).font(theme::regular(13.0));
    let response = with_icon(ui, icon, color, text, egui::Button::truncate);
    response.on_hover_text(format!("{name}\n{hint}"))
}

/// Three slider bars.
fn logo(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
    for (i, (top, bottom)) in crate::LOGO_BARS.into_iter().enumerate() {
        let x = rect.left() + rect.width() * (0.2 + 0.3 * i as f32);
        let bar = egui::Rect::from_x_y_ranges(
            x - 2.0..=x + 2.0,
            rect.top() + top * rect.height()..=rect.top() + bottom * rect.height(),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), theme::ACCENT);
    }
}
