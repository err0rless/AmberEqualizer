#[cfg(test)]
mod tests;

use std::io;
use std::path::Path;
use std::time::Duration;

use eframe::egui::{
    self, Align, CentralPanel, Context, CornerRadius, Frame, Key, KeyboardShortcut, Layout, Margin,
    Modifiers, RichText, SidePanel, Stroke, TopBottomPanel, Ui, ViewportCommand, vec2,
};
use eq_audio::{Device, MicStatus, Mode, State, Status};
use eq_core::{Analyzer, Profile};
use eq_voice::VoiceConfig;

use crate::backend::Backend;
use crate::model::{Model, OutputMethod};
use crate::theme;
use crate::ui::bands::{self, LevelMeter};
use crate::ui::dialogs::{self, Dialog, Outcome, System};
use crate::ui::graph::Graph;
use crate::ui::microphone;
use crate::ui::sidebar::{self, Action};
use crate::ui::widgets::{Emphasis, Icon, button, icon_button, paint_icon, switch, tabs};
use crate::voice::{Enrollment, Test, VoiceStatus};

const SPECTRUM_POINTS: usize = 160;
/// Pauses that end an edit, so that a drag or a scroll is one undo step.
const COMMIT_AFTER: f64 = 0.35;
const SAVE_AFTER: f64 = 1.0;
/// Pause before saving is tried again after a failure.
const SAVE_RETRY: f64 = 10.0;
/// Minimum time between updates of the audio path while dragging.
const APPLY_INTERVAL: f64 = 0.04;
const TOAST_SECONDS: f64 = 6.0;
/// Pause before a failed setup is tried again.
const RETRY_AFTER: f64 = 3.0;

/// Settings the audio path was last updated with.
#[derive(Clone, PartialEq)]
struct Applied {
    method: OutputMethod,
    output: Option<String>,
    enabled: bool,
    profile: Profile,
    /// Guid of the microphone to filter, if any.
    microphone: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Sound,
    Microphone,
}

struct Toast {
    text: String,
    undo: Option<ToastUndo>,
    until: f64,
}

enum ToastUndo {
    LastEdit,
    /// Id of the preset.
    Deleted(String),
}

pub struct App {
    model: Model,
    backend: Box<dyn Backend>,
    devices: Vec<Device>,
    status: Status,
    microphones: Vec<Device>,
    mic_status: MicStatus,
    voice_status: VoiceStatus,
    /// Devices that Equalizer APO was not installed on at some point since the
    /// start, and those of them that have it now. Windows may need a restart
    /// for these.
    seen_without_apo: Vec<String>,
    newly_set_up: Vec<String>,

    page: Page,
    test: Test,
    enrollment: Option<Enrollment>,
    enroll_error: Option<String>,
    /// A recording did not reach the plugin although it is set up.
    mic_unreached: bool,
    autostart: bool,

    applied: Option<Applied>,
    applied_at: f64,
    /// Why Equalizer APO could not be set up and when to try again.
    apo_error: Option<(String, f64)>,
    /// The user holds the button that plays the original sound.
    comparing: bool,
    /// Settings of the running microphone filter.
    voice: Option<VoiceConfig>,
    /// Session as of the previous frame and when it last changed.
    last_profile: Profile,
    changed_at: f64,
    /// Not to be saved again before this time.
    save_at: f64,

    graph: Graph,
    analyzer: Option<Analyzer>,
    samples: Vec<f32>,
    meter: LevelMeter,
    mic_input: LevelMeter,
    mic_output: LevelMeter,

    dialog: Option<Dialog>,
    dialog_is_new: bool,
    toast: Option<Toast>,
    closing: bool,
    /// Frames until the window is minimized after the start.
    minimize_in: Option<u8>,
}

impl App {
    pub fn new(ctx: &Context, dir: &Path, backend: Box<dyn Backend>) -> Self {
        theme::apply(ctx);
        let (mut model, problems) = Model::load(dir);
        // The recommended method needs no decision, only its setup.
        if model.session.method == OutputMethod::Unset {
            model.session.method = OutputMethod::Apo;
        }
        let needs_install = model.session.method == OutputMethod::Apo && !backend.apo_installed();
        Self {
            last_profile: model.session.profile.clone(),
            devices: Vec::new(),
            status: Status::default(),
            microphones: Vec::new(),
            mic_status: MicStatus::default(),
            voice_status: VoiceStatus::default(),
            seen_without_apo: Vec::new(),
            newly_set_up: Vec::new(),
            page: Page::Sound,
            test: Test::default(),
            enrollment: None,
            enroll_error: None,
            mic_unreached: false,
            autostart: backend.autostart(),
            apo_error: None,
            comparing: false,
            voice: None,
            applied: None,
            applied_at: f64::NEG_INFINITY,
            changed_at: 0.0,
            save_at: 0.0,
            graph: Graph::default(),
            analyzer: None,
            samples: Vec::new(),
            meter: LevelMeter::default(),
            mic_input: LevelMeter::default(),
            mic_output: LevelMeter::default(),
            dialog: needs_install.then_some(Dialog::Output),
            dialog_is_new: true,
            toast: (!problems.is_empty()).then(|| Toast {
                text: problems.join("\n"),
                undo: None,
                until: 15.0,
            }),
            closing: false,
            minimize_in: None,
            model,
            backend,
        }
    }

    /// The window only reacts to that once it has been shown.
    pub fn start_minimized(&mut self) {
        self.minimize_in = Some(2);
    }

    // --- Actions ---------------------------------------------------------

    fn open(&mut self, dialog: Dialog) {
        self.dialog = Some(dialog);
        self.dialog_is_new = true;
    }

    fn notify(&mut self, ctx: &Context, text: impl Into<String>, undo: Option<ToastUndo>) {
        self.toast = Some(Toast {
            text: text.into(),
            undo,
            until: ctx.input(|i| i.time) + TOAST_SECONDS,
        });
    }

    fn report(&mut self, ctx: &Context, what: &str, result: io::Result<()>) -> bool {
        if let Err(e) = &result {
            self.notify(ctx, format!("{what}: {e}"), None);
        }
        result.is_ok()
    }

    /// Runs an edit that is one undo step of its own.
    fn step<R>(&mut self, edit: impl FnOnce(&mut Model) -> R) -> R {
        self.model.commit();
        let result = edit(&mut self.model);
        self.model.commit();
        result
    }

    fn save(&mut self, ctx: &Context) {
        if self.model.can_overwrite() {
            let result = self.step(Model::save);
            if self.report(ctx, "저장하지 못했습니다", result) {
                self.notify(ctx, "저장했습니다", None);
            }
        } else if self.model.is_modified() {
            self.open(Dialog::SaveAs(self.model.suggested_name()));
        }
    }

    fn preset_action(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Select(id) => {
                let loses_edits = self.model.preset().is_some() && self.model.is_modified();
                self.step(|m| m.select_preset(&id));
                if loses_edits {
                    self.notify(
                        ctx,
                        "저장하지 않은 변경을 닫았습니다",
                        Some(ToastUndo::LastEdit),
                    );
                } else {
                    // The way back to a deleted preset stays open.
                    self.toast
                        .take_if(|t| !matches!(t.undo, Some(ToastUndo::Deleted(_))));
                }
            }
            Action::New => self.open(Dialog::SaveAs(self.model.suggested_name())),
            Action::Import => {
                if let Some(path) = self.backend.pick_import() {
                    self.import(ctx, &path);
                }
            }
            Action::Rename(id) => {
                if let Some(preset) = self.model.library().get(&id) {
                    let name = preset.name.clone();
                    self.open(Dialog::Rename { id, name });
                }
            }
            Action::Duplicate(id) => {
                let result = self.step(|m| m.duplicate_preset(&id));
                self.report(ctx, "복제하지 못했습니다", result);
            }
            Action::Export(id) => self.export(ctx, &id),
            Action::Delete(id) => {
                let name = self.model.library().get(&id).map(|p| p.name.clone());
                let result = self.step(|m| m.delete_preset(&id));
                if self.report(ctx, "삭제하지 못했습니다", result) {
                    let text = format!("'{}' 프리셋을 삭제했습니다", name.unwrap_or_default());
                    self.notify(ctx, text, Some(ToastUndo::Deleted(id)));
                }
            }
        }
    }

    fn undo(&mut self, ctx: &Context) {
        let result = self.model.undo();
        self.report(ctx, "실행 취소를 저장하지 못했습니다", result);
    }

    fn redo(&mut self, ctx: &Context) {
        let result = self.model.redo();
        self.report(ctx, "다시 실행을 저장하지 못했습니다", result);
    }

    fn import(&mut self, ctx: &Context, path: &Path) {
        let text = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => return self.notify(ctx, format!("파일을 열지 못했습니다: {e}"), None),
        };
        let Some(import) = eq_core::apo::parse(&text) else {
            return self.notify(ctx, "지원하는 필터가 없는 파일입니다", None);
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let count = import.profile.bands.len();
        let result = self.step(|m| m.add_preset(&name, import.profile));
        if self.report(ctx, "프리셋을 저장하지 못했습니다", result) {
            let mut text = format!("필터 {count}개를 가져왔습니다");
            if import.skipped > 0 {
                text += &format!(" (지원하지 않는 {}줄은 제외)", import.skipped);
            }
            self.notify(ctx, text, None);
        }
    }

    fn export(&mut self, ctx: &Context, id: &str) {
        let Some(preset) = self.model.library().get(id) else {
            return;
        };
        let name: String = preset
            .name
            .chars()
            .map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
            .collect();
        let text = eq_core::apo::export(&preset.profile);
        if let Some(path) = self.backend.pick_export(&format!("{name}.txt")) {
            let result = std::fs::write(path, text);
            if self.report(ctx, "내보내지 못했습니다", result) {
                self.notify(ctx, "내보냈습니다", None);
            }
        }
    }

    // --- Audio -----------------------------------------------------------

    /// The chosen microphone, or the Windows default.
    fn microphone(&self) -> Option<&Device> {
        let id = self.model.session.microphone.device.as_ref();
        self.microphones.iter().find(|d| match id {
            Some(id) => d.id == *id,
            None => d.is_default,
        })
    }

    /// Brings the audio path in line with the session.
    fn sync_audio(&mut self, ctx: &Context) {
        // Before the first scan the microphone would seem to be missing.
        if self.devices.is_empty() && self.microphones.is_empty() {
            return;
        }
        let session = &self.model.session;
        let voice = session
            .microphone
            .enabled
            .then_some(&session.microphone.voice);
        if self.voice.as_ref() != voice {
            self.backend.set_voice(voice);
            self.voice = voice.cloned();
        }

        let wanted = self.wanted();
        let now = ctx.input(|i| i.time);
        let retry = self.apo_error.as_ref().is_some_and(|(_, at)| now >= *at);
        if self.applied.as_ref() == Some(&wanted) && !retry {
            return;
        }
        let wait = self.applied_at + APPLY_INTERVAL - now;
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
            return;
        }
        self.applied_at = now;
        let result = self.apply(wanted);
        self.apo_error = result.err().map(|e| (e.to_string(), now + RETRY_AFTER));
    }

    /// What the session asks for.
    fn wanted(&self) -> Applied {
        let session = &self.model.session;
        let microphone = self.microphone().filter(|_| session.microphone.enabled);
        Applied {
            method: session.method,
            output: session.relay_output.clone(),
            enabled: session.enabled,
            profile: if self.comparing {
                without_bands(&session.profile)
            } else {
                session.profile.clone()
            },
            microphone: microphone.map(|d| d.guid().to_owned()),
        }
    }

    fn apply(&mut self, wanted: Applied) -> io::Result<()> {
        self.backend.set_profile(&wanted.profile, wanted.enabled);
        self.backend.set_mode(match wanted.method {
            OutputMethod::Relay => Mode::Relay {
                output: wanted.output.clone(),
            },
            OutputMethod::Unset | OutputMethod::Apo => Mode::Monitor,
        });
        let mut result = Ok(());
        if self.backend.apo_installed() {
            let in_apo = wanted.enabled && wanted.method == OutputMethod::Apo;
            let profile = in_apo.then_some(&wanted.profile);
            result = self
                .backend
                .apply_apo(profile, wanted.microphone.as_deref());
        }
        self.applied = Some(wanted);
        result
    }

    fn poll_audio(&mut self, ctx: &Context) {
        self.devices = self.backend.devices();
        self.status = self.backend.status();
        let dt = ctx.input(|i| i.stable_dt).min(0.25);
        self.meter
            .update(self.status.peak, self.status.limiter_gain, dt);
        self.microphones = self.backend.microphones();
        (self.mic_status, self.voice_status) = self.backend.mic_status();
        self.watch_setup(ctx);
        self.mic_input.update(self.mic_status.input_peak, 1.0, dt);
        self.mic_output.update(self.mic_status.output_peak, 1.0, dt);
        self.mic_unreached &= self.mic_status.streams == 0;
        let sample_rate = self.backend.take_samples(&mut self.samples) as f32;
        if sample_rate > 0.0 {
            let analyzer = self
                .analyzer
                .take_if(|a| a.sample_rate() == sample_rate)
                .unwrap_or_else(|| Analyzer::new(sample_rate, SPECTRUM_POINTS));
            let analyzer = self.analyzer.insert(analyzer);
            analyzer.push(&self.samples);
            analyzer.update(dt);
        }

        // Animate only while someone is looking, games need the GPU.
        let focused = ctx.input(|i| i.focused);
        let silent = self.analyzer.as_ref().is_none_or(Analyzer::is_silent);
        let silent = match self.page {
            Page::Sound => silent,
            Page::Microphone => self.mic_status.streams == 0 && !self.test.is_active(),
        };
        let interval = match (focused, silent) {
            (true, false) => Duration::from_millis(16),
            (true, true) => Duration::from_millis(100),
            (false, false) => Duration::from_millis(66),
            (false, true) => Duration::from_millis(250),
        };
        ctx.request_repaint_after(interval);
    }

    /// Tells the user when Equalizer APO has been installed on a device.
    fn watch_setup(&mut self, ctx: &Context) {
        let mut installed = None;
        for device in self.devices.iter().chain(&self.microphones) {
            let known = self.seen_without_apo.contains(&device.id);
            if !device.has_apo && !known {
                self.seen_without_apo.push(device.id.clone());
            } else if device.has_apo && known && !self.newly_set_up.contains(&device.id) {
                self.newly_set_up.push(device.id.clone());
                installed = Some(device.name.clone());
            }
        }
        if let Some(name) = installed {
            let text = format!("{name}에 설정했습니다. 변화가 없으면 PC를 재부팅하세요.");
            self.notify(ctx, text, None);
        }
    }

    /// Ends undo steps and saves the session once the user pauses.
    fn settle(&mut self, ctx: &Context) {
        let (now, pointer_down) = ctx.input(|i| (i.time, i.pointer.any_down()));
        if self.last_profile != self.model.session.profile {
            self.last_profile.clone_from(&self.model.session.profile);
            self.changed_at = now;
        }
        let idle = if pointer_down {
            0.0
        } else {
            now - self.changed_at
        };
        if idle > COMMIT_AFTER {
            self.model.commit();
        }
        if idle > SAVE_AFTER && now >= self.save_at {
            let result = self.model.save_session();
            if !self.report(ctx, "설정을 저장하지 못했습니다", result) {
                self.save_at = now + SAVE_RETRY;
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.dialog.is_some() {
            return;
        }
        let pressed = |modifiers, key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
        };
        if self.page == Page::Microphone {
            if ctx.memory(|m| m.focused().is_none()) && pressed(Modifiers::NONE, Key::Space) {
                self.model.session.microphone.enabled ^= true;
            }
            return;
        }
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        if pressed(ctrl_shift, Key::Z) || pressed(Modifiers::COMMAND, Key::Y) {
            self.redo(ctx);
        }
        if pressed(Modifiers::COMMAND, Key::Z) {
            self.undo(ctx);
        }
        if pressed(Modifiers::COMMAND, Key::S) {
            self.save(ctx);
        }

        // Plain keys belong to the focused widget, if there is one.
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let pressed = |key| pressed(Modifiers::NONE, key);
        if pressed(Key::Space) {
            self.model.session.enabled ^= true;
        }
        let Some(index) = self.model.selected_band else {
            return;
        };
        let steps = pressed(Key::ArrowUp) as i32 - pressed(Key::ArrowDown) as i32;
        if steps != 0 {
            bands::nudge(&mut self.model.session.profile.bands[index], steps as f32);
        }
        let last = self.model.session.profile.bands.len() - 1;
        if pressed(Key::ArrowLeft) {
            self.model.selected_band = Some(index.saturating_sub(1));
        }
        if pressed(Key::ArrowRight) {
            self.model.selected_band = Some((index + 1).min(last));
        }
        if pressed(Key::Delete) {
            self.step(|m| m.remove_band(index));
        }
        if pressed(Key::Escape) {
            self.model.selected_band = None;
        }
    }

    // --- Views -----------------------------------------------------------

    fn header(&mut self, ui: &mut Ui) {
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

    fn microphone_menu(&mut self, ui: &mut Ui) {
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
    fn output_button(&mut self, ui: &mut Ui) {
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
    fn mic_notice(&self) -> Option<(String, &'static str, Outcome)> {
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

    fn apo_notice(&self) -> Option<(String, &'static str, Outcome)> {
        let (reason, _) = self.apo_error.as_ref()?;
        Some((
            format!("설정을 저장하지 못해 적용되지 않았습니다: {reason}"),
            "다시 시도",
            Outcome::Retry,
        ))
    }

    /// The reason why the user would not hear the equalizer, with a remedy.
    fn notice(&self) -> Option<(String, &'static str, Outcome)> {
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

    fn banner(&mut self, ui: &mut Ui) {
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

    fn title_row(&mut self, ui: &mut Ui) {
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

    fn main_view(&mut self, ui: &mut Ui) {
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

    fn microphone_view(&mut self, ui: &mut Ui) {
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

    /// Continues recordings that run in the background.
    fn update_recordings(&mut self, ctx: &Context) {
        let was_recording = self.test.is_recording();
        let config = &self.model.session.microphone.voice;
        let problem = self.test.update(&mut *self.backend, config);
        if was_recording && !self.test.is_recording() && problem.is_none() {
            let set_up = self.voice.is_some() && self.microphone().is_some_and(|d| d.has_apo);
            self.mic_unreached = set_up && self.mic_status.streams == 0;
        }
        if let Some(problem) = problem {
            self.notify(ctx, problem, None);
        }

        let Some(result) = self.enrollment.as_mut().and_then(Enrollment::result) else {
            return;
        };
        self.enrollment = None;
        match result {
            Ok(print) => {
                let microphone = &mut self.model.session.microphone;
                microphone.voice.print = Some(print);
                microphone.voice.lock = true;
                // Nobody enrols without wanting to use it.
                microphone.enabled = true;
                self.dialog = None;
                self.notify(
                    ctx,
                    "내 목소리를 등록했습니다. 이제 다른 사람 목소리를 막습니다.",
                    None,
                );
            }
            Err(problem) => self.enroll_error = Some(problem),
        }
    }

    fn show_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let is_new = std::mem::take(&mut self.dialog_is_new);
        let system = System {
            devices: &self.devices,
            status: &self.status,
            apo_installed: self.backend.apo_installed(),
            microphone: self.microphone(),
            needs_reboot: self.mic_unreached,
            newly_set_up: &self.newly_set_up,
            enrollment: self.enrollment.as_ref(),
            enroll_error: self.enroll_error.as_deref(),
        };
        // The system borrows the app, so the settings are edited on the side.
        let mut session = self.model.session.clone();
        let outcome = dialogs::show(ctx, &mut dialog, &mut session, &system, is_new);
        self.model.session = session;
        if matches!(
            outcome,
            Outcome::Open
                | Outcome::OpenDeviceSelector
                | Outcome::OpenApoWebsite
                | Outcome::OpenSoundSettings
                | Outcome::StartEnrollment
        ) {
            self.dialog = Some(dialog);
        }
        self.outcome(ctx, outcome);
    }

    fn outcome(&mut self, ctx: &Context, outcome: Outcome) {
        match outcome {
            Outcome::Open => {}
            Outcome::Close => self.enrollment = None,
            Outcome::StartEnrollment => {
                self.test.stop();
                self.enroll_error = None;
                let device = self.microphone().map(|d| d.id.clone()).unwrap_or_default();
                match Enrollment::start(&mut *self.backend, &device) {
                    Ok(enrollment) => self.enrollment = Some(enrollment),
                    Err(e) => self.enroll_error = Some(e),
                }
            }
            Outcome::Retry => self.apo_error = self.apo_error.take().map(|(e, _)| (e, 0.0)),
            Outcome::UseDefaultMicrophone => self.model.session.microphone.device = None,
            Outcome::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            Outcome::SaveAs(name) => {
                let result = self.step(|m| m.save_as(&name));
                if self.report(ctx, "저장하지 못했습니다", result) {
                    self.notify(ctx, "새 프리셋을 저장했습니다", None);
                }
            }
            Outcome::Rename { id, name } => {
                let result = self.model.rename_preset(&id, &name);
                self.report(ctx, "이름을 바꾸지 못했습니다", result);
            }
            Outcome::Quit => {
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Outcome::OpenDeviceSelector => {
                let result = self.backend.open_apo_device_selector();
                self.report(ctx, "장치 선택 도구를 열지 못했습니다", result);
            }
            Outcome::OpenApoWebsite => {
                let result = self.backend.open_apo_website();
                self.report(ctx, "브라우저를 열지 못했습니다", result);
            }
            Outcome::OpenSoundSettings => {
                let result = self.backend.open_sound_settings();
                self.report(ctx, "소리 설정을 열지 못했습니다", result);
            }
        }
    }

    fn show_toast(&mut self, ctx: &Context) {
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

    fn handle_close(&mut self, ctx: &Context) {
        let requested = ctx.input(|i| i.viewport().close_requested());
        // Closing a running relay silences the listening device, and others
        // would suddenly hear the unfiltered microphone.
        let relaying = self.status.state == State::Relaying;
        if requested && !self.closing && (relaying || self.mic_status.streams > 0) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // Nobody would see the question in a minimized window.
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            self.open(Dialog::ConfirmClose {
                relaying,
                microphone: self.mic_status.streams > 0,
            });
        }
    }
}

impl App {
    /// Runs one frame.
    fn show(&mut self, ctx: &Context) {
        self.poll_audio(ctx);
        self.handle_close(ctx);
        self.shortcuts(ctx);
        self.update_recordings(ctx);
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(path) = dropped {
            self.import(ctx, &path);
        }

        let line = Stroke::new(1.0, theme::LINE);
        TopBottomPanel::top("header")
            .exact_height(56.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::SIDEBAR)
                    .inner_margin(Margin::symmetric(20, 0)),
            )
            .show(ctx, |ui| self.header(ui));
        if self.page == Page::Sound {
            let action = SidePanel::left("presets")
                .exact_width(248.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(theme::SIDEBAR).inner_margin(Margin {
                    left: 16,
                    right: 10,
                    top: 8,
                    bottom: 12,
                }))
                .show(ctx, |ui| sidebar::show(ui, &self.model))
                .inner;
            if let Some(action) = action {
                self.preset_action(ctx, action);
            }
        }
        // Shows behind the rounded corner of the main area.
        ctx.layer_painter(egui::LayerId::background()).rect_filled(
            ctx.available_rect(),
            0.0,
            theme::SIDEBAR,
        );
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG)
                    .stroke(line)
                    .corner_radius(CornerRadius {
                        nw: if self.page == Page::Sound { 12 } else { 0 },
                        ..CornerRadius::ZERO
                    })
                    .inner_margin(Margin::same(20)),
            )
            .show(ctx, |ui| match self.page {
                Page::Sound => self.main_view(ui),
                Page::Microphone => self.microphone_view(ui),
            });
        self.show_dialog(ctx);
        self.show_toast(ctx);

        self.settle(ctx);
        self.sync_audio(ctx);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.show(ctx);
        self.minimize_in = match self.minimize_in {
            Some(0) => {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                None
            }
            Some(frames) => {
                ctx.request_repaint();
                Some(frames - 1)
            }
            None => None,
        };
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // The window is gone, there is nobody left to tell about a failure.
        let _ = self.model.save_session();
        // Equalizer APO keeps the last setup, so it has to be the final one.
        self.comparing = false;
        let wanted = self.wanted();
        if self.applied.as_ref().is_some_and(|a| *a != wanted) {
            let _ = self.apply(wanted);
        }
    }
}

/// The original sound, as loud as with the profile.
fn without_bands(profile: &Profile) -> Profile {
    Profile {
        preamp_db: profile.effective_preamp_db(),
        auto_preamp: false,
        leveling: 0.0,
        bands: Vec::new(),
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
