//! The icon in the notification area and the window of its menu. That window paints on
//! its own, also while the main one is hidden.

use std::sync::Mutex;

use eframe::egui::{ColorImage, Id, ViewportBuilder, ViewportId};

use super::*;
use crate::backend::{MENU_TITLE, TrayCommand, Waker};
use crate::lock;
use crate::ui::presets;
use crate::ui::tray::{self, Group, Menu, View};

/// Until everything has its place.
const HIDDEN_FRAMES: u32 = 3;
/// After that many frames without a window there will be none.
const TRIES: u32 = 20;
const LOGO_SIZE: usize = 96;

pub(super) struct TrayMenu {
    /// Where the user has clicked, in pixels of the screen.
    at: [i32; 2],
    size: egui::Vec2,
    stage: Stage,
    shared: Arc<Mutex<Shared>>,
}

enum Stage {
    /// With the number of tries so far.
    Waiting(u32),
    /// The window has its place and paints, but cannot be seen yet.
    Placed,
    Open,
}

/// What both windows use.
struct Shared {
    menu: Menu,
    logo: TextureHandle,
    /// What lies behind the window.
    behind: TextureHandle,
    id: Id,
    frames: u32,
    had_focus: bool,
    picked: Vec<TrayCommand>,
    is_done: bool,
}

/// The window of the menu.
pub fn menu_window() -> ViewportId {
    ViewportId::from_hash_of("tray menu")
}

impl App {
    pub(super) fn poll_tray(&mut self, ctx: &Context) {
        let mut commands = Vec::new();
        if let Some(tray) = &self.tray {
            let mut shared = lock(&tray.shared);
            commands.append(&mut shared.picked);
            let is_done = shared.is_done;
            drop(shared);
            if is_done {
                self.tray = None;
            }
        }
        while let Some(command) = self.backend.tray_command() {
            commands.push(command);
        }
        for command in commands {
            match command {
                TrayCommand::Menu(at) => self.open_tray_menu(ctx, at),
                TrayCommand::Open => self.backend.reveal(),
                TrayCommand::Equalizer => self.model.session.enabled ^= true,
                TrayCommand::Microphone => self.model.session.microphone.enabled ^= true,
                TrayCommand::Mute => self.toggle_mute(),
                TrayCommand::Preset(id) => self.preset_action(ctx, Action::Select(id)),
                TrayCommand::Quit => self.ask_to_quit(ctx),
                TrayCommand::EndNow => self.quit(ctx),
            }
        }
    }

    pub(super) fn update_tray(&mut self, ctx: &Context) {
        self.backend.set_logo(self.model.session.logo);
        let mut title = format!("{} · {}", crate::logo::NAME, self.sound_name());
        let is_muted = self.keys.status.is_muted;
        if is_muted {
            title += tr(" · 마이크 음소거됨", " · Microphone muted");
        }
        self.backend.set_tray(&title, is_muted);
        self.show_tray_menu(ctx);
    }

    /// What can be heard right now.
    fn sound_name(&self) -> &str {
        if !self.model.session.enabled {
            return tr("이퀄라이저 꺼짐", "Equalizer off");
        }
        let unnamed = tr("저장하지 않은 설정", "Unsaved settings");
        self.model.preset().map_or(unnamed, |preset| &preset.name)
    }

    fn tray_menu(&self) -> Menu {
        let session = &self.model.session;
        let groups = self.model.preset_groups().into_iter();
        let groups = groups.map(|(category, group)| Group {
            title: presets::title(category),
            presets: group
                .into_iter()
                .map(|preset| (preset.id.clone(), preset.name.clone()))
                .collect(),
        });
        Menu {
            state: self.sound_name().into(),
            equalizer: session.enabled,
            microphone: session.microphone.enabled,
            is_muted: self.keys.status.is_muted,
            preset: session.preset_id.clone(),
            groups: groups.filter(|group| !group.presets.is_empty()).collect(),
        }
    }

    fn open_tray_menu(&mut self, ctx: &Context, at: [i32; 2]) {
        let menu = self.tray_menu();
        let logo = self.model.session.logo.paint(LOGO_SIZE);
        let logo = ColorImage::from_rgba_unmultiplied([LOGO_SIZE; 2], &logo);
        let nothing = ColorImage::filled([1, 1], theme::CANVAS);
        self.tray = Some(TrayMenu {
            at,
            size: menu.size(),
            stage: Stage::Waiting(0),
            shared: Arc::new(Mutex::new(Shared {
                menu,
                logo: ctx.load_texture("tray menu", logo, TextureOptions::LINEAR),
                behind: ctx.load_texture("behind the menu", nothing, TextureOptions::LINEAR),
                id: Id::new(("tray menu", ctx.cumulative_frame_nr())),
                frames: 0,
                had_focus: false,
                picked: Vec::new(),
                is_done: false,
            })),
        });
    }

    fn show_tray_menu(&mut self, ctx: &Context) {
        if self.tray.is_none() {
            return;
        }
        let menu = self.tray_menu();
        let wake = self.backend.waker();
        let Some(tray) = &mut self.tray else {
            return;
        };
        let id = menu_window();
        let mut shared = lock(&tray.shared);
        if shared.menu != menu {
            shared.menu = menu;
            ctx.request_repaint_of(id);
        }
        let is_painted = shared.frames >= HIDDEN_FRAMES;
        drop(shared);
        match tray.stage {
            Stage::Waiting(tries) => {
                let behind = self.backend.place_menu(tray.at, tray.size, tray::EDGE);
                if let Some(behind) = behind {
                    let options = TextureOptions::LINEAR;
                    lock(&tray.shared).behind.set(behind, options);
                    tray.stage = Stage::Placed;
                } else if tries < TRIES {
                    // The window is made at the end of this frame.
                    tray.stage = Stage::Waiting(tries + 1);
                    wake();
                } else {
                    self.tray = None;
                    return;
                }
            }
            Stage::Placed if is_painted => {
                self.backend.show_menu();
                tray.stage = Stage::Open;
            }
            Stage::Placed | Stage::Open => {}
        }
        let builder = ViewportBuilder::default()
            .with_title(MENU_TITLE)
            .with_inner_size(tray.size + egui::Vec2::splat(2.0 * tray::EDGE.width))
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            // The backend shows it at the right place.
            .with_visible(false);
        let shared = tray.shared.clone();
        ctx.show_viewport_deferred(id, builder, move |ctx, _| draw(ctx, &shared, &wake));
    }
}

/// Paints the window of the menu.
fn draw(ctx: &Context, shared: &Mutex<Shared>, wake: &Waker) {
    let mut shared = lock(shared);
    let is_new = shared.frames < HIDDEN_FRAMES;
    let Shared {
        menu,
        logo,
        behind,
        id,
        ..
    } = &mut *shared;
    let view = View {
        id: *id,
        logo,
        behind,
        is_new,
    };
    let place = tray::place(ctx, menu);
    let picked = tray::show(ctx, menu, &view);
    shared.frames = shared.frames.saturating_add(1);
    if shared.frames <= HIDDEN_FRAMES {
        ctx.request_repaint();
    }
    let (has_focus, is_closed) = ctx.input(|i| {
        let is_closed = i.viewport().close_requested() || i.key_pressed(Key::Escape);
        // Next to the menu one can see what lies behind.
        let pressed = i.pointer.interact_pos().filter(|_| i.pointer.any_pressed());
        let is_closed = is_closed || pressed.is_some_and(|at| !place.contains(at));
        (i.focused, is_closed)
    });
    let is_left = shared.had_focus && !has_focus;
    shared.had_focus |= has_focus;
    let is_last = matches!(picked, Some(TrayCommand::Open | TrayCommand::Quit));
    let is_done = is_closed || is_left || is_last;
    let has_news = picked.is_some() || is_done || shared.frames == HIDDEN_FRAMES;
    shared.picked.extend(picked);
    shared.is_done |= is_done;
    drop(shared);
    if has_news {
        wake();
    }
}
