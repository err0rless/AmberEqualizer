//! The logo, bars of an equalizer made of amber glass. The build script paints it too, for
//! the icon of the program file.

/// Name of the app wherever Windows shows it.
pub const NAME: &str = "AmberEQ";

type Color = [f32; 3];
type Point = [f32; 2];

/// Middle, top and bottom of the bars, relative to the size.
const BARS: [(f32, f32, f32); 3] = [(0.27, 0.36, 0.78), (0.5, 0.19, 0.70), (0.73, 0.43, 0.83)];
/// Below this size there is no room for reflexes, only for sharp edges.
const DETAILED: usize = 40;

const AMBER: [Color; 2] = [rgb(0xffc67e), rgb(0xdc7430)];
const GROUND: [Color; 2] = [rgb(0x383330), rgb(0x171412)];
const WHITE: Color = [1.0; 3];

/// The logo as rows of RGBA pixels.
pub fn paint(size: usize) -> Vec<u8> {
    let logo = Logo::new(size);
    // Points per pixel and direction, for smooth edges.
    let fine = if size > 100 { 4 } else { 8 };
    let at = |pixel: usize, part: usize| {
        (pixel as f32 + (part as f32 + 0.5) / fine as f32) / size as f32
    };
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let points = (0..fine * fine).map(|i| [at(x, i % fine), at(y, i / fine)]);
            let (mut sum, mut count) = ([0.0; 3], 0);
            for color in points.filter_map(|point| logo.color(point)) {
                // Light adds up in squares.
                sum = [0, 1, 2].map(|i| sum[i] + color[i] * color[i]);
                count += 1;
            }
            let share = |sum: f32| (sum / count.max(1) as f32).sqrt();
            rgba.extend(sum.map(|sum| (share(sum) * 255.0).round() as u8));
            rgba.push((count * 255 / (fine * fine)) as u8);
        }
    }
    rgba
}

struct Logo {
    bars: [Bar; 3],
    is_detailed: bool,
    /// Width of the bright edge.
    rim: f32,
}

impl Logo {
    fn new(size: usize) -> Self {
        let is_detailed = size >= DETAILED;
        let pixels = size as f32;
        let bars = if is_detailed {
            BARS.map(|(x, top, bottom)| Bar::new([x - 0.083, top], [x + 0.083, bottom], 1.0))
        } else {
            // On whole pixels, or nothing would be left of the gaps.
            let width = (pixels * 0.17).round().max(2.0);
            let gap = (pixels * 0.075).round().max(1.0);
            let first = ((pixels - width * 3.0 - gap * 2.0) / 2.0).floor();
            let snap = |y: f32| (y * pixels).round() / pixels;
            [0, 1, 2].map(|i| {
                let left = first + i as f32 * (width + gap);
                let (_, top, bottom) = BARS[i];
                let from = [left / pixels, snap(top)];
                Bar::new(from, [(left + width) / pixels, snap(bottom)], 0.8)
            })
        };
        Self {
            bars,
            is_detailed,
            rim: (0.9 / pixels).max(0.02),
        }
    }

    fn color(&self, at: Point) -> Option<Color> {
        let (outside, normal) = tile(at);
        if outside > 0.0 {
            return None;
        }
        for bar in &self.bars {
            let (outside, normal) = bar.edge(at);
            if outside < 0.0 {
                return Some(self.glass(bar, at, outside, normal));
            }
        }
        let edge = (1.0 + outside / self.rim).clamp(0.0, 1.0);
        let lit = facing(normal);
        let light = 0.5 * lit.max(0.0) + 0.2 * (-lit).max(0.0) + 0.05;
        Some(mix(self.ground(at), WHITE, edge * edge * light))
    }

    /// The tile with the shadows of the bars, and the light that has gone through them.
    fn ground(&self, at: Point) -> Color {
        let [x, y] = at;
        let color = mix(GROUND[0], GROUND[1], y * 0.9 + x * 0.2);
        let corner = smooth(0.75, 0.0, (x - 0.15).hypot(y + 0.05));
        let mut color = mix(color, rgb(0x6a574a), 0.45 * corner);
        if self.is_detailed {
            for bar in &self.bars {
                let (outside, _) = bar.edge([x - 0.008, y - 0.035]);
                color = mix(color, rgb(0x080605), 0.55 * smooth(0.06, -0.03, outside));
                let (outside, _) = bar.edge([x - 0.02, y - 0.075]);
                let light = 0.24 * smooth(0.12, -0.06, outside);
                color = [0, 1, 2].map(|i| (color[i] + AMBER[1][i] * light).min(1.0));
            }
        }
        color
    }

    fn glass(&self, bar: &Bar, at: Point, outside: f32, normal: Point) -> Color {
        let amber = mix(AMBER[0], AMBER[1], bar.down(at));
        if !self.is_detailed {
            return amber;
        }
        // From the middle of the bar to its edge, where the glass bends the light most.
        let t = (1.0 + outside / bar.radius).clamp(0.0, 1.0);
        let bend = 0.2 * t.powi(4);
        let behind = self.ground([at[0] - normal[0] * bend, at[1] - normal[1] * bend]);
        let color = mix(behind, mix(amber, rgb(0x7a3512), 0.12), 0.9);
        // Light from above gathers inside at the lower end.
        let lit = facing(normal);
        let inside = smooth(0.25, 0.85, t) * smooth(1.0, 0.9, t);
        let color = mix(color, rgb(0xffd49a), 0.75 * inside * (-lit).max(0.0));
        let color = mix(color, rgb(0x8a3d14), 0.35 * inside * lit.max(0.0));
        let light = 0.95 * lit.max(0.0).powf(0.8) + 0.55 * (-lit - 0.35).max(0.0) + 0.1;
        mix(color, rgb(0xfff3e0), smooth(0.8, 0.97, t) * light)
    }
}

/// An upright bar with round ends.
struct Bar {
    center: Point,
    half: Point,
    radius: f32,
}

impl Bar {
    /// `roundness` is 1 for half circles at the ends.
    fn new(from: Point, to: Point, roundness: f32) -> Self {
        let half = [0, 1].map(|i| (to[i] - from[i]) / 2.0);
        Self {
            center: [0, 1].map(|i| (from[i] + to[i]) / 2.0),
            half,
            radius: half[0] * roundness,
        }
    }

    /// How far a point is outside, and the direction to there.
    fn edge(&self, at: Point) -> (f32, Point) {
        let from_center = [0, 1].map(|i| at[i] - self.center[i]);
        let over = [0, 1].map(|i| from_center[i].abs() - self.half[i] + self.radius);
        let [x, y] = over.map(|over| over.max(0.0));
        let length = x.hypot(y);
        let direction = if length > 1e-6 {
            [x / length, y / length]
        } else if over[0] > over[1] {
            [1.0, 0.0]
        } else {
            [0.0, 1.0]
        };
        let outside = length + over[0].max(over[1]).min(0.0) - self.radius;
        let normal = [0, 1].map(|i| direction[i] * from_center[i].signum());
        (outside, normal)
    }

    /// From 0 at the top to 1 at the bottom.
    fn down(&self, at: Point) -> f32 {
        (at[1] - self.center[1]) / self.half[1] / 2.0 + 0.5
    }
}

/// The edge of the tile, whose sides run into the corners without a break.
fn tile(at: Point) -> (f32, Point) {
    const POWER: f32 = 4.6;
    let from_center = at.map(|at| at - 0.5);
    let sum: f32 = from_center.iter().map(|x| x.abs().powf(POWER)).sum();
    let reach = sum.powf(1.0 / POWER).max(1e-6);
    let slope = from_center.map(|x| (x.abs() / reach).powf(POWER - 1.0) * x.signum());
    let steepness = slope[0].hypot(slope[1]).max(1e-6);
    let outside = (reach - 0.485) / steepness.max(0.5);
    (outside, slope.map(|slope| slope / steepness))
}

/// How much a surface faces the light, which comes from above and a little from the left.
fn facing([x, y]: Point) -> f32 {
    -(x * 0.55 + y * 0.83)
}

fn mix(from: Color, to: Color, share: f32) -> Color {
    let share = share.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * share)
}

/// Goes from 0 to 1 between two places, which may be in any order.
fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

const fn rgb(hex: u32) -> Color {
    let [_, r, g, b] = hex.to_be_bytes();
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_has_three_bars_on_a_round_tile() {
        for size in [16, 20, 24, 32, 40, 64, 256] {
            let rgba = paint(size);
            assert_eq!(rgba.len(), size * size * 4);
            assert_eq!(rgba[3], 0, "{size}: the corner is not free");
            // All bars cross this row.
            let row = &rgba[size * 4 * (size * 55 / 100)..][..size * 4];
            let is_amber = |pixel: &[u8]| pixel[0] > 160 && pixel[0] > pixel[2] + 60;
            let amber: Vec<bool> = row.chunks_exact(4).map(is_amber).collect();
            let starts = amber.windows(2).filter(|pair| !pair[0] && pair[1]).count();
            assert_eq!(starts, 3, "{size}");
        }
    }
}
