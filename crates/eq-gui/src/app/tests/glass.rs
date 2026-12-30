//! The shaders, on systems that can draw without a window.

use eframe::egui::{CentralPanel, Color32, Frame, Rgba};
use eframe::glow::{self, HasContext};

use super::pictures::{PAGES, launch};
use super::screen::Screen;
use super::*;
use crate::ui::glass::{self, Glass, Look};

const SIDE: f32 = 240.0;

/// The colour in the middle of a panel, and close to its upper edge.
fn panel_on(color: Color32, look: Look, has_shaders: bool) -> Option<[Color32; 2]> {
    let screen = Screen::new([SIDE as u32; 2])?;
    let mut harness = Harness::builder()
        .with_size([SIDE; 2])
        .renderer(screen.clone())
        .build(move |ctx| {
            let frame = Frame::NONE.fill(color);
            CentralPanel::default().frame(frame).show(ctx, |ui| {
                glass::capture(ui.painter());
                let rect = ui.max_rect().shrink(40.0);
                glass::panel(ui.painter(), rect, look);
            });
        });
    let glass = Glass::install(&harness.ctx, &screen.gl()).expect("shaders that work");
    if !has_shaders {
        glass.destroy(&screen.gl());
    }
    harness.run_steps(2);
    let pixels = screen.draw(&harness.ctx, harness.output());
    let at = |y: usize| {
        let i = (y * SIDE as usize + SIDE as usize / 2) * 4;
        Color32::from_rgb(pixels[i], pixels[i + 1], pixels[i + 2])
    };
    Some([at(120), at(50)])
}

/// As defined by the guidelines for accessible pages.
fn contrast(text: Color32, below: Color32) -> f32 {
    let light = |color: Color32| {
        let color = Rgba::from(color);
        0.2126 * color.r() + 0.7152 * color.g() + 0.0722 * color.b() + 0.05
    };
    light(text) / light(below)
}

const LOOKS: [Look; 4] = [Look::BAR, Look::PANEL, Look::SHEET, Look::MENU];

#[test]
fn text_stays_readable_on_glass() {
    for look in LOOKS {
        for behind in [Color32::WHITE, theme::ACCENT, theme::KNOB, theme::CANVAS] {
            let Some(colors) = panel_on(behind, look, true) else {
                return eprintln!("skipped, there is no EGL");
            };
            for color in colors {
                let found = contrast(theme::MUTED, color);
                assert!(found >= 4.5, "{found} on {color:?} before {behind:?}");
                assert!(contrast(theme::TEXT, color) >= 7.0);
            }
        }
    }
}

#[test]
fn glass_shows_what_is_behind_it() {
    let dark = panel_on(theme::CANVAS, Look::BAR, true);
    let bright = panel_on(theme::ACCENT, Look::BAR, true);
    let (Some([dark, _]), Some([bright, _])) = (dark, bright) else {
        return eprintln!("skipped, there is no EGL");
    };
    assert!(bright.r() > dark.r() + 12 && bright.r() > bright.b() + 12);
}

#[test]
fn panels_are_plain_without_shaders() {
    for look in LOOKS {
        let Some(colors) = panel_on(Color32::WHITE, look, false) else {
            return eprintln!("skipped, there is no EGL");
        };
        for color in colors {
            assert!(contrast(theme::MUTED, color) >= 4.5, "{color:?}");
        }
    }
}

#[test]
fn glass_leaves_opengl_as_it_was() {
    let Some((mut ui, screen)) = launch("glass", [980.0, 640.0], 1.0, "apo") else {
        return eprintln!("skipped, there is no EGL");
    };
    let gl = screen.gl();
    let draw = |ui: &mut Ui, what: &str| {
        ui.harness.step();
        let pixels = screen.draw(&ui.harness.ctx, ui.harness.output());
        // SAFETY: plain questions to the context of this thread.
        let (error, target, points) = unsafe {
            (
                gl.get_error(),
                gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING),
                gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING),
            )
        };
        assert_eq!((error, target, points), (glow::NO_ERROR, 0, 0), "{what}");
        // Between the glass and the corner of the window.
        Color32::from_rgb(pixels[0], pixels[1], pixels[2])
    };
    for (name, page) in PAGES {
        ui.app().page = page;
        for _ in 0..4 {
            assert_eq!(draw(&mut ui, name), theme::CANVAS, "{name}");
        }
    }
    ui.app().open(Dialog::Credits);
    for _ in 0..20 {
        draw(&mut ui, "a dialog");
    }
    ui.app().dialog = None;
    for _ in 0..20 {
        draw(&mut ui, "the end of a dialog");
    }

    // Afterwards nothing is left that could be painted.
    eframe::App::on_exit(ui.app(), Some(&gl));
    assert_eq!(draw(&mut ui, "the end"), theme::CANVAS);
}
