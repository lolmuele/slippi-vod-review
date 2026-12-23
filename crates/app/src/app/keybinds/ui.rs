//! The "Keyboard shortcuts" window (rebinding) and the cheat sheet shown on `?`.

use super::commands::{COMMANDS, CommandDef, CommandId, Group};
use super::{KeyChord, Keymap, Mods, reset_overrides, set_override};
use eframe::egui::{self, Color32, Id, RichText, Ui};
use std::collections::BTreeMap;

/// The buttons in a row of the shortcuts window.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum RowButton {
    /// The current key; click it, then press the new key.
    Key,
    Reset,
    Clear,
}

/// The stable id of a button in the shortcuts window (tests click them by it).
pub fn button_id(cmd: CommandId, which: RowButton) -> Id {
    Id::unique(("shortcuts-window", cmd.def().id, which))
}

/// A button with a given id (egui's `Button` picks its own), so tests can find it.
fn id_button(
    ui: &mut Ui,
    id: Id,
    text: RichText,
    min_width: f32,
    selected: bool,
    outline: Option<Color32>,
) -> egui::Response {
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let pad = ui.spacing().button_padding;
    let size = egui::vec2(
        (galley.size().x + 2.0 * pad.x).max(min_width),
        (galley.size().y + 2.0 * pad.y).max(ui.spacing().interact_size.y),
    );
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let response = ui.interact(rect, id, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact_selectable(&response, selected);
        let stroke = outline.map_or(v.bg_stroke, |c| egui::Stroke::new(1.5, c));
        ui.painter().rect(
            rect,
            v.corner_radius,
            v.weak_bg_fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        let pos = egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(pos, galley, v.text_color());
    }
    response
}

/// The window where keys are changed. Changes are returned as the new overrides map, which
/// the app saves through the settings service.
#[derive(Default)]
pub struct ShortcutsWindow {
    pub open: bool,
    /// Waiting for the key to give this command.
    capturing: Option<CommandId>,
    /// The key pressed while capturing, taken by [`ShortcutsWindow::capture`].
    pressed: Option<KeyChord>,
}

impl ShortcutsWindow {
    /// While waiting for a key, no shortcut may fire: the next press is the new key.
    pub fn is_capturing(&self) -> bool {
        self.open && self.capturing.is_some()
    }

    /// While waiting for a key, take every key press out of `raw` (the input egui is about to
    /// process) and remember the first, so neither shortcuts nor egui (focus moves on arrows,
    /// Tab and Esc) act on it.
    pub fn capture(&mut self, raw: &mut egui::RawInput) {
        if !self.is_capturing() {
            return;
        }
        raw.events.retain(|e| match e {
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                if *pressed && self.pressed.is_none() {
                    self.pressed = Some(KeyChord {
                        mods: Mods::from_egui(*modifiers),
                        key: *key,
                    });
                }
                false
            }
            _ => true,
        });
    }

    /// Show the window if open. `overrides` is `None` while the settings are loading.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        keymap: &Keymap,
        overrides: Option<&BTreeMap<String, String>>,
    ) -> Option<BTreeMap<String, String>> {
        let pressed = self.pressed.take();
        if !self.open {
            self.capturing = None;
            return None;
        }
        let mut changed = None;
        if let (Some(cmd), Some(o), Some(press)) = (self.capturing, overrides, pressed) {
            self.capturing = None;
            // Esc alone cancels; it can still be bound to "Back" by resetting that command.
            if press != KeyChord::new(egui::Key::Escape) {
                let mut new = o.clone();
                set_override(&mut new, cmd, Some(press));
                changed = Some(new);
            }
        }
        let mut open = self.open;
        egui::Window::new("Keyboard shortcuts")
            .open(&mut open)
            .default_size([560.0, 560.0])
            .collapsible(false)
            .show(ctx, |ui| {
                let Some(o) = overrides else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Loading settings…");
                    });
                    return;
                };
                if let Some(new) = self.contents(ui, keymap, o) {
                    changed = Some(new);
                }
            });
        self.open = open;
        if !open {
            self.capturing = None;
        }
        changed
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        keymap: &Keymap,
        o: &BTreeMap<String, String>,
    ) -> Option<BTreeMap<String, String>> {
        let mut changed = None;
        ui.label(
            "Click a key to change it, then press the new key (Esc cancels). Changes are saved right away.",
        );
        for issue in keymap.issues() {
            ui.colored_label(ui.visuals().warn_fg_color, issue);
        }
        let conflicts = keymap.conflicts().len();
        if conflicts > 0 {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{conflicts} key(s) are used by more than one command; only one of them works. They are marked below."),
            );
        }
        ui.add_space(4.0);
        // One grid for all groups, so the key column lines up; group titles are rows of their own.
        let max_h = (ui.ctx().content_rect().height() * 0.7).max(200.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(max_h)
            .show(ui, |ui| {
                egui::Grid::new("shortcuts-grid")
                    .num_columns(3)
                    .min_col_width(40.0)
                    .show(ui, |ui| {
                        for group in Group::ALL {
                            if group != Group::ALL[0] {
                                ui.label(""); // a gap between groups
                                ui.end_row();
                            }
                            ui.strong(group.title());
                            ui.end_row();
                            for d in COMMANDS.iter().filter(|d| d.group == group) {
                                if let Some(chord) = self.row(ui, keymap, d) {
                                    let mut new = o.clone();
                                    set_override(&mut new, d.cmd, chord);
                                    changed = Some(new);
                                }
                                ui.end_row();
                            }
                        }
                    });
            });
        ui.separator();
        ui.horizontal(|ui| {
            let any = COMMANDS.iter().any(|d| !keymap.is_default(d.cmd));
            if ui
                .add_enabled(any, egui::Button::new("Reset all to defaults"))
                .clicked()
            {
                let mut new = o.clone();
                reset_overrides(&mut new);
                changed = Some(new);
                self.capturing = None;
            }
        });
        changed
    }

    /// One command: its name, its key button, and reset/clear buttons. Returns the new key
    /// (`Some(None)` = unbound) when one of the buttons was used.
    fn row(&mut self, ui: &mut Ui, keymap: &Keymap, d: &CommandDef) -> Option<Option<KeyChord>> {
        let mut label = RichText::new(d.label);
        if !d.available {
            label = label.weak();
        }
        let r = ui.label(label);
        if !d.available {
            r.on_hover_text("Comes in a later version; the key is already reserved.");
        }

        let capturing = self.capturing == Some(d.cmd);
        let text = if capturing {
            RichText::new("Press a key…").italics()
        } else {
            match keymap.label(d.cmd) {
                Some(k) => RichText::new(k).monospace(),
                None => RichText::new("none").weak(),
            }
        };
        let clashes = keymap.conflicts_with(d.cmd);
        let outline = (!clashes.is_empty()).then(|| ui.visuals().error_fg_color);
        let mut result = None;
        ui.horizontal(|ui| {
            let id = button_id(d.cmd, RowButton::Key);
            let r = id_button(ui, id, text, 110.0, capturing, outline);
            let tip = if capturing {
                "Press the new key; Esc cancels"
            } else {
                "Change the key"
            };
            if r.on_hover_text(tip).clicked() {
                self.capturing = if capturing { None } else { Some(d.cmd) };
            }
            if !keymap.is_default(d.cmd) {
                let tip = match d.default {
                    Some(k) => format!("Back to the default ({})", k.label()),
                    None => "Back to the default (no key)".to_string(),
                };
                let id = button_id(d.cmd, RowButton::Reset);
                if id_button(ui, id, RichText::new("Reset").small(), 0.0, false, None)
                    .on_hover_text(tip)
                    .clicked()
                {
                    result = Some(d.default);
                }
            }
            if keymap.chord(d.cmd).is_some() {
                let id = button_id(d.cmd, RowButton::Clear);
                if id_button(ui, id, RichText::new("Clear").small(), 0.0, false, None)
                    .on_hover_text("No key for this command")
                    .clicked()
                {
                    result = Some(None);
                }
            }
        });
        if clashes.is_empty() {
            ui.label("");
        } else {
            let names: Vec<_> = clashes.iter().map(|c| c.def().label).collect();
            ui.colored_label(ui.visuals().error_fg_color, format!("Also: {}", names.join(", ")));
        }
        if result.is_some() {
            self.capturing = None;
        }
        result
    }
}

/// The cheat sheet overlay. Returns `true` when "Change shortcuts…" was clicked. Sets `open`
/// to `false` when it's dismissed (click outside it; `?` and Esc are the app's commands).
pub fn cheat_sheet(ctx: &egui::Context, keymap: &Keymap, open: &mut bool) -> bool {
    let mut edit = false;
    let modal = egui::Modal::new(Id::unique("shortcut-cheat-sheet")).show(ctx, |ui| {
        let max_h = ctx.content_rect().height() * 0.85;
        ui.set_max_height(max_h);
        ui.horizontal(|ui| {
            ui.heading("Keyboard shortcuts");
            ui.weak("(? or Esc closes)");
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .max_height(max_h - 60.0)
            .show(ui, |ui| {
                let columns: [&[Group]; 3] = [
                    &[Group::Playback, Group::View],
                    &[Group::Drawing],
                    &[Group::Markers, Group::App],
                ];
                ui.horizontal_top(|ui| {
                    for groups in columns {
                        ui.vertical(|ui| {
                            ui.set_min_width(230.0);
                            for &g in groups {
                                group_list(ui, keymap, g);
                                ui.add_space(8.0);
                            }
                        });
                        ui.add_space(12.0);
                    }
                });
            });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Change shortcuts…").clicked() {
                edit = true;
            }
            ui.weak("Greyed out: comes in a later version.");
        });
    });
    if modal.should_close() || edit {
        *open = false;
    }
    edit
}

fn group_list(ui: &mut Ui, keymap: &Keymap, group: Group) {
    ui.strong(group.title());
    egui::Grid::new(("cheat-sheet", group.title()))
        .num_columns(2)
        .spacing([8.0, 3.0])
        .show(ui, |ui| {
            for d in COMMANDS.iter().filter(|d| d.group == group) {
                let Some(key) = keymap.label(d.cmd) else { continue };
                keycap(ui, &key, d.available);
                let text = RichText::new(d.label);
                ui.label(if d.available { text } else { text.weak() });
                ui.end_row();
            }
        });
}

/// A key, drawn as a key.
pub fn keycap(ui: &mut Ui, key: &str, available: bool) {
    let visuals = ui.visuals();
    let fill = visuals.widgets.inactive.weak_bg_fill;
    let text_color = if available {
        visuals.strong_text_color()
    } else {
        visuals.weak_text_color()
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, Color32::from_gray(90)))
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(key).monospace().color(text_color))
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

    /// The shortcuts window in a headless egui context, with the app's part (saving the
    /// returned overrides and rebuilding the keymap) done here.
    struct Harness {
        ctx: egui::Context,
        window: ShortcutsWindow,
        overrides: BTreeMap<String, String>,
        keymap: Keymap,
        saves: usize,
    }

    impl Harness {
        fn new() -> Self {
            let mut h = Self {
                ctx: egui::Context::default(),
                window: ShortcutsWindow {
                    open: true,
                    ..Default::default()
                },
                overrides: BTreeMap::new(),
                keymap: Keymap::defaults(),
                saves: 0,
            };
            for _ in 0..3 {
                h.frame(Vec::new());
            }
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            let mut raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1400.0))),
                events,
                ..Default::default()
            };
            self.window.capture(&mut raw);
            let (keymap, overrides) = (&self.keymap, &self.overrides);
            let mut changed = None;
            let mut out = self.ctx.run_ui(raw, |ui| {
                changed = self.window.show(ui.ctx(), keymap, Some(overrides));
            });
            out.textures_delta.clear();
            if let Some(new) = changed {
                self.keymap = Keymap::from_overrides(&new);
                self.overrides = new;
                self.saves += 1;
            }
        }

        fn click(&mut self, cmd: CommandId, which: RowButton) {
            let r = self
                .ctx
                .read_response(button_id(cmd, which))
                .unwrap_or_else(|| panic!("no {which:?} button for {cmd:?}"));
            self.click_at(r.rect.center());
        }

        fn click_key_button(&mut self, cmd: CommandId) {
            self.click(cmd, RowButton::Key);
        }

        fn click_at(&mut self, pos: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.frame(vec![Event::PointerGone]);
            self.frame(Vec::new()); // lay out what the click changed
        }

        fn press(&mut self, key: Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
            self.frame(Vec::new());
        }
    }

    #[test]
    fn rebinding_takes_the_next_key_and_esc_cancels() {
        let mut h = Harness::new();
        h.click_key_button(CommandId::TogglePlay);
        assert!(h.window.is_capturing());
        h.press(Key::K, Modifiers::SHIFT);
        assert!(!h.window.is_capturing());
        assert_eq!(
            h.overrides.get("viewer.togglePlay").map(String::as_str),
            Some("Shift+K")
        );
        assert_eq!(
            h.keymap.chord(CommandId::TogglePlay),
            Some(KeyChord::shift(Key::K))
        );

        // Esc cancels without a change.
        h.click_key_button(CommandId::Fullscreen);
        h.press(Key::Escape, Modifiers::NONE);
        assert!(!h.window.is_capturing());
        assert_eq!(h.saves, 1);
        assert_eq!(h.keymap.chord(CommandId::Fullscreen), Some(KeyChord::new(Key::F)));

        // Binding a key that's taken is allowed, and shows up as a conflict.
        h.click_key_button(CommandId::Fullscreen);
        h.press(Key::M, Modifiers::NONE);
        assert_eq!(
            h.keymap.conflicts_with(CommandId::Fullscreen),
            vec![CommandId::AddMarker]
        );
    }

    #[test]
    fn reset_and_clear_buttons() {
        let mut h = Harness::new();
        h.click_key_button(CommandId::TogglePlay);
        h.press(Key::K, Modifiers::NONE);
        h.click(CommandId::TogglePlay, RowButton::Reset);
        assert!(h.overrides.is_empty(), "{:?}", h.overrides);
        assert_eq!(
            h.keymap.chord(CommandId::TogglePlay),
            Some(KeyChord::new(Key::Space))
        );
        h.click(CommandId::TogglePlay, RowButton::Clear);
        assert_eq!(h.keymap.chord(CommandId::TogglePlay), None);
        assert_eq!(
            h.overrides.get("viewer.togglePlay").map(String::as_str),
            Some("none")
        );
    }

    #[test]
    fn cheat_sheet_shows_and_closes_on_a_click_outside() {
        let ctx = egui::Context::default();
        let keymap = Keymap::defaults();
        let mut open = true;
        let run = |events: Vec<Event>, open: &mut bool| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                cheat_sheet(ui.ctx(), &keymap, open);
            });
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            run(Vec::new(), &mut open);
        }
        assert!(open);
        let corner = Pos2::new(5.0, 5.0);
        let button = |pressed| Event::PointerButton {
            pos: corner,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(vec![Event::PointerMoved(corner)], &mut open);
        run(vec![button(true)], &mut open);
        run(vec![button(false)], &mut open);
        assert!(!open);
    }

    #[test]
    fn default_fonts_have_the_key_glyphs() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
        let mono = egui::FontId::monospace(12.0);
        for d in COMMANDS {
            if let Some(k) = d.default {
                let label = k.label();
                assert!(ctx.fonts_mut(|f| f.has_glyphs(&mono, &label)), "{label}");
            }
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(13.0), d.label)),
                "{}",
                d.label
            );
        }
    }
}
