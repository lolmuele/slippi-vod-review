//! The tab strip: the fixed Library tab, then one tab per open replay.
//!
//! Click a tab to show it; the cross or a middle click closes it; double-click (or "Rename" in
//! its right-click menu) renames it in place: Enter or clicking elsewhere keeps the name, Esc
//! cancels, and an empty name goes back to the automatic one. The right-click menu also
//! duplicates, moves and closes tabs.
//!
//! Tabs are painted by hand with stable ids ([`tab_id`], [`close_id`]) so tests can click them,
//! like the transport bar.

use crate::session::Active;
use eframe::egui::{
    self, Color32, CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, TextStyle, TextWrapMode, Ui,
    WidgetText, pos2, vec2,
};

/// What the bar shows for one viewer tab.
#[derive(Clone, Debug)]
pub struct TabLabel {
    /// The tab's own stable id (`ViewerTab::id`).
    pub id: Id,
    pub title: String,
    pub tooltip: String,
    /// The replay is still being read.
    pub loading: bool,
    /// The replay couldn't be read.
    pub error: bool,
    /// The tab has changes that aren't saved in a session (4.1): a dot instead of the cross.
    pub unsaved: bool,
}

/// Something the user asked for in the bar; indexes are viewer-tab indexes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabBarAction {
    ShowLibrary,
    Activate(usize),
    Close(usize),
    CloseOthers(usize),
    Duplicate(usize),
    /// `None`: back to the automatic title.
    Rename(usize, Option<String>),
    Move {
        from: usize,
        to: usize,
    },
    /// Save just this tab as a session file of its own (4.1).
    SaveAsSession(usize),
}

const TAB_H: f32 = 24.0;
/// Titles are cut with "…" past this width; when the tabs don't fit, they shrink down to
/// [`MIN_TITLE_W`] before the bar scrolls.
const MAX_TITLE_W: f32 = 240.0;
const MIN_TITLE_W: f32 = 90.0;
const PAD: f32 = 10.0;
const CLOSE: f32 = 16.0;
const GAP: f32 = 6.0;

pub fn library_id() -> Id {
    Id::unique("tab-bar.library")
}

/// The clickable area of a viewer tab.
pub fn tab_id(tab: Id) -> Id {
    tab.with("tab-bar.tab")
}

/// A viewer tab's close cross.
pub fn close_id(tab: Id) -> Id {
    tab.with("tab-bar.close")
}

/// The text field shown while a tab is renamed.
pub fn rename_id(tab: Id) -> Id {
    tab.with("tab-bar.rename")
}

#[derive(Debug)]
struct Rename {
    tab: Id,
    text: String,
    /// Focus was requested (on the first frame).
    started: bool,
}

#[derive(Debug, Default)]
pub struct TabBar {
    renaming: Option<Rename>,
    /// The shown tab and the titles last frame; when they change (a tab opens, a replay
    /// finishes loading and its tab widens), the bar scrolls the shown tab into view.
    last_layout: Option<u64>,
}

impl TabBar {
    /// Start renaming the tab `tab`, with `current` as the text to edit.
    pub fn start_rename(&mut self, tab: Id, current: String) {
        self.renaming = Some(Rename {
            tab,
            text: current,
            started: false,
        });
    }

    /// Draw the bar. `close_key` labels the close button's tooltip (e.g. "Ctrl+W").
    pub fn show(
        &mut self,
        ui: &mut Ui,
        active: Active,
        tabs: &[TabLabel],
        close_key: Option<&str>,
    ) -> Vec<TabBarAction> {
        if let Some(r) = &self.renaming
            && !tabs.iter().any(|t| t.id == r.tab)
        {
            self.renaming = None; // its tab was closed
        }
        let active_id = match active {
            Active::Library => library_id(),
            Active::Viewer(i) => tabs.get(i).map_or(library_id(), |t| t.id),
        };
        let layout = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            active_id.hash(&mut h);
            for t in tabs {
                t.title.hash(&mut h);
            }
            h.finish()
        };
        let scroll_to_active = self.last_layout != Some(layout);
        self.last_layout = Some(layout);

        let mut actions = Vec::new();
        egui::ScrollArea::horizontal()
            .id_salt("tab-bar")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let lib = paint_tab(
                        ui,
                        library_id(),
                        "Library".into(),
                        None,
                        false,
                        active == Active::Library,
                        MAX_TITLE_W,
                    );
                    if lib.tab.clicked() {
                        actions.push(TabBarAction::ShowLibrary);
                    }
                    if scroll_to_active && active == Active::Library {
                        lib.tab.scroll_to_me(None);
                    }
                    let title_w = title_width(ui.available_width(), tabs.len());
                    for (i, t) in tabs.iter().enumerate() {
                        let shown = TabShown {
                            index: i,
                            count: tabs.len(),
                            active,
                            title_w,
                            scroll_to_active,
                        };
                        self.tab(ui, t, shown, close_key, &mut actions);
                    }
                });
            });
        actions
    }

    fn tab(
        &mut self,
        ui: &mut Ui,
        t: &TabLabel,
        shown: TabShown,
        close_key: Option<&str>,
        actions: &mut Vec<TabBarAction>,
    ) {
        let TabShown {
            index: i,
            count,
            active,
            title_w,
            scroll_to_active,
        } = shown;
        let selected = active == Active::Viewer(i);
        if let Some(r) = &mut self.renaming
            && r.tab == t.id
        {
            let id = rename_id(t.id);
            let first_frame = !r.started;
            if first_frame {
                // Select the whole name, so typing replaces it. The field must have focus
                // before it runs, or it drops the selection.
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::select_all_str(&r.text)));
                state.store(ui.ctx(), id);
                ui.memory_mut(|m| m.request_focus(id));
                r.started = true;
            }
            let edit = egui::TextEdit::singleline(&mut r.text)
                .id(id)
                .desired_width(title_w.max(160.0))
                .char_limit(120);
            let resp = ui.add(edit);
            if !first_frame && resp.lost_focus() {
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    actions.push(TabBarAction::Rename(i, Some(r.text.clone())));
                }
                self.renaming = None;
            }
            return;
        }

        let text = egui::RichText::new(&t.title);
        let text = if t.error {
            text.color(ui.visuals().error_fg_color)
        } else if t.loading {
            text.weak()
        } else {
            text
        };
        let close = Some(close_id(t.id));
        let painted = paint_tab(ui, tab_id(t.id), text.into(), close, t.unsaved, selected, title_w);
        let tab = painted.tab;
        if scroll_to_active && selected {
            tab.scroll_to_me(None);
        }
        let mut tooltip = t.tooltip.clone();
        if t.loading {
            tooltip += "\nReading the replay…";
        }
        if t.unsaved {
            tooltip += "\nUnsaved changes (markers, drawings or name).";
        }
        tooltip += "\nDouble-click to rename; right-click for more.";
        let tab = tab.on_hover_text(tooltip);
        if let Some(close) = painted.close {
            let hint = match close_key {
                Some(k) => format!("Close ({k}); middle-click the tab works too"),
                None => "Close; middle-click the tab works too".to_string(),
            };
            if close.on_hover_text(hint).clicked() {
                actions.push(TabBarAction::Close(i));
            }
        }
        if tab.double_clicked() {
            self.start_rename(t.id, t.title.clone());
        } else if tab.clicked() && !selected {
            actions.push(TabBarAction::Activate(i));
        }
        if tab.middle_clicked() {
            actions.push(TabBarAction::Close(i));
        }
        tab.context_menu(|ui| {
            if ui.button("Rename").clicked() {
                self.start_rename(t.id, t.title.clone());
            }
            if ui.button("Duplicate").clicked() {
                actions.push(TabBarAction::Duplicate(i));
            }
            if ui
                .button("Save tab as session…")
                .on_hover_text("Save just this tab to a session file of its own")
                .clicked()
            {
                actions.push(TabBarAction::SaveAsSession(i));
            }
            ui.separator();
            if ui.add_enabled(i > 0, egui::Button::new("Move left")).clicked() {
                actions.push(TabBarAction::Move { from: i, to: i - 1 });
            }
            if ui
                .add_enabled(i + 1 < count, egui::Button::new("Move right"))
                .clicked()
            {
                actions.push(TabBarAction::Move { from: i, to: i + 1 });
            }
            ui.separator();
            if ui.button("Close").clicked() {
                actions.push(TabBarAction::Close(i));
            }
            if ui
                .add_enabled(count > 1, egui::Button::new("Close other tabs"))
                .clicked()
            {
                actions.push(TabBarAction::CloseOthers(i));
            }
        });
    }
}

/// Where a viewer tab is and how it's drawn this frame.
#[derive(Clone, Copy)]
struct TabShown {
    index: usize,
    count: usize,
    active: Active,
    /// Widest its title may be.
    title_w: f32,
    scroll_to_active: bool,
}

/// Room a viewer tab takes besides its title: padding, the cross, the spacing.
const TAB_CHROME: f32 = 2.0 * PAD + GAP + CLOSE + 2.0;

/// How wide each of `count` viewer tabs' titles may be so they all fit in `available` (the
/// width left after the Library tab), between [`MIN_TITLE_W`] and [`MAX_TITLE_W`].
fn title_width(available: f32, count: usize) -> f32 {
    if count == 0 {
        return MAX_TITLE_W;
    }
    (available / count as f32 - TAB_CHROME).clamp(MIN_TITLE_W, MAX_TITLE_W)
}

struct PaintedTab {
    tab: egui::Response,
    close: Option<egui::Response>,
}

/// One tab: its title (cut with "…" past `title_w`) and, with `close`, a cross (a dot when
/// `unsaved`, until the pointer is on it).
fn paint_tab(
    ui: &mut Ui,
    id: Id,
    text: WidgetText,
    close: Option<Id>,
    unsaved: bool,
    selected: bool,
    title_w: f32,
) -> PaintedTab {
    let galley = text.into_galley(ui, Some(TextWrapMode::Truncate), title_w, TextStyle::Button);
    let close_w = if close.is_some() { GAP + CLOSE } else { 0.0 };
    let width = PAD + galley.size().x + close_w + PAD;
    let (rect, _) = ui.allocate_exact_size(vec2(width, TAB_H), Sense::hover());
    let tab = ui.interact(rect, id, Sense::click());
    // Registered after the tab, so the cross gets the clicks on it.
    let close = close.map(|cid| {
        let center = pos2(rect.right() - PAD - CLOSE / 2.0, rect.center().y);
        ui.interact(
            Rect::from_center_size(center, vec2(CLOSE, CLOSE)),
            cid,
            Sense::click(),
        )
    });

    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let fill = if selected {
            v.selection.bg_fill
        } else if tab.hovered() {
            v.widgets.hovered.weak_bg_fill
        } else {
            Color32::TRANSPARENT
        };
        let radius = CornerRadius {
            nw: 4,
            ne: 4,
            sw: 0,
            se: 0,
        };
        let painter = ui.painter();
        painter.rect(rect, radius, fill, Stroke::NONE, StrokeKind::Inside);
        let text_color = if selected {
            v.selection.stroke.color
        } else {
            v.text_color()
        };
        let pos = pos2(rect.left() + PAD, rect.center().y - galley.size().y / 2.0);
        painter.galley(pos, galley, text_color);
        if let Some(c) = &close {
            let r = c.rect.shrink(4.0);
            if c.hovered() {
                painter.rect_filled(c.rect, 3.0, v.widgets.hovered.bg_fill);
            }
            if unsaved && !c.hovered() {
                painter.circle_filled(c.rect.center(), 4.0, text_color);
            } else {
                let stroke = Stroke::new(1.5, text_color);
                painter.line_segment([r.left_top(), r.right_bottom()], stroke);
                painter.line_segment([r.right_top(), r.left_bottom()], stroke);
            }
        }
    }
    PaintedTab { tab, close }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_shrink_to_fit_then_stop_at_the_minimum() {
        assert_eq!(title_width(1200.0, 0), MAX_TITLE_W);
        assert_eq!(title_width(1200.0, 2), MAX_TITLE_W, "few tabs: full width");
        let w = title_width(1200.0, 5);
        assert!(w < MAX_TITLE_W && w > MIN_TITLE_W, "{w}");
        assert!(
            (5.0 * (w + TAB_CHROME) - 1200.0).abs() < 0.01,
            "five tabs fill the width exactly"
        );
        assert_eq!(title_width(1200.0, 40), MIN_TITLE_W, "too many: the bar scrolls");
    }
}
