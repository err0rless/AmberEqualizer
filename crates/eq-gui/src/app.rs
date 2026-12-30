mod audio;
mod background;
mod check;
mod microphone;
mod notices;
#[cfg(test)]
mod tests;
mod tray;
mod views;
mod volume;

pub use tray::menu_window;

use std::io;
use std::path::Path;
use std::sync::Arc;

use check::Check;
use eframe::egui::{
    self, CentralPanel, Context, Event, Frame, Key, KeyboardShortcut, Margin, Modifiers, Order,
    Popup, Rect, TextureHandle, TextureOptions, Ui, ViewportCommand,
};
use eq_audio::{Device, MicStatus, State, Status};
use eq_core::{Analyzer, Follower, Profile, tr};
use eq_voice::VoiceConfig;
use microphone::MicState;

use crate::backend::{Backend, OpenProgram};
use crate::finding::Remedy;
use crate::logo::Logo;
use crate::measuring::Measuring;
use crate::model::{Model, OutputMethod};
use crate::outputs::Sounds;
use crate::theme;
use crate::ui::bands::{self, LevelMeter};
use crate::ui::clicks;
use crate::ui::dialogs::{self, Dialog, NewPreset, Outcome, System};
use crate::ui::glass::Glass;
use crate::ui::graph::Graph;
use crate::ui::motion;
use crate::ui::presets::Action;
use crate::voice::Enrollment;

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
/// Seconds between two looks at the files of Equalizer APO.
const VERIFY_INTERVAL: f64 = 5.0;
/// Seconds between two looks at whether Windows wants to see animations.
const ANIMATIONS_INTERVAL: f64 = 1.0;

/// Id of a device, and a time.
type Chosen = (String, f64);

/// Settings the audio path was last updated with.
#[derive(Clone, PartialEq)]
struct Applied {
    method: OutputMethod,
    output: Option<String>,
    enabled: bool,
    /// Of the output in use.
    profile: Profile,
    /// For Equalizer APO, which works on all outputs.
    sounds: Sounds,
    /// Guid of the microphone to filter, if any.
    microphone: Option<String>,
    /// Guid of an output that should prove that it is processed.
    check: Option<String>,
    /// Someone can see the spectrum.
    visible: bool,
}

impl Applied {
    /// Equalizer APO has something to do.
    fn uses_apo(&self) -> bool {
        (self.enabled && self.method == OutputMethod::Apo) || self.microphone.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Sound,
    Volume,
    Microphone,
    Games,
    Settings,
}

struct Toast {
    text: String,
    undo: Option<ToastUndo>,
    until: f64,
}

enum ToastUndo {
    /// The last edit, with the revision after it.
    Edit(Option<u64>),
    /// Id of the preset.
    Deleted(String),
}

pub struct App {
    model: Model,
    backend: Box<dyn Backend>,
    devices: Vec<Device>,
    /// Chosen by the user, but not reported by Windows yet, and until when to wait.
    chosen_output: Option<Chosen>,
    chosen_input: Option<Chosen>,
    status: Status,
    /// Devices that Equalizer APO was not installed on at some point since the
    /// start, and those of them that have it now. Windows may need a restart
    /// for these.
    seen_without_apo: Vec<String>,
    newly_set_up: Vec<String>,

    page: Page,
    /// The one of the previous frame.
    last_page: Page,
    /// The side that the page comes from, 1 is the right one.
    turn: f32,
    /// Of each window. Missing when the graphics card cannot do it.
    glass: Vec<Arc<Glass>>,
    /// When to ask again whether anything may move.
    animations_at: f64,
    mic: MicState,
    autostart: bool,

    applied: Option<Applied>,
    applied_at: f64,
    /// Why Equalizer APO could not be set up and when to try again.
    apo_error: Option<(String, f64)>,
    /// When to look at its setup again.
    verify_at: f64,
    /// The user holds the button that plays the original sound.
    comparing: bool,
    /// Settings of the running microphone filter.
    voice: Option<VoiceConfig>,
    /// The profile of the previous frame and when it last changed.
    last_profile: Profile,
    changed_at: f64,
    /// Not to be saved again before this time.
    save_at: f64,

    graph: Graph,
    analyzer: Option<Analyzer>,
    /// What the dynamic bands are doing.
    follower: Option<Follower>,
    samples: Vec<f32>,
    meter: LevelMeter,

    dialog: Option<Dialog>,
    dialog_is_new: bool,
    /// The place of what has opened it.
    dialog_from: Option<Rect>,
    /// Room that the message above the graph takes.
    banner: f32,
    toast: Option<Toast>,
    closing: bool,
    /// Frames until the window is hidden after the start.
    hide_in: Option<u8>,
    /// Whether the window can be seen.
    visible: bool,

    /// When to look at the running programs again.
    games_at: f64,
    /// Offered for adding a game.
    programs: Vec<OpenProgram>,
    /// Finds out how a game sounds.
    measuring: Option<Measuring>,
    /// Something had the keyboard focus in the last frame.
    had_focus: bool,
    mixing: volume::Mixing,
    /// The open menu of the icon in the notification area.
    tray: Option<tray::TrayMenu>,
    /// To choose from in the settings.
    logos: Vec<(Logo, TextureHandle)>,
    check: Check,
}

impl App {
    pub fn new(ctx: &Context, dir: &Path, backend: Box<dyn Backend>) -> Self {
        theme::apply(ctx);
        let (model, problems) = Model::load(dir);
        let needs_install = model.session.method == OutputMethod::Apo && !backend.apo_installed();
        Self {
            last_profile: model.session.profile.clone(),
            devices: Vec::new(),
            chosen_output: None,
            chosen_input: None,
            status: Status::default(),
            seen_without_apo: Vec::new(),
            newly_set_up: Vec::new(),
            page: Page::Sound,
            last_page: Page::Sound,
            turn: 0.0,
            glass: Vec::new(),
            animations_at: 0.0,
            mic: MicState::default(),
            autostart: backend.autostart(),
            apo_error: None,
            verify_at: 0.0,
            comparing: false,
            voice: None,
            applied: None,
            applied_at: f64::NEG_INFINITY,
            changed_at: 0.0,
            save_at: 0.0,
            graph: Graph::default(),
            analyzer: None,
            follower: None,
            samples: Vec::new(),
            meter: LevelMeter::default(),
            dialog: needs_install.then_some(Dialog::Output),
            dialog_is_new: true,
            dialog_from: None,
            banner: 0.0,
            toast: (!problems.is_empty()).then(|| Toast {
                text: problems.join("\n"),
                undo: None,
                until: 15.0,
            }),
            closing: false,
            hide_in: None,
            visible: true,
            games_at: 0.0,
            programs: Vec::new(),
            measuring: None,
            had_focus: false,
            mixing: volume::Mixing::default(),
            tray: None,
            logos: Vec::new(),
            check: Check::default(),
            model,
            backend,
        }
    }

    /// Panels let what is behind them shine through. They are plain without this.
    pub fn use_glass(&mut self, glass: Arc<Glass>) {
        self.glass.push(glass);
    }

    /// eframe shows the window after the first frame, whatever it was before.
    pub fn start_hidden(&mut self) {
        self.hide_in = Some(2);
    }

    /// Ends what only makes sense on a page after the user has left it.
    fn leave_page(&mut self) {
        let left = std::mem::replace(&mut self.last_page, self.page);
        if left == self.page {
            return;
        }
        match left {
            // It would play the recording without a way to stop it.
            Page::Microphone => self.mic.test.stop(),
            // What was found may no longer be true later.
            Page::Settings => {
                self.check = Check::Idle;
            }
            Page::Sound | Page::Volume | Page::Games => {}
        }
    }

    // --- Actions ---------------------------------------------------------

    fn open(&mut self, dialog: Dialog) {
        // It would go on behind another dialog.
        self.mic.enrollment = None;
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
            if self.report(ctx, tr("저장하지 못했습니다", "Couldn't save"), result) {
                self.notify(ctx, tr("저장했습니다", "Saved"), None);
            }
        } else if self.model.is_modified() {
            self.ask_for_name();
        }
    }

    fn ask_for_name(&mut self) {
        let session = &self.model.session;
        self.open(Dialog::SaveAs(NewPreset {
            name: self.model.suggested_name(),
            profile: session.profile.clone(),
            output: session.outputs.owner().map(Into::into),
            game: session.game_of_sound().map(|g| g.program.clone()),
        }));
    }

    fn save_new(&mut self, ctx: &Context, new: NewPreset) {
        let name = new.name.trim();
        let session = &self.model.session;
        let game = session.game_of_sound().map(|g| &g.program);
        let is_same_sound = game == new.game.as_ref()
            && (game.is_some() || session.outputs.owner() == new.output.as_deref());
        let result = if is_same_sound {
            self.step(|m| m.add_preset(name, new.profile))
        } else {
            self.model
                .store_preset(name, new.profile, new.game.is_none())
        };
        // Who tunes the sound of a game wants to have it the next time.
        let (id, result) = result;
        let games = &mut self.model.session.games;
        let game = new
            .game
            .and_then(|program: String| games.assign(&program, &id));
        let text = match game {
            Some(game) => tr!(
                "새 프리셋을 저장하고 {game}에 지정했습니다",
                "Saved the new preset for {game}"
            ),
            None => tr("새 프리셋을 저장했습니다", "Saved the new preset").into(),
        };
        if self.report(ctx, tr("저장하지 못했습니다", "Couldn't save"), result) {
            self.notify(ctx, text, None);
        }
    }

    fn preset_action(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Select(id) => {
                let loses_edits = self.model.preset().is_some() && self.model.is_modified();
                self.step(|m| m.select_preset(&id));
                if loses_edits {
                    let undo = ToastUndo::Edit(self.model.revision());
                    self.notify(
                        ctx,
                        tr(
                            "저장하지 않은 변경을 취소했습니다",
                            "Discarded unsaved changes",
                        ),
                        Some(undo),
                    );
                } else {
                    // The way back to a deleted preset stays open.
                    self.toast
                        .take_if(|t| !matches!(t.undo, Some(ToastUndo::Deleted(_))));
                }
            }
            Action::New => self.ask_for_name(),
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
                self.report(ctx, tr("복제하지 못했습니다", "Couldn't duplicate"), result);
            }
            Action::Export(id) => self.export(ctx, &id),
            Action::Delete(id) => {
                let name = self.model.library().get(&id).map(|p| p.name.clone());
                let name = name.unwrap_or_default();
                let text = match self.step(|m| m.delete_preset(&id)) {
                    Ok(()) => tr!(
                        "'{name}' 프리셋을 삭제했습니다",
                        "Deleted the preset '{name}'"
                    ),
                    // It is tried again together with the settings.
                    Err(e) => tr!(
                        "'{name}' 프리셋을 삭제했지만 아직 파일에 저장하지 못했습니다: {e}",
                        "Deleted the preset '{name}', but couldn't save that yet: {e}"
                    ),
                };
                self.notify(ctx, text, Some(ToastUndo::Deleted(id)));
            }
        }
    }

    fn undo(&mut self, ctx: &Context) {
        let result = self.model.undo();
        self.report(
            ctx,
            tr("실행 취소를 저장하지 못했습니다", "Couldn't save the undo"),
            result,
        );
    }

    fn redo(&mut self, ctx: &Context) {
        let result = self.model.redo();
        self.report(
            ctx,
            tr("다시 실행을 저장하지 못했습니다", "Couldn't save the redo"),
            result,
        );
    }

    fn import(&mut self, ctx: &Context, path: &Path) {
        let text = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                return self.notify(
                    ctx,
                    tr!("파일을 열지 못했습니다: {e}", "Couldn't open the file: {e}"),
                    None,
                );
            }
        };
        let Some(import) = eq_core::apo::parse(&text) else {
            return self.notify(
                ctx,
                tr(
                    "파일에 사용할 수 있는 필터가 없습니다",
                    "The file has no filters that can be used",
                ),
                None,
            );
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let count = import.profile.bands.len();
        let result = self.step(|m| m.add_preset(&name, import.profile).1);
        if self.report(
            ctx,
            tr("프리셋을 저장하지 못했습니다", "Couldn't save the preset"),
            result,
        ) {
            let mut text = tr!("필터 {count}개를 가져왔습니다", "Imported filters: {count}");
            if import.skipped > 0 {
                text += &tr!(
                    " (지원하지 않는 {}줄 제외)",
                    " (unsupported lines skipped: {})",
                    import.skipped
                );
            }
            if import.limited > 0 {
                text += &tr!(
                    ". 값 {}개는 조절 범위를 넘어 원래와 다르게 들릴 수 있습니다",
                    ". Values limited to the range here: {}. It may sound different from the original",
                    import.limited
                );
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
            if self.report(ctx, tr("내보내지 못했습니다", "Couldn't export"), result) {
                self.notify(ctx, tr("내보냈습니다", "Exported"), None);
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        // Plain keys belong to the focused widget or an open menu, if there is one. With
        // Escape it has lost the focus already.
        let has_focus = ctx.memory(|m| m.focused().is_some());
        let had_focus = std::mem::replace(&mut self.had_focus, has_focus);
        let has_other = has_focus || had_focus || Popup::is_any_open(ctx);
        if self.dialog.is_some() {
            return;
        }
        let pressed = |modifiers, key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
        };
        // Alt+Space opens the menu of the window, and holding the key must not
        // switch back and forth.
        let space = || {
            let is_space = |event: &Event| matches!(event, Event::Key { key: Key::Space, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none());
            ctx.input(|i| i.events.iter().any(is_space))
        };
        if self.page != Page::Sound {
            if self.page == Page::Microphone && !has_other && space() {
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

        if has_other {
            return;
        }
        let pressed = |key| pressed(Modifiers::NONE, key);
        if space() {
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

    fn show_dialog(&mut self, ctx: &Context) {
        dialogs::dim(ctx, self.dialog.is_some());
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let is_new = std::mem::take(&mut self.dialog_is_new);
        if is_new {
            let clicked = ctx.interaction_snapshot(|i| i.clicked);
            let button = clicked.and_then(|id| ctx.read_response(id));
            self.dialog_from = button.map(|response| response.rect);
        }
        let system = System {
            devices: &self.devices,
            output: self.output(),
            status: &self.status,
            apo_installed: self.backend.apo_installed(),
            microphone: self.microphone(),
            needs_reboot: self.needs_reboot(),
            newly_set_up: &self.newly_set_up,
            enrollment: self.mic.enrollment.as_ref(),
            enroll_error: self.mic.enroll_error.as_deref(),
        };
        // The system borrows the app, so the settings are edited on the side.
        let mut session = self.model.session.clone();
        let from = self.dialog_from;
        let outcome = dialogs::show(ctx, &mut dialog, &mut session, &system, is_new, from);
        self.model.session = session;
        if outcome.keeps_open() {
            self.dialog = Some(dialog);
        }
        self.outcome(ctx, outcome);
    }

    fn outcome(&mut self, ctx: &Context, outcome: Outcome) {
        match outcome {
            Outcome::Open => {}
            Outcome::Close => self.mic.enrollment = None,
            Outcome::StartEnrollment => {
                self.mic.test.stop();
                self.mic.enroll_error = None;
                let device = self.microphone().map(|d| d.id.clone()).unwrap_or_default();
                match Enrollment::start(&mut *self.backend, &device) {
                    Ok(enrollment) => self.mic.enrollment = Some(enrollment),
                    Err(e) => self.mic.enroll_error = Some(e),
                }
            }
            Outcome::SetOwnSound(on) => self.set_own_sound(ctx, on),
            Outcome::Hide => self.hide(),
            Outcome::SaveAs(new) => self.save_new(ctx, new),
            Outcome::Rename { id, name } => {
                let result = self.model.rename_preset(&id, &name);
                self.report(
                    ctx,
                    tr("이름을 바꾸지 못했습니다", "Couldn't rename"),
                    result,
                );
            }
            Outcome::Quit => self.quit(ctx),
            Outcome::OpenDeviceSelector => {
                let result = self.backend.open_apo_device_selector();
                self.report(
                    ctx,
                    tr(
                        "장치 선택 도구를 열지 못했습니다",
                        "Couldn't open the device selector",
                    ),
                    result,
                );
            }
            Outcome::OpenApoWebsite => {
                let result = self.backend.open_apo_website();
                self.report(
                    ctx,
                    tr("브라우저를 열지 못했습니다", "Couldn't open the browser"),
                    result,
                );
            }
            Outcome::OpenSoundSettings => self.open_sound_settings(ctx),
        }
    }

    fn quit(&mut self, ctx: &Context) {
        self.closing = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn open_sound_settings(&mut self, ctx: &Context) {
        let result = self.backend.open_sound_settings();
        self.report(
            ctx,
            tr(
                "소리 설정을 열지 못했습니다",
                "Couldn't open the sound settings",
            ),
            result,
        );
    }
}

impl App {
    /// Runs one frame.
    fn show(&mut self, ctx: &Context) {
        let hidden = self.backend.is_hidden();
        self.visible = !hidden && ctx.input(|i| i.viewport().minimized) != Some(true);
        self.poll_tray(ctx);
        self.poll_audio(ctx, hidden);
        self.handle_close(ctx);
        self.follow_output(ctx);
        self.follow_games(ctx);
        self.update_mixer(ctx);
        self.update_recordings(ctx);
        self.update_check();
        self.update_measuring(ctx);
        if !self.visible {
            // Messages wait until someone can see them.
            let until = ctx.input(|i| i.time) + TOAST_SECONDS;
            if let Some(toast) = &mut self.toast {
                toast.until = toast.until.max(until);
            }
        }
        if hidden {
            self.comparing = false;
        } else {
            self.draw(ctx);
        }
        self.leave_page();
        self.settle(ctx);
        self.sync_audio(ctx);
        self.update_tray(ctx);
    }

    fn draw(&mut self, ctx: &Context) {
        self.watch_animations(ctx);
        clicks::begin(ctx);
        self.shortcuts(ctx);
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(path) = dropped {
            self.import(ctx, &path);
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(theme::CANVAS))
            .show(ctx, |ui| self.show_page(ui));
        self.show_dialog(ctx);
        self.show_toast(ctx);
        motion::fade(ctx, Order::Foreground);
    }

    /// Nothing moves when the user has turned that off in Windows.
    fn watch_animations(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if now < self.animations_at {
            return;
        }
        self.animations_at = now + ANIMATIONS_INTERVAL;
        let is_still = !self.backend.has_animations();
        if is_still != motion::is_still(ctx) {
            motion::set_still(ctx, is_still);
            ctx.all_styles_mut(|style| theme::animate(style, !is_still));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.show(ctx);
        self.hide_in = match self.hide_in {
            Some(0) => {
                self.backend.hide();
                None
            }
            Some(frames) => {
                ctx.request_repaint();
                Some(frames - 1)
            }
            None => None,
        };
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            self.glass.iter().for_each(|glass| glass.destroy(gl));
        }
        self.restore_volumes();
        // The window is gone, there is nobody left to tell about a failure.
        let _ = self.model.save_session();
        // Equalizer APO keeps the last setup, so it has to be the final one.
        self.comparing = false;
        self.measuring = None;
        self.check = Check::Idle;
        let wanted = self.wanted();
        if self.applied.as_ref().is_some_and(|a| *a != wanted) {
            let _ = self.apply(wanted);
        }
    }
}
