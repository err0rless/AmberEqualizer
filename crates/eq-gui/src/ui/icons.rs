//! Icons, drawn on a grid of 16 units.

use std::f32::consts::TAU;

use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Plus,
    Dots,
    Undo,
    Redo,
    /// Back to the saved state.
    Revert,
    Trash,
    Import,
    /// A speaker.
    Output,
    Muted,
    Warning,
    Check,
    Close,
    Mic,
    MicMuted,
    Play,
    Stop,
    /// Goes on somewhere else.
    Forward,
    /// Opens a list to choose from.
    Choose,
    /// Three slider bars.
    Equalizer,
    Game,
    Gear,
    /// Headphones with a curve between them.
    Correction,
}

/// Draws on a grid.
struct Pen<'a> {
    painter: &'a Painter,
    center: Pos2,
    /// Points per unit.
    scale: f32,
    stroke: Stroke,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.center + vec2(x - 8.0, y - 8.0) * self.scale
    }

    fn line(&self, points: &[(f32, f32)]) {
        let points = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.painter.add(Shape::line(points, self.stroke));
    }

    /// Part of a circle, in degrees clockwise from the right.
    fn arc(&self, (x, y): (f32, f32), radius: f32, from: f32, to: f32) {
        let steps = ((to - from).abs() / 12.0).ceil().max(2.0) as usize;
        let points: Vec<(f32, f32)> = (0..=steps)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
                (x + radius * a.cos(), y + radius * a.sin())
            })
            .collect();
        self.line(&points);
    }

    fn dot(&self, x: f32, y: f32, radius: f32) {
        let radius = radius * self.scale;
        self.painter
            .circle_filled(self.at(x, y), radius, self.stroke.color);
    }

    fn filled(&self, points: &[(f32, f32)]) {
        let points = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.painter.add(Shape::convex_polygon(
            points,
            self.stroke.color,
            Stroke::NONE,
        ));
    }

    fn block(&self, rect: [f32; 4], radius: f32) {
        let [left, top, right, bottom] = rect;
        self.painter.rect_filled(
            Rect::from_min_max(self.at(left, top), self.at(right, bottom)),
            CornerRadius::from(radius * self.scale),
            self.stroke.color,
        );
    }

    fn speaker(&self) {
        self.block([1.8, 5.7, 5.6, 10.3], 1.0);
        self.filled(&[(4.6, 6.2), (8.4, 2.9), (8.4, 13.1), (4.6, 9.8)]);
    }
}

/// Draws an icon in the middle of `rect` with the usual size of 16 points.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    paint_sized_icon(painter, rect.center(), 16.0, icon, color);
}

pub fn paint_sized_icon(painter: &Painter, center: Pos2, size: f32, icon: Icon, color: Color32) {
    let scale = size / 16.0;
    let pen = Pen {
        painter,
        center,
        scale,
        // Larger ones do not need lines that are as much thicker.
        stroke: Stroke::new(1.5 * scale.sqrt(), color),
    };
    match icon {
        Icon::Plus => {
            pen.line(&[(8.0, 2.8), (8.0, 13.2)]);
            pen.line(&[(2.8, 8.0), (13.2, 8.0)]);
        }
        Icon::Dots => {
            for x in [3.4, 8.0, 12.6] {
                pen.dot(x, 8.0, 1.35);
            }
        }
        Icon::Undo | Icon::Redo => {
            let is_redo = icon == Icon::Redo;
            let flip = |x: f32| if is_redo { 16.0 - x } else { x };
            let arc: Vec<(f32, f32)> = (0..=14)
                .map(|i| {
                    let a = (-90.0 + 180.0 * i as f32 / 14.0).to_radians();
                    (flip(9.2 + 3.9 * a.cos()), 8.9 + 3.9 * a.sin())
                })
                .collect();
            pen.line(&[(flip(2.9), 5.0), (flip(9.2), 5.0)]);
            pen.line(&arc);
            pen.line(&[(flip(9.2), 12.8), (flip(5.6), 12.8)]);
            pen.line(&[(flip(5.9), 2.0), (flip(2.9), 5.0), (flip(5.9), 8.0)]);
        }
        Icon::Revert => {
            pen.arc((8.0, 8.4), 5.1, -150.0, 150.0);
            pen.line(&[(3.2, 2.6), (3.5, 6.1), (7.0, 5.8)]);
        }
        Icon::Trash => {
            pen.line(&[(2.8, 4.4), (13.2, 4.4)]);
            pen.line(&[(6.1, 4.4), (6.1, 2.4), (9.9, 2.4), (9.9, 4.4)]);
            pen.line(&[(4.2, 4.4), (4.9, 13.6), (11.1, 13.6), (11.8, 4.4)]);
        }
        Icon::Import => {
            pen.line(&[(8.0, 2.2), (8.0, 10.0)]);
            pen.line(&[(4.9, 7.1), (8.0, 10.2), (11.1, 7.1)]);
            pen.line(&[(2.8, 10.6), (2.8, 13.6), (13.2, 13.6), (13.2, 10.6)]);
        }
        Icon::Output => {
            pen.speaker();
            pen.arc((8.0, 8.0), 3.6, -42.0, 42.0);
            pen.arc((8.0, 8.0), 6.6, -42.0, 42.0);
        }
        Icon::Muted => {
            pen.speaker();
            pen.line(&[(10.8, 5.8), (15.0, 10.2)]);
            pen.line(&[(15.0, 5.8), (10.8, 10.2)]);
        }
        Icon::Warning => {
            pen.line(&[
                (8.0, 2.2),
                (14.4, 13.2),
                (1.6, 13.2),
                (8.0, 2.2),
                (8.4, 2.9),
            ]);
            pen.line(&[(8.0, 6.3), (8.0, 9.6)]);
            pen.dot(8.0, 11.4, 0.9);
        }
        Icon::Check => pen.line(&[(3.0, 8.4), (6.5, 11.9), (13.0, 4.4)]),
        Icon::Close => {
            pen.line(&[(3.8, 3.8), (12.2, 12.2)]);
            pen.line(&[(12.2, 3.8), (3.8, 12.2)]);
        }
        Icon::Mic | Icon::MicMuted => {
            if icon == Icon::Mic {
                pen.block([5.3, 1.4, 10.7, 9.8], 2.7);
            } else {
                // The upper right and the lower left half, with a free strip for the line.
                pen.filled(&[
                    (6.9, 1.9),
                    (8.0, 1.4),
                    (10.0, 2.2),
                    (10.7, 4.1),
                    (10.7, 6.9),
                ]);
                pen.filled(&[(5.3, 5.1), (9.3, 9.4), (8.0, 9.8), (6.0, 9.0), (5.3, 7.1)]);
                pen.line(&[(2.6, 1.6), (13.6, 13.4)]);
            }
            pen.arc((8.0, 7.1), 4.9, 0.0, 180.0);
            pen.line(&[(8.0, 12.0), (8.0, 14.5)]);
            pen.line(&[(5.6, 14.5), (10.4, 14.5)]);
        }
        Icon::Play => pen.filled(&[(4.6, 2.6), (13.4, 8.0), (4.6, 13.4)]),
        Icon::Stop => pen.block([3.6, 3.6, 12.4, 12.4], 2.0),
        Icon::Forward => pen.line(&[(6.0, 3.4), (10.6, 8.0), (6.0, 12.6)]),
        Icon::Choose => {
            pen.line(&[(5.0, 6.2), (8.0, 3.2), (11.0, 6.2)]);
            pen.line(&[(5.0, 9.8), (8.0, 12.8), (11.0, 9.8)]);
        }
        Icon::Equalizer => {
            for (x, knob) in [(3.2, 10.0), (8.0, 5.2), (12.8, 9.0)] {
                pen.line(&[(x, 1.8), (x, 14.2)]);
                pen.dot(x, knob, 2.1);
            }
        }
        Icon::Game => {
            let body = [
                (4.6, 3.8),
                (11.4, 3.8),
                (13.6, 5.2),
                (15.0, 11.0),
                (14.2, 12.8),
                (12.6, 12.8),
                (10.6, 10.4),
                (5.4, 10.4),
                (3.4, 12.8),
                (1.8, 12.8),
                (1.0, 11.0),
                (2.4, 5.2),
                (4.6, 3.8),
                (5.2, 3.8),
            ];
            pen.line(&body);
            pen.line(&[(5.4, 5.8), (5.4, 8.6)]);
            pen.line(&[(4.0, 7.2), (6.8, 7.2)]);
            pen.dot(10.2, 8.0, 0.95);
            pen.dot(11.8, 6.4, 0.95);
        }
        Icon::Correction => {
            pen.arc((8.0, 7.6), 6.4, 180.0, 360.0);
            for x in [1.6, 14.4] {
                pen.line(&[(x, 7.4), (x, 9.4)]);
            }
            pen.block([0.6, 8.2, 3.6, 13.6], 1.3);
            pen.block([12.4, 8.2, 15.4, 13.6], 1.3);
            let wave = (0..=16).map(|i| {
                let t = i as f32 / 16.0;
                (5.2 + 5.6 * t, 10.4 - 2.0 * (t * TAU).sin())
            });
            pen.line(&wave.collect::<Vec<_>>());
        }
        Icon::Gear => {
            const TEETH: usize = 8;
            let points: Vec<(f32, f32)> = (0..=TEETH * 4 + 1)
                .map(|i| {
                    let is_outside = matches!(i % 4, 1 | 2);
                    let shift = [0.0, 0.3, 0.7, 1.0][i % 4] * 0.5 + 0.25;
                    let a = ((i / 4) as f32 + shift) / TEETH as f32 * TAU;
                    let radius = if is_outside { 6.7 } else { 5.1 };
                    (8.0 + radius * a.cos(), 8.0 + radius * a.sin())
                })
                .collect();
            pen.line(&points);
            painter.circle_stroke(center, 2.1 * scale, pen.stroke);
        }
    }
}
