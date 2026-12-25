//! The overlay in a headless egui context, driven by pointer and key events like a user.

use super::geom::{VIEW_ASPECT, ViewBox, fit_box};
use super::tools::{Tool, ToolbarAction, WIDTHS, button_id, palette};
use super::*;
use crate::app::keybinds::{self, KeyContext};
use eframe::egui::{Modifiers, PointerButton, RawInput, Vec2, pos2};
use std::time::Instant;
use svr_core::types::Visibility;

struct Harness {
    ctx: egui::Context,
    overlay: Overlay,
    keys: Keymap,
    screen: Vec2,
    modifiers: Modifiers,
    time: f64,
    /// The replay frame the overlay is shown on.
    at_frame: svr_core::Frame,
}

impl Harness {
    fn new() -> Self {
        let mut overlay = Overlay::new(Id::unique("overlay-test"));
        overlay.set_draw_mode(true);
        let mut h = Self {
            ctx: egui::Context::default(),
            overlay,
            keys: Keymap::defaults(),
            screen: vec2(1280.0, 800.0),
            modifiers: Modifiers::NONE,
            time: 0.0,
            at_frame: 0,
        };
        h.frame(Vec::new());
        h
    }

    /// The box drawings are relative to (the whole screen is the viewport here).
    fn view(&self) -> ViewBox {
        ViewBox(fit_box(Rect::from_min_size(Pos2::ZERO, self.screen), VIEW_ASPECT))
    }

    fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        events.insert(0, Event::ModifiersChanged(self.modifiers));
        let mut raw = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen)),
            events,
            ..Default::default()
        };
        let kctx = KeyContext {
            viewer: true,
            draw_mode: self.overlay.draw_mode(),
        };
        let commands = keybinds::take_commands(&self.ctx, &self.keys, kctx, &mut raw);
        for c in commands {
            if c == CommandId::ToggleDrawMode {
                let on = !self.overlay.draw_mode();
                self.overlay.set_draw_mode(on);
            } else {
                self.overlay.command(c);
            }
        }
        let view = self.view().0;
        let mut out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let scene = layers::Scene::still(self.at_frame);
                    self.overlay.show(ui, view, &self.keys, &scene)
                });
        });
        out.textures_delta.clear();
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Press at the first point, move through the rest (one move per frame), release.
    fn drag(&mut self, points: &[Pos2]) {
        let (first, last) = (points[0], points[points.len() - 1]);
        self.frame(vec![Event::PointerMoved(first)]);
        self.frame(vec![Self::button(first, true)]);
        for &p in &points[1..] {
            self.frame(vec![Event::PointerMoved(p)]);
        }
        self.frame(vec![Self::button(last, false)]);
        self.time += 1.0; // no double clicks between drags
        self.frame(Vec::new());
    }

    fn click(&mut self, p: Pos2) {
        self.drag(&[p]);
    }

    fn click_button(&mut self, action: ToolbarAction) {
        let id = button_id(self.overlay.id(), action);
        let r = self
            .ctx
            .read_response(id)
            .unwrap_or_else(|| panic!("no {action:?} button"));
        self.click(r.rect.center());
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    fn text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    /// A point at a fraction of the view box.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.view().to_screen(NPoint { x, y })
    }
}

fn line(from: Pos2, to: Pos2, n: usize) -> Vec<Pos2> {
    (0..=n).map(|i| from.lerp(to, i as f32 / n as f32)).collect()
}

fn near(a: NPoint, b: NPoint) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
}

#[test]
fn a_pen_stroke_is_smoothed_and_stored_relative_to_the_view() {
    let mut h = Harness::new();
    let zigzag: Vec<_> = (0..60)
        .map(|i| h.at(0.2 + i as f32 * 0.005, 0.5 + if i % 2 == 0 { 0.0 } else { 0.004 }))
        .collect();
    h.drag(&zigzag);
    let [Shape::Pen { points, stroke }] = &h.overlay.shapes()[..] else {
        panic!("{:?}", h.overlay.shapes())
    };
    assert!(near(points[0], NPoint { x: 0.2, y: 0.5 }), "{:?}", points[0]);
    assert!(
        points
            .iter()
            .all(|p| (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y))
    );
    // Jitter smoothed away: much flatter than the 0.004 zigzag.
    let ys: Vec<_> = points[2..points.len() - 2].iter().map(|p| p.y).collect();
    let spread = ys.iter().cloned().fold(f32::MIN, f32::max) - ys.iter().cloned().fold(f32::MAX, f32::min);
    assert!(spread < 0.003, "spread {spread}");
    assert_eq!(stroke.width, WIDTHS[tools::DEFAULT_WIDTH].stroke);
    assert_eq!(paint::color32(stroke.color), palette()[tools::DEFAULT_COLOR].1);

    // Several pointer moves in one frame (a fast tablet) all count.
    let pts = line(h.at(0.1, 0.1), h.at(0.3, 0.3), 20);
    h.frame(vec![Event::PointerMoved(pts[0])]);
    h.frame(vec![Harness::button(pts[0], true)]);
    h.frame(pts[1..].iter().map(|&p| Event::PointerMoved(p)).collect());
    h.frame(vec![Harness::button(pts[20], false)]);
    let Shape::Pen { points, .. } = &h.overlay.shapes()[1] else {
        panic!()
    };
    assert!(near(*points.last().unwrap(), NPoint { x: 0.3, y: 0.3 }));
}

#[test]
fn a_click_with_the_pen_is_a_dot() {
    let mut h = Harness::new();
    h.click(h.at(0.5, 0.5));
    let [Shape::Pen { points, .. }] = &h.overlay.shapes()[..] else {
        panic!()
    };
    assert_eq!(points.len(), 1);
}

#[test]
fn every_shape_tool_makes_its_shape() {
    let mut h = Harness::new();
    let (a, b) = (h.at(0.2, 0.2), h.at(0.4, 0.3));
    for (key, tool) in [
        (Key::Num2, Tool::Arrow),
        (Key::Num3, Tool::Line),
        (Key::Num4, Tool::Rectangle),
        (Key::Num5, Tool::Ellipse),
    ] {
        h.key(key, Modifiers::NONE);
        assert_eq!(h.overlay.tool(), tool);
        h.drag(&line(a, b, 5));
    }
    let s = h.overlay.shapes();
    let (na, nb) = (NPoint { x: 0.2, y: 0.2 }, NPoint { x: 0.4, y: 0.3 });
    assert!(matches!(&s[0], Shape::Arrow { from, to, .. } if near(*from, na) && near(*to, nb)));
    assert!(matches!(&s[1], Shape::Line { from, to, .. } if near(*from, na) && near(*to, nb)));
    assert!(matches!(&s[2], Shape::Rect { min, max, .. } if near(*min, na) && near(*max, nb)));
    assert!(matches!(&s[3], Shape::Ellipse { min, max, .. } if near(*min, na) && near(*max, nb)));

    // Dragged from bottom-right to top-left: still stored min/max.
    h.key(Key::Num4, Modifiers::NONE);
    h.drag(&line(b, a, 5));
    assert!(
        matches!(&h.overlay.shapes()[4], Shape::Rect { min, max, .. } if near(*min, na) && near(*max, nb))
    );

    // Shift: a square, in pixels.
    h.modifiers = Modifiers::SHIFT;
    h.drag(&line(a, b, 5));
    h.modifiers = Modifiers::NONE;
    let Shape::Rect { min, max, .. } = &h.overlay.shapes()[5] else {
        panic!()
    };
    let (smin, smax) = (h.view().to_screen(*min), h.view().to_screen(*max));
    assert!(((smax.x - smin.x) - (smax.y - smin.y)).abs() < 0.01);

    // A slip (a drag of a pixel) makes nothing.
    h.drag(&[a, a + vec2(1.0, 1.0)]);
    assert_eq!(h.overlay.shapes().len(), 6);
}

/// The done-when: drawings survive window resizes. Drawn in a small window, the shape is
/// found (and erased) at the same spot of the picture in a big one.
#[test]
fn drawings_survive_window_resizes() {
    let mut h = Harness::new();
    h.screen = vec2(900.0, 700.0);
    h.frame(Vec::new());
    h.key(Key::Num3, Modifiers::NONE);
    h.drag(&line(h.at(0.1, 0.8), h.at(0.9, 0.8), 8));
    let drawn = h.overlay.shapes().to_vec();

    h.screen = vec2(1920.0, 1080.0);
    h.frame(Vec::new());
    h.screen = vec2(640.0, 900.0);
    h.frame(Vec::new());
    assert_eq!(h.overlay.shapes(), drawn, "resizing changes nothing stored");
    h.screen = vec2(1920.0, 1080.0);
    h.frame(Vec::new());
    h.key(Key::Num7, Modifiers::NONE);
    h.click(h.at(0.5, 0.8));
    assert!(h.overlay.shapes().is_empty(), "erased where it shows now");
}

#[test]
fn undo_and_redo_with_keys_and_buttons() {
    let mut h = Harness::new();
    h.drag(&line(h.at(0.1, 0.1), h.at(0.2, 0.2), 4));
    h.drag(&line(h.at(0.3, 0.1), h.at(0.4, 0.2), 4));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.overlay.shapes().len(), 1);
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(h.overlay.shapes().is_empty());
    h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(h.overlay.shapes().len(), 1);
    h.click_button(ToolbarAction::Redo);
    assert_eq!(h.overlay.shapes().len(), 2);
    h.click_button(ToolbarAction::Undo);
    assert_eq!(h.overlay.shapes().len(), 1);
    // Undo works outside draw mode too.
    h.key(Key::D, Modifiers::NONE);
    assert!(!h.overlay.draw_mode());
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(h.overlay.shapes().is_empty());
}

#[test]
fn the_eraser_removes_what_it_touches_in_one_undo_step() {
    let mut h = Harness::new();
    for x in [0.2, 0.4, 0.6] {
        h.drag(&line(h.at(x, 0.2), h.at(x, 0.4), 4));
    }
    h.key(Key::Num6, Modifiers::NONE);
    h.click(h.at(0.8, 0.5));
    h.text("keep me");
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.overlay.shapes().len(), 4);

    h.key(Key::Num7, Modifiers::NONE);
    // A fast swipe (two moves) across the first two strokes, under the third.
    h.drag(&[h.at(0.15, 0.3), h.at(0.3, 0.3), h.at(0.45, 0.3), h.at(0.6, 0.6)]);
    assert_eq!(h.overlay.shapes().len(), 2);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.overlay.shapes().len(), 4, "one swipe, one undo");
    h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    // Text is erased by touching its box.
    h.click(h.at(0.81, 0.51));
    assert_eq!(h.overlay.shapes().len(), 1);
    assert!(matches!(h.overlay.shapes()[0], Shape::Pen { .. }));
    // Erasing nothing adds no undo step.
    h.click(h.at(0.9, 0.9));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.overlay.shapes().len(), 2);
}

#[test]
fn text_is_typed_where_clicked() {
    let mut h = Harness::new();
    h.key(Key::Num6, Modifiers::NONE);
    h.click(h.at(0.25, 0.75));
    // Tool keys and D are typed, not commands, while the field has focus.
    h.text("wait 1d");
    h.key(Key::Enter, Modifiers::NONE);
    let [Shape::Text { at, text, size, .. }] = &h.overlay.shapes()[..] else {
        panic!("{:?}", h.overlay.shapes())
    };
    assert!(near(*at, NPoint { x: 0.25, y: 0.75 }));
    assert_eq!(text, "wait 1d");
    assert_eq!(*size, WIDTHS[tools::DEFAULT_WIDTH].text);
    assert!(h.overlay.draw_mode());
    assert_eq!(h.overlay.tool(), Tool::Text);

    // Esc drops the text, and doesn't leave draw mode.
    h.click(h.at(0.5, 0.5));
    h.text("never mind");
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.overlay.shapes().len(), 1);
    assert!(h.overlay.draw_mode());

    // A click elsewhere keeps it; empty text makes nothing.
    h.click(h.at(0.5, 0.2));
    h.text("here");
    h.click(h.at(0.1, 0.1));
    assert_eq!(h.overlay.shapes().len(), 2);
    h.click(h.at(0.6, 0.6));
    h.click(h.at(0.7, 0.7));
    assert_eq!(h.overlay.shapes().len(), 2);
}

#[test]
fn toolbar_colour_and_width_and_hiding() {
    let mut h = Harness::new();
    h.click_button(ToolbarAction::Color(0));
    h.click_button(ToolbarAction::Width(2));
    h.click_button(ToolbarAction::Tool(Tool::Arrow));
    h.drag(&line(h.at(0.1, 0.5), h.at(0.3, 0.5), 3));
    let [Shape::Arrow { stroke, .. }] = &h.overlay.shapes()[..] else {
        panic!()
    };
    assert_eq!(paint::color32(stroke.color), palette()[0].1);
    assert_eq!(stroke.width, WIDTHS[2].stroke);

    h.key(Key::H, Modifiers::NONE);
    assert!(!h.overlay.visible());
    h.key(Key::H, Modifiers::NONE);
    assert!(h.overlay.visible());
    h.key(Key::H, Modifiers::NONE);
    // Drawing shows them again (you'd otherwise draw blind).
    h.drag(&line(h.at(0.1, 0.6), h.at(0.3, 0.6), 3));
    assert!(h.overlay.visible());

    h.click_button(ToolbarAction::Done);
    assert!(!h.overlay.draw_mode());
    // Tool keys are only live in draw mode.
    h.key(Key::Num1, Modifiers::NONE);
    assert_eq!(h.overlay.tool(), Tool::Arrow);
    // Outside draw mode the pointer draws nothing.
    h.drag(&line(h.at(0.5, 0.5), h.at(0.7, 0.7), 3));
    assert_eq!(h.overlay.shapes().len(), 2);
}

#[test]
fn the_toolbar_takes_its_clicks_away_from_the_canvas() {
    let mut h = Harness::new();
    let r = h
        .ctx
        .read_response(button_id(h.overlay.id(), ToolbarAction::Tool(Tool::Eraser)))
        .unwrap()
        .rect;
    h.drag(&line(r.center(), r.center() + vec2(0.0, 2.0), 2));
    assert!(h.overlay.shapes().is_empty());
}

/// Lag-free: a pass with a lot of drawings on screen stays far below a frame.
#[test]
fn many_drawings_paint_quickly() {
    let mut h = Harness::new();
    let vb = h.view();
    for i in 0..100 {
        let points = (0..300)
            .map(|j| {
                let t = j as f32 / 300.0;
                vb.to_norm(pos2(
                    100.0 + t * 1000.0,
                    50.0 + i as f32 * 6.0 + (t * 40.0).sin() * 20.0,
                ))
            })
            .collect();
        h.overlay.commit(Shape::Pen {
            points,
            stroke: h.overlay.stroke(),
        });
    }
    h.key(Key::Num7, Modifiers::NONE); // the eraser tests every shape under the pointer, too
    h.frame(vec![Event::PointerMoved(h.at(0.5, 0.5))]);
    let start = Instant::now();
    for _ in 0..10 {
        h.frame(vec![Event::PointerMoved(h.at(0.5, 0.5))]);
    }
    let per_pass = start.elapsed() / 10;
    eprintln!("100 strokes × 300 points: {per_pass:?} per pass");
    // Generous: debug builds on a loaded CI runner.
    assert!(per_pass.as_millis() < 100, "{per_pass:?}");
}

/// Layers (3.2): drawing on a frame makes a layer there; drawing while it shows adds to it.
#[test]
fn drawing_makes_one_layer_per_moment() {
    use svr_core::types::Visibility;
    let mut h = Harness::new();
    h.at_frame = 1234;
    h.frame(Vec::new());
    h.drag(&line(h.at(0.2, 0.2), h.at(0.3, 0.3), 3));
    let layers = h.overlay.layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].name, "Drawing @ 0:21.13");
    assert_eq!(
        layers[0].visibility,
        Visibility::Range {
            from: 1234,
            to: 1234 + layers::AUTO_LAYER_FRAMES
        }
    );
    assert_eq!(h.overlay.active(), Some(layers[0].id));
    // A second later the layer still shows: the next drawing joins it.
    h.at_frame = 1294;
    h.frame(Vec::new());
    h.drag(&line(h.at(0.5, 0.2), h.at(0.6, 0.3), 3));
    assert_eq!(h.overlay.layers().len(), 1);
    assert_eq!(h.overlay.layers()[0].shapes.len(), 2);
    // Later it doesn't: a new layer, and the old drawings can't be erased from here.
    h.at_frame = 2000;
    h.frame(Vec::new());
    h.key(Key::Num7, Modifiers::NONE);
    h.drag(&line(h.at(0.15, 0.25), h.at(0.35, 0.25), 4));
    assert_eq!(h.overlay.shapes().len(), 2, "not on screen, not erased");
    h.key(Key::Num1, Modifiers::NONE);
    h.drag(&line(h.at(0.7, 0.7), h.at(0.8, 0.8), 3));
    let layers = h.overlay.layers();
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[1].name, "Drawing @ 0:33.59");
    assert_eq!(h.overlay.active(), Some(layers[1].id));
    // Undoing the first drawing of a layer takes the layer away too.
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.overlay.layers().len(), 1);
    h.drag(&line(h.at(0.7, 0.7), h.at(0.8, 0.8), 3));
    assert_eq!(h.overlay.layers().len(), 2, "a new layer again");
}

#[test]
fn h_hides_every_layer_without_changing_them() {
    let mut h = Harness::new();
    h.drag(&line(h.at(0.2, 0.2), h.at(0.3, 0.3), 3));
    let before = h.overlay.layers().to_vec();
    h.overlay.set_draw_mode(false);
    h.key(Key::H, Modifiers::NONE);
    assert!(!h.overlay.visible());
    assert!(h.overlay.shown.is_empty());
    assert_eq!(h.overlay.layers(), before, "rules unchanged");
    h.key(Key::H, Modifiers::NONE);
    assert_eq!(h.overlay.shown, vec![0]);
}

#[test]
fn panel_actions_select_hide_order_rename_and_delete() {
    use layers::ui::LayerAction;
    use svr_core::types::Visibility;
    let mut h = Harness::new();
    h.drag(&line(h.at(0.2, 0.2), h.at(0.3, 0.3), 3)); // layer A at frame 0
    h.at_frame = 1000;
    h.frame(Vec::new());
    h.drag(&line(h.at(0.5, 0.5), h.at(0.6, 0.6), 3)); // layer B at frame 1000
    let (a, b) = (h.overlay.layers()[0].id, h.overlay.layers()[1].id);

    // Choosing A and making it show always: drawing at frame 1000 goes into A.
    h.overlay.apply(LayerAction::Select(a));
    h.overlay.apply(LayerAction::SetVisibility(
        a,
        Visibility::Manual { visible: true },
    ));
    h.frame(Vec::new());
    h.drag(&line(h.at(0.7, 0.2), h.at(0.8, 0.3), 3));
    assert_eq!(h.overlay.layers()[0].shapes.len(), 2);
    assert_eq!(h.overlay.layers().len(), 2);

    // The eye: hidden layers aren't drawn, and drawing doesn't go into them.
    h.overlay.apply(LayerAction::SetHidden(a, true));
    h.frame(Vec::new());
    assert_eq!(h.overlay.shown, vec![1]);
    h.drag(&line(h.at(0.1, 0.8), h.at(0.2, 0.9), 3));
    assert_eq!(
        h.overlay.layers().len(),
        3,
        "a hidden active layer gets a new one"
    );
    h.key(Key::Z, Modifiers::COMMAND);
    h.overlay.apply(LayerAction::SetHidden(a, false));

    // Order: raise A over B, lower it again; the ends don't move.
    h.overlay.apply(LayerAction::Raise(a));
    assert_eq!(h.overlay.layers()[1].id, a);
    h.overlay.apply(LayerAction::Raise(a));
    assert_eq!(h.overlay.layers()[1].id, a);
    h.overlay.apply(LayerAction::Lower(a));
    assert_eq!(h.overlay.layers()[0].id, a);

    h.overlay.apply(LayerAction::Rename(b, "Edgeguard".into()));
    assert_eq!(h.overlay.layers()[1].name, "Edgeguard");

    // Deleting is undoable.
    h.overlay.apply(LayerAction::Select(a));
    h.overlay.apply(LayerAction::Delete(a));
    assert_eq!(h.overlay.layers().len(), 1);
    assert_eq!(h.overlay.active(), None);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.overlay.layers().len(), 2);
    assert_eq!(h.overlay.layers()[0].id, a);
}

#[test]
fn an_interrupted_eraser_drag_can_be_undone() {
    for leave in [true, false] {
        let mut h = Harness::new();
        h.drag(&line(h.at(0.2, 0.2), h.at(0.2, 0.4), 4));
        assert_eq!(h.overlay.shapes().len(), 1);
        h.key(Key::Num7, Modifiers::NONE);
        let before = h.overlay.layers().to_vec();
        // As in the middle of a drag: the stroke is gone, the button still down.
        h.overlay.gesture = Some(Gesture::Erase {
            before,
            last: NPoint { x: 0.2, y: 0.3 },
        });
        h.overlay.layers[0].shapes.clear();
        if leave {
            h.overlay.set_draw_mode(false);
        }
        h.overlay.undo();
        assert_eq!(h.overlay.shapes().len(), 1);
    }
}

#[test]
fn undo_leaves_a_layers_name_rule_and_place_alone() {
    let mut h = Harness::new();
    h.drag(&line(h.at(0.2, 0.2), h.at(0.2, 0.4), 4));
    let first = h.overlay.layers()[0].id;
    let second = AnnotationLayer {
        id: Uuid::new_v4(),
        ..h.overlay.layers()[0].clone()
    };
    h.overlay.layers.push(second.clone());
    h.overlay.apply(LayerAction::Select(first));
    h.drag(&line(h.at(0.4, 0.2), h.at(0.4, 0.4), 4));
    h.overlay.apply(LayerAction::Rename(first, "Edge guard".into()));
    h.overlay.apply(LayerAction::SetVisibility(
        first,
        Visibility::Manual { visible: true },
    ));
    h.overlay.apply(LayerAction::Raise(first));
    let check = |h: &Harness, shapes| {
        let l = h.overlay.layers();
        assert_eq!((l[0].id, l[1].id), (second.id, first));
        assert_eq!(l[1].name, "Edge guard");
        assert_eq!(l[1].visibility, Visibility::Manual { visible: true });
        assert_eq!((l[0].shapes.len(), l[1].shapes.len()), (1, shapes));
    };
    check(&h, 2);
    h.overlay.undo();
    check(&h, 1);
    h.overlay.redo();
    check(&h, 2);
    // A deleted layer comes back.
    h.overlay.apply(LayerAction::Delete(second.id));
    h.overlay.undo();
    check(&h, 2);
}
