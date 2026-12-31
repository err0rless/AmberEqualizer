//! The shaders, on systems that can draw without a window.

use eframe::egui::{CentralPanel, Color32, Frame, Painter, Rect, Rgba, Stroke, vec2};
use eframe::glow::{self, HasContext};

use super::pictures::{PAGES, launch};
use super::screen::Screen;
use super::*;
use crate::ui::chrome;
use crate::ui::glass::{self, Glass, Look};

const SIDE: f32 = 240.0;

/// Paints on that colour. Returns the pixels in rows.
fn painted_on(
    color: Color32,
    has_shaders: bool,
    paint: impl Fn(&Painter, Rect) + 'static,
) -> Option<Vec<Color32>> {
    let screen = Screen::new([SIDE as u32; 2])?;
    let mut harness = Harness::builder()
        .with_size([SIDE; 2])
        .renderer(screen.clone())
        .build(move |ctx| {
            let frame = Frame::NONE.fill(color);
            CentralPanel::default().frame(frame).show(ctx, |ui| {
                paint(ui.painter(), ui.max_rect());
            });
        });
    let glass =
        Glass::install(&harness.ctx, ViewportId::ROOT, &screen.gl()).expect("shaders that work");
    if !has_shaders {
        glass.destroy(&screen.gl());
    }
    harness.run_steps(2);
    let pixels = screen.draw(&harness.ctx, harness.output());
    let pixels = pixels.chunks_exact(4);
    Some(
        pixels
            .map(|p| Color32::from_rgb(p[0], p[1], p[2]))
            .collect(),
    )
}

/// The colour in the middle of a panel, and close to its upper edge.
fn panel_on(color: Color32, look: Look, has_shaders: bool) -> Option<[Color32; 2]> {
    let pixels = painted_on(color, has_shaders, move |painter, window| {
        glass::capture(painter);
        glass::panel(painter, window.shrink(40.0), look);
    })?;
    let side = SIDE as usize;
    Some([120, 50].map(|y| pixels[y * side + side / 2]))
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
fn glass_is_back_after_the_window_was_minimized() {
    let Some(screen) = Screen::new([SIDE as u32; 2]) else {
        return eprintln!("skipped, there is no EGL");
    };
    let mut harness = Harness::builder()
        .with_size([SIDE; 2])
        .renderer(screen.clone())
        .build(|ctx| {
            CentralPanel::default().show(ctx, |ui| {
                glass::capture(ui.painter());
                glass::panel(ui.painter(), ui.max_rect().shrink(40.0), Look::PANEL);
            });
        });
    let glass = Glass::install(&harness.ctx, ViewportId::ROOT, &screen.gl()).unwrap();
    harness.run_steps(2);
    screen.draw_minimized(&harness.ctx, harness.output());
    screen.draw(&harness.ctx, harness.output());
    assert!(glass.works());
}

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
fn text_stays_readable_on_an_alarm() {
    for behind in [Color32::WHITE, theme::ACCENT, theme::CANVAS] {
        let pixels = painted_on(behind, true, |painter, window| {
            let place = window.shrink(40.0);
            glass::capture(painter);
            glass::panel(painter, place, Look::BAR);
            let red = theme::ALARM.gamma_multiply(chrome::ALARM_COVER);
            painter.rect_filled(place, Look::BAR.radius, red);
        });
        let Some(pixels) = pixels else {
            return eprintln!("skipped, there is no EGL");
        };
        let color = pixels[pixels.len() / 2 + SIDE as usize / 2];
        let found = contrast(theme::ON_ALARM, color);
        assert!(found >= 4.5, "{found} on {color:?} before {behind:?}");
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
fn a_lens_shows_everything_only_once() {
    for strength in [0.02, 0.2, 0.4, 0.6, 0.8, 1.0] {
        let pixels = painted_on(theme::CANVAS, true, move |painter, window| {
            let middle = window.center();
            let line = Stroke::new(1.0, Color32::WHITE);
            painter.vline(middle.x + 20.5, window.y_range(), line);
            let place = Rect::from_center_size(middle, vec2(100.0, 80.0));
            glass::lens(painter, place, 40.0, strength);
        });
        let Some(pixels) = pixels else {
            return eprintln!("skipped, there is no EGL");
        };
        // From the middle to where the edge of the lens begins to shine.
        let side = SIDE as usize;
        let row = &pixels[side * side / 2 + side / 2..][..46];
        let is_bright: Vec<bool> = row.iter().map(|color| color.g() > 70).collect();
        let lines = is_bright.windows(2).filter(|pair| !pair[0] && pair[1]);
        assert_eq!(lines.count(), 1, "with a strength of {strength}: {row:?}");
        let place = is_bright.iter().position(|is_bright| *is_bright).unwrap();
        assert_eq!(place > 20, strength > 0.3, "it moves with the strength");
    }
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
