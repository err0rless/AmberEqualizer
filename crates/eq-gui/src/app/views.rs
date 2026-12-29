//! Header, banner and the two pages.

use std::time::Duration;

use eframe::egui::{Align, Layout, RichText, Ui, vec2};

use super::*;
use crate::ui::microphone;
use crate::ui::widgets::{Emphasis, Icon, button, icon_button, paint_icon, switch, tabs};

impl App {
    pub(super) fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            logo(ui);
            ui.label(RichText::new("rust-eq").font(theme::semibold(16.0)));
            ui.add_space(20.0);
            let pages = [(Page::Sound, "소리"), (Page::Microphone, "마이크")];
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
                }
            });
        });
    }

    pub(super) fn microphone_menu(&mut self, ui: &mut Ui) {
        let name = self
            .microphone()
            .map_or("마이크 없음".into(), |d| d.name.clone());
        let ok = self.mic_notice().is_none();
        let color = if ok { theme::ACCENT } else { theme::WARNING };
        let response = header_button(ui, &name, Icon::Mic, color).on_hover_text("마이크 선택");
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
        let default = self.devices.iter().find(|d| d.is_default);
        let device = match self.model.session.method {
            OutputMethod::Relay => {
                let id = self.model.session.relay_output.as_ref();
                self.devices.iter().find(|d| Some(&d.id) == id)
            }
            _ => default,
        };
        let text = match (self.model.session.method, device) {
            (OutputMethod::Unset, _) => "출력 설정".into(),
            (_, None) => "장치 없음".into(),
            (OutputMethod::Apo, Some(d)) => d.name.clone(),
            (OutputMethod::Relay, Some(d)) if self.status.state == State::Relaying => {
                format!("{}  ·  중계 {:.0} ms", d.name, self.status.latency_ms)
            }
            (OutputMethod::Relay, Some(d)) => format!("{}  ·  중계", d.name),
        };
        let ok = self.notice().is_none();
        let color = if ok { theme::ACCENT } else { theme::WARNING };
        let response = header_button(ui, &text, Icon::Output, color);
        let response = response.on_hover_text("출력 설정 열기");
        if response.clicked() {
            self.open(Dialog::Output);
        }
    }

    /// The reason why the microphone would not be filtered, with a remedy.
    pub(super) fn mic_notice(&self) -> Option<(String, &'static str, Outcome)> {
        if !self.model.session.microphone.enabled {
            return None;
        }
        let setup = "설정하기";
        if !self.backend.apo_installed() {
            return Some((
                "아직 마이크에 적용되지 않습니다. Equalizer APO를 설치하세요.".into(),
                setup,
                Outcome::Open,
            ));
        }
        let Some(device) = self.microphone() else {
            // The chosen one is missing, the default one may be there.
            return Some(if self.microphones.is_empty() {
                (
                    "마이크가 연결되어 있지 않습니다.".into(),
                    "소리 설정 열기",
                    Outcome::OpenSoundSettings,
                )
            } else {
                (
                    "선택한 마이크가 연결되어 있지 않습니다.".into(),
                    "기본 마이크 사용",
                    Outcome::UseDefaultMicrophone,
                )
            });
        };
        if !device.has_apo {
            return Some((
                format!(
                    "아직 마이크에 적용되지 않습니다. {}에 한 번만 설정하면 됩니다.",
                    device.name
                ),
                setup,
                Outcome::Open,
            ));
        }
        if let Some(notice) = self.apo_notice() {
            return Some(notice);
        }
        if self.voice_status.failed {
            return Some((
                "소음 제거를 시작하지 못해 마이크 소리가 그대로 전달됩니다. 앱을 다시 시작하세요."
                    .into(),
                "종료",
                Outcome::Quit,
            ));
        }
        self.mic_unreached.then(|| {
            (
                "설정은 끝났지만 Windows가 아직 적용하지 않았습니다. PC를 재부팅하세요.".into(),
                "설정 보기",
                Outcome::Open,
            )
        })
    }

    pub(super) fn apo_notice(&self) -> Option<(String, &'static str, Outcome)> {
        let (reason, _) = self.apo_error.as_ref()?;
        Some((
            format!("설정을 저장하지 못해 적용되지 않았습니다: {reason}"),
            "다시 시도",
            Outcome::Retry,
        ))
    }

    /// The reason why the user would not hear the equalizer, with a remedy.
    pub(super) fn notice(&self) -> Option<(String, &'static str, Outcome)> {
        let setup = "설정하기";
        match self.model.session.method {
            OutputMethod::Unset => None,
            OutputMethod::Apo if !self.backend.apo_installed() => Some((
                "아직 소리에 적용되지 않습니다. Equalizer APO를 설치하세요.".into(),
                setup,
                Outcome::Open,
            )),
            OutputMethod::Apo => {
                let device = self.devices.iter().find(|d| d.is_default)?;
                if device.has_apo {
                    return self.apo_notice();
                }
                Some((
                    format!(
                        "아직 소리에 적용되지 않습니다. {}에 한 번만 설정하면 됩니다.",
                        device.name
                    ),
                    setup,
                    Outcome::Open,
                ))
            }
            OutputMethod::Relay => match &self.status.state {
                State::NoOutput => Some((
                    "듣는 장치를 찾을 수 없습니다. 장치를 선택하세요.".into(),
                    setup,
                    Outcome::Open,
                )),
                State::SameDevice => Some((
                    "Windows 기본 출력이 듣는 장치와 같아 중계할 수 없습니다. 기본 출력을 다른 장치로 바꾸세요."
                        .into(),
                    "소리 설정 열기",
                    Outcome::OpenSoundSettings,
                )),
                State::NoDefaultDevice => Some((
                    "Windows에 출력 장치가 없습니다.".into(),
                    "소리 설정 열기",
                    Outcome::OpenSoundSettings,
                )),
                State::Failed(reason) => Some((
                    format!("중계하지 못했습니다. 재시도 중입니다: {reason}"),
                    setup,
                    Outcome::Open,
                )),
                State::Starting | State::Monitoring | State::Relaying => None,
            },
        }
    }

    pub(super) fn banner(&mut self, ui: &mut Ui) {
        let (notice, dialog) = match self.page {
            Page::Sound => (self.notice(), Dialog::Output),
            Page::Microphone => (self.mic_notice(), Dialog::Microphone),
        };
        let Some((text, label, outcome)) = notice else {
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
                        if button(ui, label, Emphasis::Normal, true).clicked() {
                            match outcome {
                                Outcome::Open => self.open(dialog),
                                other => self.outcome(ui.ctx(), other),
                            }
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(text).truncate());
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
                        self.open(Dialog::SaveAs(self.model.suggested_name()));
                    }
                } else if button(ui, "새 프리셋으로 저장", Emphasis::Primary, modified)
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    self.open(Dialog::SaveAs(self.model.suggested_name()));
                }
                if self.model.preset().is_some()
                    && modified
                    && button(ui, "변경 모두 취소", Emphasis::Normal, true)
                        .on_hover_text("저장된 프리셋 값으로 돌아갑니다")
                        .clicked()
                {
                    let id = self.model.session.preset_id.clone().unwrap_or_default();
                    self.step(|m| m.select_preset(&id));
                    let undo = Some(ToastUndo::LastEdit);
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
                    ui.add(
                        egui::Label::new(RichText::new(name).font(theme::semibold(20.0)))
                            .truncate(),
                    );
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
        let editor_height = theme::CONTROL_HEIGHT + 20.0;
        let below = editor_height + bands::STRIP_HEIGHT + 2.0 * ui.spacing().item_spacing.y;
        let height = (ui.available_height() - below).max(160.0);
        self.graph
            .show(ui, &mut self.model, self.analyzer.as_ref(), height);
        bands::editor(ui, &mut self.model);
        bands::strip(ui, &mut self.model, &self.meter);
    }

    pub(super) fn microphone_view(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 12.0;
        self.banner(ui);
        let view = microphone::View {
            notice: self.mic_notice().is_some(),
            in_use: self.mic_status.streams > 0,
            lock: self.voice_status.lock,
            device: self.microphone().map(|d| d.name.clone()),
            input: self.mic_input.level(),
            output: self.mic_output.level(),
            test: self.test.state(),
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
            microphone::Action::Credits => {
                self.open(Dialog::Credits);
                Ok(())
            }
            microphone::Action::Autostart(on) => {
                let result = backend.set_autostart(on);
                self.autostart = backend.autostart();
                self.report(ui.ctx(), "자동 시작을 바꾸지 못했습니다", result);
                return;
            }
            microphone::Action::Record => self.test.record(backend, &device),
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

    pub(super) fn show_toast(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let Some(toast) = self.toast.take_if(|t| t.until > now) else {
            self.toast = None;
            return;
        };
        ctx.request_repaint_after(Duration::from_secs_f64(toast.until - now));
        let undo = egui::Area::new("toast".into())
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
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
            Some(ToastUndo::LastEdit) => self.undo(ctx),
            Some(ToastUndo::Deleted(id)) => {
                let result = self.model.restore_deleted(&id);
                self.report(ctx, "복원하지 못했습니다", result);
            }
            None => {}
        }
    }
}

/// A device in the header.
fn header_button(ui: &mut Ui, text: &str, icon: Icon, color: egui::Color32) -> egui::Response {
    // Leaves room for the icon.
    let text = RichText::new(format!("      {text}")).font(theme::regular(13.0));
    let response = ui.add(
        egui::Button::new(text)
            .corner_radius(theme::RADIUS)
            .min_size(vec2(0.0, theme::CONTROL_HEIGHT)),
    );
    let center = egui::pos2(response.rect.left() + 20.0, response.rect.center().y);
    let rect = egui::Rect::from_center_size(center, vec2(16.0, 16.0));
    paint_icon(ui, rect, icon, color);
    response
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
