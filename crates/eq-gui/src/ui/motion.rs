//! Springs that move things and come to rest.
//!
//! A new target takes over the current speed, so nothing has to wait until a movement
//! is over. Only what is painted moves: buttons can be clicked at the place where they
//! end up from the first frame on.

use std::f32::consts::TAU;
use std::ops::Range;

use eframe::egui::{
    Context, Id, LayerId, Order, Pos2, Rect, Shape, Ui, Vec2, emath::TSTransform,
    epaint::ClippedShape, layers::ShapeIdx, lerp, pos2, vec2,
};

use super::glass::{self, Look};

/// How something moves.
#[derive(Clone, Copy)]
pub struct Spring {
    /// Seconds until it is about there.
    response: f32,
    /// 1 stops without going too far, less swings.
    damping: f32,
}

impl Spring {
    /// Pages and curves.
    pub const SMOOTH: Self = Self::new(0.36, 1.0);
    /// Selections and rows.
    pub const SNAPPY: Self = Self::new(0.30, 0.84);
    /// Dialogs, messages and knobs that are let go.
    pub const LIVELY: Self = Self::new(0.36, 0.76);
    /// Answers to the pointer.
    pub const QUICK: Self = Self::new(0.16, 1.0);

    const fn new(response: f32, damping: f32) -> Self {
        Self { response, damping }
    }

    /// What becomes of place and speed after that time.
    fn after(self, seconds: f32) -> Step {
        let pace = TAU / self.response;
        let fade = (-self.damping * pace * seconds).exp();
        if self.damping >= 1.0 {
            let way = pace * seconds;
            return Step {
                place: [fade * (1.0 + way), fade * seconds],
                speed: [-fade * pace * way, fade * (1.0 - way)],
            };
        }
        let swing = pace * (1.0 - self.damping * self.damping).sqrt();
        let (sin, cos) = (swing * seconds).sin_cos();
        let drag = self.damping * pace / swing;
        Step {
            place: [fade * (cos + drag * sin), fade * sin / swing],
            speed: [-fade * pace * pace / swing * sin, fade * (cos - drag * sin)],
        }
    }

    /// The movement during this frame.
    pub fn step(self, ctx: &Context) -> Step {
        // Not a jump after a frame that took long.
        self.after(ctx.input(|i| i.stable_dt).clamp(0.001, 0.05))
    }
}

/// The movement of a spring during a frame, the same for everything that hangs on it.
#[derive(Clone, Copy)]
pub struct Step {
    /// Shares of the old place and speed.
    place: [f32; 2],
    speed: [f32; 2],
}

/// Something on a spring that pulls it to zero.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Bob {
    pub place: f32,
    speed: f32,
}

impl Bob {
    pub fn at(place: f32) -> Self {
        Self { place, speed: 0.0 }
    }

    pub fn follow(&mut self, step: Step) {
        let Self { place, speed } = *self;
        self.place = step.place[0] * place + step.place[1] * speed;
        self.speed = step.speed[0] * place + step.speed[1] * speed;
    }

    /// Nobody would see the rest of the way, which has no end. `least` is the smallest
    /// visible distance.
    pub fn is_at_rest(&self, least: f32) -> bool {
        self.place.abs() < least && self.speed.abs() < 12.0 * least
    }
}

#[derive(Clone, Copy, Default)]
struct Still(bool);

/// Whether the user does not want to see any movement.
pub fn set_still(ctx: &Context, is_still: bool) {
    ctx.data_mut(|data| data.insert_temp(Id::NULL, Still(is_still)));
}

pub fn is_still(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<Still>(Id::NULL).unwrap_or_default().0)
}

#[derive(Clone, Copy)]
struct Hanging {
    bob: Bob,
    target: f32,
    frame: u64,
}

/// Follows `target`. Starts there when nobody asked for it in the last frame.
pub fn follow(ctx: &Context, id: Id, target: f32, spring: Spring) -> f32 {
    follow_from(ctx, id, target, target, spring)
}

/// Like [`follow`], but starts somewhere else.
pub fn follow_from(ctx: &Context, id: Id, start: f32, target: f32, spring: Spring) -> f32 {
    pull(ctx, id, (start, target), false, spring)
}

/// Like [`follow`], but stays right at the target while the user holds it.
pub fn glide(ctx: &Context, id: Id, target: f32, is_held: bool, spring: Spring) -> f32 {
    pull(ctx, id, (target, target), is_held, spring)
}

fn pull(ctx: &Context, id: Id, (start, target): (f32, f32), is_held: bool, spring: Spring) -> f32 {
    let frame = ctx.cumulative_frame_nr();
    let known: Option<Hanging> = ctx.data(|data| data.get_temp(id));
    let mut hanging = known.filter(|h| h.frame + 1 >= frame).unwrap_or(Hanging {
        bob: Bob::at(start - target),
        target,
        frame,
    });
    if hanging.target != target {
        if !is_held {
            hanging.bob.place += hanging.target - target;
        }
        hanging.target = target;
    }
    if hanging.frame != frame {
        hanging.frame = frame;
        hanging.bob.follow(spring.step(ctx));
    }
    // A share of one, or points.
    let least = if target.abs().max(start.abs()) > 2.0 {
        0.1
    } else {
        0.003
    };
    if is_still(ctx) || hanging.bob.is_at_rest(least) {
        hanging.bob = Bob::default();
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|data| data.insert_temp(id, hanging));
    target + hanging.bob.place
}

/// From 0 to 1 for a state that is off or on.
pub fn on(ctx: &Context, id: Id, is_on: bool, spring: Spring) -> f32 {
    follow(ctx, id, is_on as u8 as f32, spring)
}

/// From 0 to 1 when something appears.
pub fn appear(ctx: &Context, id: Id, spring: Spring) -> f32 {
    follow_from(ctx, id, 0.0, 1.0, spring)
}

/// How far something is away from the place that it has jumped to.
pub fn lag(ctx: &Context, id: Id, place: f32, spring: Spring) -> f32 {
    follow(ctx, id, place, spring) - place
}

/// Where a selection is on its way between two places. The edge in front runs ahead, so
/// it stretches like a drop.
pub fn slide(ctx: &Context, id: Id, target: Rect) -> Rect {
    const AHEAD: Spring = Spring::new(0.24, 0.86);
    const BEHIND: Spring = Spring::new(0.34, 0.86);
    let last: Rect = ctx.data(|data| data.get_temp(id)).unwrap_or(target);
    ctx.data_mut(|data| data.insert_temp(id, target));
    let ahead = id.with("ahead");
    let mut direction: Vec2 = ctx.data(|data| data.get_temp(ahead)).unwrap_or_default();
    if last != target {
        direction = target.center() - last.center();
        ctx.data_mut(|data| data.insert_temp(ahead, direction));
    }
    let edge = |name: &str, place: f32, is_ahead: bool| {
        let spring = if is_ahead { AHEAD } else { BEHIND };
        follow(ctx, id.with(name), place, spring)
    };
    Rect::from_min_max(
        pos2(
            edge("left", target.left(), direction.x < 0.0),
            edge("top", target.top(), direction.y < 0.0),
        ),
        pos2(
            edge("right", target.right(), direction.x > 0.0),
            edge("bottom", target.bottom(), direction.y > 0.0),
        ),
    )
}

/// Scales around a point.
pub fn scaling(center: Pos2, scale: f32) -> TSTransform {
    TSTransform::from_translation(center.to_vec2())
        * TSTransform::from_scaling(scale)
        * TSTransform::from_translation(-center.to_vec2())
}

/// Paints the contents somewhere else. The layout does not notice.
pub fn moved<R>(ui: &mut Ui, way: TSTransform, add: impl FnOnce(&mut Ui) -> R) -> R {
    if way == TSTransform::IDENTITY {
        return add(ui);
    }
    let (ctx, layer) = (ui.ctx().clone(), ui.layer_id());
    let start = ctx.graphics_mut(|graphics| graphics.entry(layer).next_idx());
    let result = add(ui);
    ctx.graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        list.transform_range(start, list.next_idx(), way);
    });
    result
}

/// Paints the contents a little larger or smaller.
pub fn scaled<R>(ui: &mut Ui, center: Pos2, scale: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let way = if (scale - 1.0).abs() < 1e-4 {
        TSTransform::IDENTITY
    } else {
        scaling(center, scale)
    };
    moved(ui, way, add)
}

/// Something that grows out of another place, or shrinks back into it.
#[derive(Clone, Copy)]
struct Morph {
    from: Rect,
    to: Rect,
    /// 0 to 1, or a little more.
    t: f32,
}

impl Morph {
    fn rect(&self) -> Rect {
        let at = |from: Pos2, to: Pos2| from + (to - from) * self.t;
        Rect::from_min_max(
            at(self.from.min, self.to.min),
            at(self.from.max, self.to.max),
        )
    }

    /// Letters keep their shape on the way.
    fn content(&self) -> TSTransform {
        let scale = lerp(0.8..=1.0, self.t.min(1.0));
        let way = self.rect().center() - self.to.center();
        TSTransform::from_translation(way) * scaling(self.to.center(), scale)
    }
}

/// Of the contents on their way.
fn clarity(t: f32) -> f32 {
    ((t - 0.3) / 0.5).clamp(0.0, 1.0)
}

/// Of the panel, which is there before its contents.
fn cover(t: f32) -> f32 {
    (t * 3.0).clamp(0.0, 1.0)
}

/// Where something starts that comes from nowhere.
fn beginning(to: Rect) -> Rect {
    Rect::from_center_size(to.center(), to.size() * 0.9)
}

/// A panel of glass around its contents. It grows out of `from`, and flows into another
/// size when the contents change.
pub fn emerge<R>(
    ui: &mut Ui,
    id: Id,
    from: Option<Rect>,
    look: Look,
    add: impl FnOnce(&mut Ui) -> R,
) -> (R, Rect) {
    let ctx = ui.ctx().clone();
    let is_sizing = ui.is_sizing_pass();
    let t = if is_sizing {
        1.0
    } else {
        appear(&ctx, id, Spring::LIVELY)
    };
    glass::capture(ui.painter());
    let slot = ui.painter().add(Shape::Noop);
    let clarity = clarity(t);
    let inner = ui.scope(|ui| {
        ui.multiply_opacity(clarity);
        add(ui)
    });
    let to = inner.response.rect;
    if !is_sizing {
        let size = vec2(
            follow(&ctx, id.with("width"), to.width(), Spring::SNAPPY),
            follow(&ctx, id.with("height"), to.height(), Spring::SNAPPY),
        );
        let is_flowing = size != to.size();
        let morph = Morph {
            from: from.unwrap_or_else(|| beginning(to)),
            to: Rect::from_center_size(to.center(), size),
            t,
        };
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(cover(t));
        glass::fill(&painter, slot, morph.rect(), look);
        if t != 1.0 || is_flowing {
            let (rect, content) = (morph.rect(), morph.content());
            ctx.graphics_mut(|graphics| {
                let list = graphics.entry(ui.layer_id());
                let (start, end) = (ShapeIdx(slot.0 + 1), list.next_idx());
                list.transform_range(start, end, content);
                for i in start.0..end.0 {
                    list.mutate_shape(ShapeIdx(i), |shape| {
                        shape.clip_rect = shape.clip_rect.intersect(rect);
                    });
                }
            });
        }
    }
    (inner.inner, to)
}

/// What a part of the UI looks like, without anything that can be clicked.
#[derive(Clone)]
pub struct Picture {
    parts: Vec<Part>,
    layer: LayerId,
}

#[derive(Clone)]
enum Part {
    Shape(ClippedShape),
    Glass(Rect, Look),
}

impl Picture {
    /// Of these shapes, which the current frame has painted on a layer.
    pub fn of(ctx: &Context, layer: LayerId, shapes: Range<usize>) -> Self {
        let panels = glass::painted(ctx, layer);
        let parts = ctx.graphics(|graphics| {
            let all = graphics.get(layer)?.all_entries().enumerate();
            let parts = all.take(shapes.end).skip(shapes.start);
            let parts = parts.filter_map(|(i, clipped)| {
                if let Some(panel) = panels.iter().find(|p| p.index.0 == i) {
                    return Some(Part::Glass(panel.rect, panel.look));
                }
                let is_empty = matches!(clipped.shape, Shape::Noop | Shape::Callback(_));
                (!is_empty).then(|| Part::Shape(clipped.clone()))
            });
            Some(parts.collect())
        });
        Self {
            parts: parts.unwrap_or_default(),
            layer: match layer.order {
                Order::Background => layer,
                order => LayerId::new(order, Id::new("ghosts")),
            },
        }
    }
}

/// Something that has gone and fades.
#[derive(Clone)]
struct Ghost {
    picture: Picture,
    /// Where it was, and what it shrinks into.
    places: Option<[Rect; 2]>,
    left: Bob,
    frame: u64,
}

#[derive(Clone, Default)]
struct Ghosts(Vec<Ghost>);

/// Lets something fade away. It shrinks from the first of the places into the second.
pub fn leave(ctx: &Context, picture: Picture, places: Option<[Rect; 2]>) {
    if is_still(ctx) {
        return;
    }
    let ghost = Ghost {
        picture,
        places,
        left: Bob::at(1.0),
        frame: ctx.cumulative_frame_nr(),
    };
    ctx.data_mut(|data| {
        let ghosts: &mut Ghosts = data.get_temp_mut_or_default(Id::NULL);
        ghosts.0.push(ghost);
    });
    ctx.request_repaint();
}

/// The places for [`leave`] when it goes to where it has come from.
pub fn way_back(from: Option<Rect>, to: Rect) -> Option<[Rect; 2]> {
    Some([to, from.unwrap_or_else(|| beginning(to))])
}

/// Paints everything that is fading on this level. Returns whether there was something.
pub fn fade(ctx: &Context, order: Order) -> bool {
    let ghosts: Option<Ghosts> = ctx.data(|data| data.get_temp(Id::NULL));
    let Some(mut ghosts) = ghosts.filter(|g| !g.0.is_empty()) else {
        return false;
    };
    let frame = ctx.cumulative_frame_nr();
    let step = Spring::QUICK.step(ctx);
    let mut has_painted = false;
    for ghost in &mut ghosts.0 {
        if ghost.picture.layer.order != order {
            continue;
        }
        if ghost.frame + 1 < frame {
            // Nobody looked for a while.
            ghost.left = Bob::default();
        } else if ghost.frame != frame {
            // In the frame in which it goes it is still there.
            ghost.frame = frame;
            ghost.left.follow(step);
            ghost.paint(ctx);
            has_painted = true;
        }
    }
    ghosts.0.retain(|g| !g.left.is_at_rest(0.02));
    if !ghosts.0.is_empty() {
        ctx.request_repaint();
    }
    ctx.data_mut(|data| data.insert_temp(Id::NULL, ghosts));
    has_painted
}

impl Ghost {
    fn paint(&self, ctx: &Context) {
        let t = self.left.place.clamp(0.0, 1.0);
        let morph = self.places.map(|[to, from]| Morph { from, to, t });
        let painter = ctx.layer_painter(self.picture.layer);
        let (mut panel, mut content) = (painter.clone(), painter.clone());
        panel.set_opacity(if morph.is_some() { cover(t) } else { t });
        content.set_opacity(if morph.is_some() { clarity(t) } else { t });
        let mut has_glass = false;
        for part in &self.picture.parts {
            match part {
                Part::Glass(rect, look) => {
                    if !std::mem::replace(&mut has_glass, true) {
                        glass::capture(&painter);
                    }
                    let rect = morph.map_or(*rect, |morph| morph.rect());
                    glass::panel(&panel, rect, *look);
                }
                Part::Shape(clipped) => {
                    let mut shape = clipped.clone();
                    if let Some(morph) = morph {
                        shape.transform(morph.content());
                        shape.clip_rect = shape.clip_rect.intersect(morph.rect());
                    }
                    content.with_clip_rect(shape.clip_rect).add(shape.shape);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Spring; 4] = [
        Spring::SMOOTH,
        Spring::SNAPPY,
        Spring::LIVELY,
        Spring::QUICK,
    ];

    /// Seconds until a spring is at rest, and how far it went beyond the target.
    fn travel(spring: Spring, frame: f32) -> (f32, f32) {
        let mut bob = Bob::at(1.0);
        let mut beyond = 0.0f32;
        for i in 0..10_000 {
            if bob.is_at_rest(0.003) {
                return (i as f32 * frame, beyond);
            }
            bob.follow(spring.after(frame));
            beyond = beyond.max(-bob.place);
        }
        panic!("it never comes to rest");
    }

    #[test]
    fn every_spring_comes_to_rest_soon() {
        for spring in ALL {
            let (seconds, beyond) = travel(spring, 1.0 / 60.0);
            assert!(seconds < 0.7, "{seconds}");
            assert!(beyond < 0.05, "{beyond}");
        }
    }

    #[test]
    fn the_way_does_not_depend_on_the_frame_rate() {
        for spring in ALL {
            let at = |frames: usize| {
                let mut bob = Bob {
                    place: 1.0,
                    speed: 3.0,
                };
                for _ in 0..frames {
                    bob.follow(spring.after(0.1 / frames as f32));
                }
                bob.place
            };
            assert!((at(3) - at(48)).abs() < 1e-3);
        }
    }
}
