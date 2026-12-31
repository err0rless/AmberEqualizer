//! What moves comes to rest soon, and is in nobody's way until then.

use eframe::egui::{Color32, ScrollArea, Sense, Shape, epaint::Primitive};

use super::*;
use crate::ui::widgets::endless;

/// A system on which everything works and nothing can be heard.
fn quiet(name: &str, setup: impl FnOnce(&mut DemoBackend)) -> Ui {
    Ui::with(name, |b| {
        let devices = b.devices.iter_mut().chain(&mut b.microphones);
        devices.for_each(|d| d.has_apo = true);
        {
            let mut log = b.log.borrow_mut();
            log.quiet = true;
            log.mixer.channels.iter_mut().for_each(|c| c.peak = 0.0);
        }
        setup(b);
    })
}

/// How long the program sleeps after the last frame.
fn pause(ui: &Ui) -> Duration {
    ui.harness.output().viewport_output[&ViewportId::ROOT].repaint_delay
}

/// Waits until nothing moves.
fn settle(ui: &mut Ui, what: &str) {
    let mut frames = 0;
    while pause(ui) < Duration::from_millis(80) {
        assert!(frames < 90, "{what}: it still moves after 1.5 seconds");
        ui.harness.step();
        frames += 1;
    }
}

/// Clicks without waiting for anything.
fn tap(ui: &mut Ui, at: Pos2) {
    ui.event(Event::PointerMoved(at));
    ui.button(at, true);
    ui.button(at, false);
}

const TABS: [&str; 5] = ["음량", "마이크", "게임", "설정", "소리"];

/// The tab, as opposed to the title of the page.
fn tab(ui: &Ui, name: &str) -> Pos2 {
    let scale = ui.harness.ctx.pixels_per_point();
    let nodes = ui.harness.get_all_by_label(name);
    let lowest = nodes.map(|n| (n.rect() / scale).center());
    lowest.max_by(|a, b| a.y.total_cmp(&b.y)).unwrap()
}

/// Everything that was painted in the last frame.
fn painted(ui: &Ui) -> Vec<(Pos2, Color32)> {
    let shapes = ui.harness.output().shapes.clone();
    let parts = ui.harness.ctx.tessellate(shapes, 1.0).into_iter();
    parts
        .flat_map(|part| match part.primitive {
            Primitive::Mesh(mesh) => mesh.vertices,
            Primitive::Callback(_) => Vec::new(),
        })
        .map(|vertex| (vertex.pos, vertex.color))
        .collect()
}

#[test]
fn a_fast_screen_does_not_mean_more_frames() {
    let mut ui = Ui::new("frames");
    ui.harness.run_steps(120);
    // What egui sleeps, after it has taken off the length of a frame.
    let pause = pause(&ui);
    assert!(pause >= Duration::from_millis(15), "{pause:?}");
}

#[test]
fn everything_comes_to_rest() {
    let mut ui = quiet("rest", |_| {});
    settle(&mut ui, "the start");
    for name in TABS {
        let at = tab(&ui, name);
        tap(&mut ui, at);
        assert_eq!(pause(&ui), Duration::ZERO, "{name} appears without moving");
        settle(&mut ui, name);
    }
    let at = tab(&ui, "설정");
    tap(&mut ui, at);
    settle(&mut ui, "the settings");
    let at = ui.center("파동 로고");
    tap(&mut ui, at);
    settle(&mut ui, "a logo");
    let at = tab(&ui, "소리");
    tap(&mut ui, at);
    settle(&mut ui, "the way back");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.harness.step();
    settle(&mut ui, "another size");

    let at = ui.preset("발소리 강조");
    tap(&mut ui, at);
    settle(&mut ui, "a preset");
    let at = ui.node_of(1);
    ui.drag(at, vec2(0.0, 40.0));
    settle(&mut ui, "a node");
    ui.wheel(at, 1.0);
    settle(&mut ui, "the wheel");
    let at = ui.node(300.0, 0.0);
    secondary_click(&mut ui, at);
    settle(&mut ui, "a menu");
    ui.key(Modifiers::NONE, Key::Escape);
    settle(&mut ui, "the end of a menu");
    let at = ui.preset("원래 소리");
    tap(&mut ui, at);
    assert!(ui.app().toast.is_some());
    settle(&mut ui, "a message");
    ui.harness.run_steps(60 * 8);
    assert!(ui.app().toast.is_none());
    settle(&mut ui, "the end of a message");
    let at = ui.center("이퀄라이저");
    tap(&mut ui, at);
    settle(&mut ui, "a switch");
    ui.log.borrow_mut().key_status.is_muted = true;
    ui.harness.step();
    settle(&mut ui, "an alarm");
    let at = ui.center("마이크 음소거 해제");
    tap(&mut ui, at);
    settle(&mut ui, "the end of an alarm");
    ui.key(Modifiers::COMMAND, Key::S);
    ui.app().open(Dialog::Credits);
    settle(&mut ui, "a dialog");
    ui.key(Modifiers::NONE, Key::Escape);
    settle(&mut ui, "the end of a dialog");
}

#[test]
fn without_animations_everything_is_there_at_once() {
    let mut ui = quiet("still", |b| b.log.borrow_mut().still = true);
    let check = |ui: &mut Ui, what: &str| {
        ui.harness.step();
        let first = painted(ui);
        // egui paints twice after every input, and once more if a page needs a scroll bar.
        ui.harness.run_steps(2);
        assert!(pause(ui) > Duration::ZERO, "{what} asks for more frames");
        ui.harness.run_steps(12);
        assert!(painted(ui) == first, "{what} moves");
    };
    for name in TABS {
        let at = tab(&ui, name);
        tap(&mut ui, at);
        check(&mut ui, name);
    }
    let at = ui.preset("발소리 강조");
    tap(&mut ui, at);
    check(&mut ui, "a preset");
    ui.app().open(Dialog::Credits);
    // A dialog is laid out before it is shown.
    ui.harness.run_steps(2);
    check(&mut ui, "a dialog");
    ui.key(Modifiers::NONE, Key::Escape);
    check(&mut ui, "the end of a dialog");
}

#[test]
fn the_wish_for_no_animations_is_followed_while_running() {
    let mut ui = quiet("still-later", |_| {});
    let is_still = |ui: &Ui| crate::ui::motion::is_still(&ui.harness.ctx);
    assert!(!is_still(&ui));
    ui.log.borrow_mut().still = true;
    ui.harness.run_steps(60 * 4);
    assert!(is_still(&ui));
    assert_eq!(ui.harness.ctx.style().animation_time, 0.0);
    ui.log.borrow_mut().still = false;
    ui.harness.run_steps(60 * 4);
    assert!(!is_still(&ui));
    assert!(ui.harness.ctx.style().animation_time > 0.0);
}

#[test]
fn a_page_can_be_used_before_it_has_arrived() {
    let mut ui = Ui::new("early").tall();
    ui.click("설정");
    let at = ui.center("오픈 소스 정보");
    ui.click("소리");
    let settings = tab(&ui, "설정");
    tap(&mut ui, settings);
    tap(&mut ui, at);
    assert!(matches!(ui.app().dialog, Some(Dialog::Credits)));
}

#[test]
fn what_fades_away_is_in_nobodys_way() {
    let mut ui = Ui::new("ghost").tall();
    ui.click("설정");
    let below = ui.center("오픈 소스 정보");
    tap(&mut ui, below);
    ui.run();
    ui.harness.key_press(Key::Escape);
    ui.harness.step();
    assert!(ui.app().dialog.is_none());
    // It can still be seen, but neither read aloud nor clicked.
    assert!(ui.harness.query_by_label("DPDFNet · 소음 제거").is_none());
    tap(&mut ui, below);
    assert!(matches!(ui.app().dialog, Some(Dialog::Credits)));

    // The same goes for the page before.
    ui.key(Modifiers::NONE, Key::Escape);
    let games = tab(&ui, "게임");
    tap(&mut ui, games);
    ui.harness.step();
    assert!(ui.harness.query_by_label("오픈 소스 정보").is_none());
}

#[test]
fn a_menu_shrinks_back_however_it_is_closed() {
    const ITEM: &str = "음성 채팅";
    type Way<'a> = (&'a str, &'a dyn Fn(&mut Ui));
    let mut ui = quiet("way-back", |_| {});
    ui.app().page = Page::Games;
    settle(&mut ui, "the page");
    let other = ui.center("오버워치 프리셋");
    let name = "배틀그라운드 프리셋";
    let button = ui.center(name);
    let ways: [Way; 5] = [
        ("its button", &|ui| tap(ui, button)),
        ("the keyboard", &|ui| {
            ui.harness.get_by_label(name).focus();
            ui.harness.step();
            ui.harness.key_press(Key::Space);
        }),
        ("Escape", &|ui| ui.harness.key_press(Key::Escape)),
        ("a click next to it", &|ui| tap(ui, pos2(20.0, 400.0))),
        ("another menu", &|ui| tap(ui, other)),
    ];
    for (what, close) in ways {
        tap(&mut ui, button);
        settle(&mut ui, "a menu");
        let row = ui.center(ITEM);
        let is_there = |place: Rect| place.distance_to_pos(row) < 50.0;
        let is_painted = |ui: &Ui| ui.places(ITEM).into_iter().any(is_there);
        let is_open = |ui: &Ui| {
            let scale = ui.harness.ctx.pixels_per_point();
            let mut items = ui.harness.query_all_by_label(ITEM);
            items.any(|item| is_there(item.rect() / scale))
        };
        assert!(is_painted(&ui) && is_open(&ui));
        close(&mut ui);
        ui.harness.step();
        assert!(!is_open(&ui), "{what} leaves it open");
        assert!(is_painted(&ui), "{what} takes it away at once");
        ui.key(Modifiers::NONE, Key::Escape);
        settle(&mut ui, what);
        assert!(ui.places(ITEM).is_empty(), "{what} leaves something");
    }
}

#[test]
fn a_dialog_turns_around_where_it_is() {
    let mut ui = quiet("turn", |_| {}).tall();
    ui.app().page = Page::Settings;
    ui.harness.step();
    settle(&mut ui, "the page");
    let row = ui.center("오픈 소스 정보");
    let place = |ui: &Ui| {
        let places = ui.places("DPDFNet · 소음 제거");
        places.first().map(Rect::center)
    };
    tap(&mut ui, row);
    while place(&ui).is_none() {
        ui.harness.step();
    }
    let start = place(&ui).unwrap();
    settle(&mut ui, "a dialog");
    let whole = place(&ui).unwrap().distance(start);
    // How far it has come, from 0 to 1.
    let way = |ui: &Ui| place(ui).map(|place| place.distance(start) / whole);
    ui.key(Modifiers::NONE, Key::Escape);
    settle(&mut ui, "its end");
    assert_eq!(way(&ui), None);

    tap(&mut ui, row);
    while way(&ui).is_none_or(|way| way < 0.4) {
        ui.harness.step();
    }
    let mut last = way(&ui).unwrap();
    assert!(last < 0.6, "{last}");
    ui.harness.key_press(Key::Escape);
    for _ in 0..4 {
        ui.harness.step();
        let now = way(&ui).unwrap();
        // It does not lose its speed at once.
        assert!(now < last + 0.12, "from {last} to {now}");
        last = now;
    }
    assert!(last < 0.2, "{last}");
}

#[test]
fn a_menu_that_is_opened_again_does_not_start_over() {
    let mut ui = quiet("again", |_| {});
    ui.app().page = Page::Games;
    settle(&mut ui, "the page");
    let button = ui.center("배틀그라운드 프리셋");
    let height = |ui: &Ui| ui.places("음성 채팅").first().map(|place| place.top());
    tap(&mut ui, button);
    while height(&ui).is_none() {
        ui.harness.step();
    }
    let start = height(&ui).unwrap();
    settle(&mut ui, "a menu");
    let end = height(&ui).unwrap();

    tap(&mut ui, button);
    tap(&mut ui, button);
    for _ in 0..30 {
        let way = (height(&ui).unwrap() - start) / (end - start);
        assert!(way > 0.15, "{way}");
        ui.harness.step();
    }
    settle(&mut ui, "a menu that is opened again");
    assert_eq!(height(&ui), Some(end));
}

#[test]
fn a_node_can_be_dragged_while_the_curve_is_on_its_way() {
    let mut ui = Ui::new("early-drag");
    let rock = ui.preset("록");
    tap(&mut ui, rock);
    let before = ui.gains()[2];
    let node = ui.node_of(2);
    let target = {
        let band = ui.app().model.session.profile.bands[2];
        ui.node(band.freq, before + 4.0)
    };
    ui.event(Event::PointerMoved(node));
    ui.button(node, true);
    ui.event(Event::PointerMoved(node.lerp(target, 0.5)));
    ui.event(Event::PointerMoved(target));
    ui.button(target, false);
    let after = ui.gains()[2];
    assert!((after - before - 4.0).abs() < 0.2, "{before} {after}");
}

#[test]
fn a_message_can_be_answered_at_once() {
    let mut ui = Ui::new("early-undo");
    let at = ui.center("250 Hz 주변만");
    ui.drag(at, vec2(0.0, -40.0));
    let edited = ui.gains();
    ui.click("록");
    let undo = ui.center("실행 취소");
    ui.click("실행 취소");
    assert_eq!(ui.gains(), edited);

    let rock = ui.preset("록");
    tap(&mut ui, rock);
    ui.harness.step();
    tap(&mut ui, undo);
    assert_eq!(ui.gains(), edited);
}

#[test]
fn a_node_turns_into_glass_as_soon_as_it_is_pressed() {
    let mut ui = quiet("press", |_| {});
    let at = ui.node_of(3);
    let is_glass = |ui: &Ui| {
        let mut shapes = ui.harness.output().shapes.iter();
        shapes.any(|clipped| match &clipped.shape {
            Shape::Rect(lens) => {
                lens.rect.size() == vec2(36.0, 36.0) && lens.rect.center().distance(at) < 0.1
            }
            _ => false,
        })
    };
    ui.event(Event::PointerMoved(at));
    settle(&mut ui, "the pointer is there");
    assert!(!is_glass(&ui));
    // It has not moved yet, and does not have to.
    ui.button(at, true);
    ui.harness.run_steps(3);
    assert!(is_glass(&ui));
    ui.button(at, false);
    settle(&mut ui, "it was let go");
    assert!(!is_glass(&ui));
}

#[test]
fn the_list_shows_what_was_chosen_but_not_after_a_click() {
    let mut ui = Ui::new("list");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.run();
    // The edge of the list cuts it off, so it could scroll.
    let at = ui.preset("베이스 부스트");
    tap(&mut ui, at);
    ui.run();
    assert_eq!(selected(&mut ui), "factory.bass");
    assert_eq!(ui.preset("베이스 부스트"), at);
    // It makes room for it once the pointer has gone.
    let graph = ui.center("주파수 응답 그래프");
    ui.event(Event::PointerMoved(graph));
    ui.run();
    ui.run();
    assert!(ui.preset("베이스 부스트").y < at.y - 20.0);

    // A game, the tray or an undo may choose any of them.
    let last = ui.app().model.library().iter().last().unwrap();
    let (id, name) = (last.id.clone(), last.name.clone());
    let end = ui.rect("소리").top();
    assert!(ui.preset(&name).y > end);
    ui.app().model.select_preset(&id);
    ui.run();
    ui.run();
    assert!(ui.preset(&name).y < end - 30.0);
}

#[test]
fn a_list_that_goes_on_ends_with_a_faint_row() {
    // The edge may cut the last row anywhere.
    for (height, rows) in (0..19)
        .map(|i| (150.0 + 2.0 * i as f32, 20))
        .chain([(200.0, 5)])
    {
        let mut harness = Harness::builder().build_ui(move |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            endless(ui, ScrollArea::vertical().max_height(height), |ui| {
                for _ in 0..rows {
                    let (rect, _) = ui.allocate_exact_size(vec2(80.0, 38.0), Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
                }
            });
        });
        // With how far each row goes beyond the end of the list.
        let opacity = |harness: &mut Harness| -> Vec<(f32, u8)> {
            harness.run_steps(40);
            let margin = harness.ctx.style().visuals.clip_rect_margin;
            let shapes = harness.output().shapes.iter();
            let rows = shapes.filter_map(|clipped| match &clipped.shape {
                Shape::Rect(row) if row.rect.width() == 80.0 => {
                    let end = clipped.clip_rect.bottom() - margin;
                    Some((row.rect.bottom() - end, row.fill.a()))
                }
                _ => None,
            });
            rows.collect()
        };
        let found = opacity(&mut harness);
        let is_faint = |(_, a): &&(f32, u8)| (36..230).contains(a);
        let faint = found.iter().filter(is_faint).count();
        assert_eq!(faint > 0, rows > 5, "{height}: {found:?}");
        assert!(found.iter().filter(|(_, a)| *a > 250).count() >= 2);

        // What can be clicked is clear.
        harness.hover_at(pos2(40.0, 60.0));
        for (beyond, a) in opacity(&mut harness) {
            assert!(beyond > 0.0 || a > 250, "{height}: {beyond} {a}");
        }
    }
}

#[test]
fn the_keyboard_reaches_what_the_bar_covers() {
    let mut ui = microphone_page("covered");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.run();
    let name = "음량 자동 맞춤 사용";
    let bar = ui.rect("소리");
    assert!(ui.rect(name).bottom() > bar.top());
    ui.harness.get_by_label(name).focus();
    ui.run();
    ui.run();
    assert!(ui.rect(name).bottom() < bar.top());
    ui.key(Modifiers::NONE, Key::Space);
    assert!(ui.app().model.session.microphone.voice.leveling);
}

#[test]
fn a_long_menu_stays_at_its_button() {
    let mut ui = Ui::new("long-menu");
    ui.harness.set_size(vec2(980.0, 640.0));
    ui.app().page = Page::Games;
    ui.run();
    for (i, name) in ["오버워치 프리셋", "배틀그라운드 프리셋"]
        .iter()
        .enumerate()
    {
        let button = ui.rect(name);
        ui.click(name);
        let item = ui.rect("음성 채팅");
        assert!(item.left() >= button.left() && item.right() <= button.right());
        assert!(!item.intersects(button));

        // The last one is only a scroll away.
        ui.wheel(item.center(), -30.0);
        let last = ui.app().model.library().iter().last().unwrap();
        let (id, preset) = (last.id.clone(), last.name.clone());
        ui.click(&preset);
        assert_eq!(ui.app().model.session.games.list[i].preset, id);
        ui.run();
    }
}

#[test]
fn both_switches_are_on_every_page() {
    let mut ui = microphone_page("switches");
    for name in TABS {
        let at = tab(&ui, name);
        tap(&mut ui, at);
        ui.run();
        let is_on = |ui: &mut Ui| {
            let session = &ui.app().model.session;
            [session.enabled, session.microphone.enabled]
        };
        let [sound, microphone] = is_on(&mut ui);
        ui.click("이퀄라이저");
        ui.click("마이크 소음 제거");
        assert_eq!(is_on(&mut ui), [!sound, !microphone], "{name}");
    }
}

#[test]
fn the_source_of_a_preset_is_never_cut_off() {
    let mut ui = Ui::new("source");
    ui.harness.set_size(vec2(980.0, 640.0));
    let presets = ui.app().model.library().iter();
    let presets: Vec<_> = presets
        .map(|p| (p.id.clone(), p.description.clone()))
        .collect();
    assert!(presets.iter().any(|(_, text)| text.contains("Fone FPS")));
    for (id, description) in presets {
        ui.app().model.select_preset(&id);
        // Takes room as well.
        ui.app().model.session.profile.preamp_db = -11.0;
        ui.harness.run_steps(2);
        let shapes = &ui.harness.output().shapes;
        let is_whole = shapes.iter().any(|clipped| match &clipped.shape {
            Shape::Text(text) => {
                let place = text.galley.rect.translate(text.pos.to_vec2());
                text.galley.text() == description
                    && !text.galley.elided
                    && clipped.clip_rect.contains_rect(place)
            }
            _ => false,
        });
        assert!(is_whole, "{description}");
    }
}

#[test]
fn the_curve_never_strikes_out_a_number() {
    let mut ui = quiet("numbers", |b| b.log.borrow_mut().still = true);
    ui.app().model.select_preset("factory.rock");
    let step = 0.3;
    for gain in (0..=50).map(|i| i as f32 * step) {
        ui.app().model.session.profile.bands[0].gain_db = gain;
        ui.harness.run_steps(2);
        let shapes = || ui.harness.output().shapes.iter().map(|s| &s.shape);
        let curve = shapes().find_map(|shape| match shape {
            Shape::Path(path) if path.stroke.width == 2.4 => Some(&path.points),
            _ => None,
        });
        let curve = curve.expect("the curve");
        for number in ["0", "+6", "+12"] {
            let place = shapes().find_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == number => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                _ => None,
            });
            // The digits are lower than their line of text.
            let place = place.expect(number).shrink2(vec2(0.0, 3.0));
            let is_free = curve.iter().all(|at| !place.contains(*at));
            assert!(is_free, "{number} with {gain} dB");
        }
    }
}
