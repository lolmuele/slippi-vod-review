//! The timeline under the viewport (plan 2.5): a ruler with the game clock, a playhead, and
//! rows of [`Track`]s. Click or drag anywhere on it with the left button to seek; Ctrl+scroll
//! zooms around the pointer, scrolling or dragging with the middle button pans while zoomed, and
//! the overview strip above the ruler shows (and drags) the visible stretch. The right button
//! does nothing yet. Hovering shows the frame and time, and an item's tooltip.
//!
//! Tracks come from outside ([`Track`], [`TrackItem`]): the viewer tab adds the stock-loss
//! tracks itself; markers (3.3) and game events (5.2) add theirs the same way. The widget only
//! reports [`TimelineAction`]s.

pub mod track;
pub mod view;

pub use track::Track;
use track::TrackItem;
pub use view::View;

use eframe::egui::{self, Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use svr_core::Frame;
use svr_core::consts::format_frame_time;

/// Where playback is, read from the controller each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playhead {
    pub frame: Frame,
    pub first: Frame,
    pub last: Frame,
    pub playing: bool,
}

/// What the user did on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub enum TimelineAction {
    Seek(Frame),
    /// An item was clicked (the timeline also seeks to its start, or its `seek` frame). For markers and events
    /// (3.3, 5.3) to react to.
    ItemClicked {
        track: String,
        index: usize,
    },
    /// A draggable item was double-clicked (to edit it).
    ItemDoubleClicked {
        track: String,
        index: usize,
    },
    /// A draggable item is being dragged; `to` is the frame under the pointer. Sent every pass
    /// while the pointer moves (the timeline also seeks there, to show the frame).
    ItemMoved {
        track: String,
        index: usize,
        to: Frame,
    },
}

/// Left column with the track names and zoom buttons.
const GUTTER: f32 = 96.0;
pub const RULER_H: f32 = 20.0;
const OVERVIEW_H: f32 = 8.0;
pub const ROW_H: f32 = 16.0;
/// Items closer than this to the pointer count as hovered.
const HIT_PX: f32 = 4.0;
/// Least room between ruler labels.
const TICK_PX: f32 = 64.0;

/// The timeline's own state: what's visible. Lives in the viewer tab.
#[derive(Clone, Debug, Default)]
pub struct Timeline {
    /// `None`: the whole replay (zoomed out).
    view: Option<View>,
    /// The playhead's frame last time, to tell when it moved.
    last_frame: Option<Frame>,
    /// Sub-frame part of scroll panning, carried to the next pass.
    pan_carry: f32,
    /// The draggable item being dragged: track id and item index.
    dragging: Option<(String, usize)>,
}

/// The pieces of the widget's rectangle.
struct Layout {
    overview: Option<Rect>,
    ruler: Rect,
    /// All track rows.
    rows: Rect,
    /// Horizontal extent of the frames (`left..right`).
    left: f32,
    right: f32,
}

impl Timeline {
    /// The visible frames.
    pub fn view(&self, first: Frame, last: Frame) -> View {
        self.view
            .map_or_else(|| View::fit(first, last), |v| v.clamped(first, last))
    }

    /// The id of a zoom button (`"in"`, `"out"`, `"fit"`), for tests.
    pub fn zoom_button_id(id: Id, which: &str) -> Id {
        id.with(("zoom", which))
    }

    /// Height the widget takes for `tracks` rows.
    pub fn height(&self, tracks: usize, zoomed: bool) -> f32 {
        let overview = if zoomed { OVERVIEW_H + 2.0 } else { 0.0 };
        overview + RULER_H + tracks as f32 * ROW_H + 4.0
    }

    /// Draw the timeline across `ui`'s width. Without a playhead (replay loading) only the
    /// frame is drawn.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        playhead: Option<&Playhead>,
        tracks: &[Track],
    ) -> Vec<TimelineAction> {
        let mut actions = Vec::new();
        let Some(p) = playhead.copied() else {
            ui.allocate_exact_size(
                vec2(ui.available_width(), self.height(tracks.len(), false)),
                Sense::hover(),
            );
            return actions;
        };
        let (first, last) = (p.first, p.last);
        let mut view = self.view(first, last);
        // Keep the playhead in sight when it moves (playing, seeking by key).
        if self.last_frame != Some(p.frame) {
            view = view.follow(p.frame, first, last);
        }
        self.last_frame = Some(p.frame);

        let zoomed = view.is_zoomed(first, last);
        let size = vec2(ui.available_width(), self.height(tracks.len(), zoomed));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let layout = layout(rect, zoomed, tracks.len());

        // Zoom buttons in the gutter next to the ruler.
        let anchor = if view.contains(p.frame) {
            p.frame
        } else {
            (view.start + view.end) / 2
        };
        let mut bx = rect.left() + 2.0;
        for (which, text, tip) in [
            ("out", "−", "Zoom out (or Ctrl+scroll)"),
            ("in", "+", "Zoom in (or Ctrl+scroll)"),
            ("fit", "Fit", "Show the whole replay"),
        ] {
            if which == "fit" && !zoomed {
                continue;
            }
            let w = if which == "fit" { 30.0 } else { 20.0 };
            let r = Rect::from_min_size(pos2(bx, layout.ruler.top() + 1.0), vec2(w, RULER_H - 2.0));
            bx += w + 2.0;
            if gutter_button(ui, r, Self::zoom_button_id(id, which), text)
                .on_hover_text(tip)
                .clicked()
            {
                view = match which {
                    "in" => view.zoom(0.5, anchor, first, last),
                    "out" => view.zoom(2.0, anchor, first, last),
                    _ => View::fit(first, last),
                };
            }
        }

        // Overview strip: drag the visible stretch.
        if let Some(o) = layout.overview {
            let r = ui.interact(o, id.with("overview"), Sense::click_and_drag());
            if (r.is_pointer_button_down_on() || r.clicked())
                && let Some(pos) = r.interact_pointer_pos()
            {
                let all = View::fit(first, last);
                let center = all.frame_at(pos.x, layout.left, layout.right);
                let span = view.span();
                view = View {
                    start: center - span / 2,
                    end: center - span / 2 + span,
                }
                .clamped(first, last);
            }
            r.on_hover_text("The visible part of the replay; drag to move it");
        }

        // The scrub area: ruler and tracks.
        let area = Rect::from_min_max(
            pos2(layout.left, layout.ruler.top()),
            pos2(layout.right, layout.rows.bottom()),
        );
        let r = ui.interact(area, id.with("scrub"), Sense::click_and_drag());
        let hover = r.hover_pos().filter(|pos| area.contains(*pos));
        let hovered_item = hover.and_then(|pos| item_under(tracks, &layout, view, pos));

        // Zoom (Ctrl+scroll) and pan (scroll) while the pointer is over the timeline.
        if let Some(pos) = hover {
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if zoom != 1.0 {
                let at = view.frame_at(pos.x, layout.left, layout.right);
                view = view.zoom(1.0 / zoom, at, first, last);
            } else if scroll != egui::Vec2::ZERO && view.is_zoomed(first, last) {
                // Wheel down / swipe left moves later in time.
                let px = -(scroll.x + scroll.y);
                let frames = px / (layout.right - layout.left).max(1.0) * view.span() as f32 + self.pan_carry;
                let whole = frames.trunc();
                self.pan_carry = frames - whole;
                view = view.pan(whole as Frame, first, last);
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }

        // Middle-button drag: grab the timeline and move it (while zoomed), never seek.
        if r.dragged_by(egui::PointerButton::Middle) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let px = r.drag_delta().x;
            if px != 0.0 && view.is_zoomed(first, last) {
                let frames =
                    -px / (layout.right - layout.left).max(1.0) * view.span() as f32 + self.pan_carry;
                let whole = frames.trunc();
                self.pan_carry = frames - whole;
                view = view.pan(whole as Frame, first, last);
            }
        }
        let primary_down = ui.input(|i| i.pointer.primary_down());

        // Seeking: press or drag anywhere with the left button; a click on an item jumps to it.
        let pointer_frame = |pos: Pos2| view.frame_at(pos.x, layout.left, layout.right);
        // egui reports neither a click nor a drag for a press and release in the same pass (a
        // quick tap); treat it as a click at the hover position.
        let tapped = r.hovered() && ui.input(|i| i.pointer.primary_pressed() && i.pointer.primary_released());
        // Grab a draggable item when a drag starts on it.
        if r.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some((t, index)) = item_under(tracks, &layout, view, origin)
            && tracks[t].items[index].draggable
        {
            self.dragging = Some((tracks[t].id.clone(), index));
        }
        let still_there = |d: &(String, usize)| {
            tracks
                .iter()
                .find(|t| t.id == d.0)
                .is_some_and(|t| t.items.get(d.1).is_some_and(|i| i.draggable))
        };
        if !self.dragging.as_ref().is_some_and(still_there) {
            self.dragging = None;
        }
        if let Some((track, index)) = self.dragging.clone() {
            if let Some(pos) = r.interact_pointer_pos().filter(|_| r.dragged()) {
                let to = pointer_frame(pos);
                let item = tracks.iter().find(|t| t.id == track).map(|t| &t.items[index]);
                if item.is_some_and(|i| i.start != to) {
                    actions.push(TimelineAction::ItemMoved { track, index, to });
                }
                push_seek(&mut actions, p.frame, to);
            }
            if r.drag_stopped() || !r.dragged() {
                self.dragging = None;
            }
        } else if r.double_clicked()
            && let Some((t, index)) = hovered_item.filter(|&(t, i)| tracks[t].items[i].draggable)
        {
            actions.push(TimelineAction::ItemDoubleClicked {
                track: tracks[t].id.clone(),
                index,
            });
        } else if r.clicked() || tapped {
            if let Some((t, index)) = hovered_item {
                actions.push(TimelineAction::ItemClicked {
                    track: tracks[t].id.clone(),
                    index,
                });
                let item = &tracks[t].items[index];
                push_seek(&mut actions, p.frame, item.seek.unwrap_or(item.start));
            } else if let Some(pos) = r.interact_pointer_pos().or(hover) {
                push_seek(&mut actions, p.frame, pointer_frame(pos));
            }
        } else if primary_down
            && (r.is_pointer_button_down_on() || r.dragged_by(egui::PointerButton::Primary))
            && let Some(pos) = r.interact_pointer_pos()
        {
            push_seek(&mut actions, p.frame, pointer_frame(pos));
        }
        let shown = actions.iter().rev().find_map(|a| match a {
            TimelineAction::Seek(f) => Some(*f),
            _ => None,
        });

        paint(
            ui,
            &layout,
            view,
            first,
            last,
            shown.unwrap_or(p.frame),
            tracks,
            hover,
        );
        if let Some(pos) = hover {
            let frame = pointer_frame(pos);
            r.on_hover_ui_at_pointer(|ui| {
                if let Some((t, i)) = hovered_item {
                    let item = &tracks[t].items[i];
                    if let Some(tip) = &item.tooltip {
                        ui.label(tip);
                    }
                    ui.weak(frame_text(item.start));
                } else {
                    ui.label(frame_text(frame));
                }
            });
        }

        self.view = (view != View::fit(first, last)).then_some(view);
        actions
    }
}

fn push_seek(actions: &mut Vec<TimelineAction>, current: Frame, to: Frame) {
    if to != current {
        actions.push(TimelineAction::Seek(to));
    }
}

/// `"1:05.30 · frame 3909"`.
fn frame_text(frame: Frame) -> String {
    format!("{} · frame {frame}", format_frame_time(frame))
}

fn layout(rect: Rect, zoomed: bool, tracks: usize) -> Layout {
    let left = rect.left() + GUTTER;
    let right = (rect.right() - 6.0).max(left + 1.0);
    let mut y = rect.top() + 2.0;
    let overview = zoomed.then(|| {
        let r = Rect::from_min_max(pos2(left, y), pos2(right, y + OVERVIEW_H));
        y += OVERVIEW_H + 2.0;
        r
    });
    let ruler = Rect::from_min_max(pos2(rect.left(), y), pos2(right, y + RULER_H));
    y += RULER_H;
    let rows = Rect::from_min_max(pos2(rect.left(), y), pos2(right, y + tracks as f32 * ROW_H));
    Layout {
        overview,
        ruler,
        rows,
        left,
        right,
    }
}

/// The row a y position is in.
fn row_at(layout: &Layout, y: f32) -> Option<usize> {
    if y < layout.rows.top() || y >= layout.rows.bottom() {
        return None;
    }
    Some(((y - layout.rows.top()) / ROW_H) as usize)
}

/// Overlapping ranges on one row are stacked: at most this many lanes, each a slice of the row.
const MAX_LANES: usize = 3;

/// Each item's lane (points: 0) and the number of lanes the row's ranges need. Ranges go into the
/// first lane free at their start, in start order, so two overlapping bars (a long punish and an
/// edgeguard of the same player) don't hide each other.
fn range_lanes(items: &[TrackItem]) -> (Vec<usize>, usize) {
    let mut lanes = vec![0; items.len()];
    let mut order: Vec<usize> = (0..items.len()).filter(|&i| items[i].end.is_some()).collect();
    order.sort_by_key(|&i| (items[i].start, i));
    // The last frame each lane is taken up to.
    let mut busy_until: Vec<Frame> = Vec::new();
    for i in order {
        let item = &items[i];
        let lane = match busy_until.iter().position(|&last| last < item.start) {
            Some(l) => l,
            None if busy_until.len() < MAX_LANES => {
                busy_until.push(Frame::MIN);
                busy_until.len() - 1
            }
            // Too many at once: share the lane that frees up first.
            None => (0..busy_until.len()).min_by_key(|&l| busy_until[l]).unwrap_or(0),
        };
        busy_until[lane] = busy_until[lane].max(item.last());
        lanes[i] = lane;
    }
    (lanes, busy_until.len().max(1))
}

/// The vertical span of lane `lane` of `lanes` between `top` and `bottom`.
fn lane_span(top: f32, bottom: f32, lane: usize, lanes: usize) -> (f32, f32) {
    let h = (bottom - top) / lanes as f32;
    let t = top + lane as f32 * h;
    (t, if lane + 1 == lanes { bottom } else { t + h - 1.0 })
}

/// The track and item under the pointer: on that row, the item nearest the pointer within
/// [`HIT_PX`] (ranges count anywhere inside).
fn item_under(tracks: &[Track], layout: &Layout, view: View, pos: Pos2) -> Option<(usize, usize)> {
    let t = row_at(layout, pos.y)?;
    let track = tracks.get(t)?;
    let x_of = |f| view.x_of(f, layout.left, layout.right);
    let (lanes, n) = range_lanes(&track.items);
    let top = layout.rows.top() + t as f32 * ROW_H;
    track
        .items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let (a, b) = (x_of(item.start), x_of(item.last()));
            let d = if pos.x < a {
                a - pos.x
            } else if pos.x > b {
                pos.x - b
            } else {
                0.0
            };
            // A stacked range in another lane only counts when nothing is in this one.
            let (lt, lb) = lane_span(top, top + ROW_H, lanes[i], n);
            let other_lane = item.end.is_some() && n > 1 && !(lt..=lb).contains(&pos.y);
            (d <= HIT_PX).then_some((other_lane, d, i))
        })
        .min_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)))
        .map(|(_, _, i)| (t, i))
}

/// A small text button at a fixed place with a given id.
fn gutter_button(ui: &mut Ui, rect: Rect, id: Id, text: &str) -> Response {
    let r = ui.interact(rect, id, Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact(&r);
        ui.painter()
            .rect(rect, 3.0, v.weak_bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(13.0),
            v.text_color(),
        );
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &Ui,
    l: &Layout,
    view: View,
    first: Frame,
    last: Frame,
    frame: Frame,
    tracks: &[Track],
    hover: Option<Pos2>,
) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    let x_of = |f: Frame| view.x_of(f, l.left, l.right);
    let text_color = visuals.text_color();
    let weak = visuals.weak_text_color();
    let line = visuals.widgets.noninteractive.bg_stroke.color;
    let small = FontId::proportional(11.0);

    // Overview: the whole replay with the visible stretch highlighted.
    if let Some(o) = l.overview {
        painter.rect_filled(o, 2.0, visuals.extreme_bg_color);
        let all = View::fit(first, last);
        let a = all.x_of(view.start, o.left(), o.right());
        let b = all.x_of(view.end, o.left(), o.right()).max(a + 3.0);
        painter.rect_filled(
            Rect::from_min_max(pos2(a, o.top()), pos2(b, o.bottom())),
            2.0,
            visuals.selection.bg_fill,
        );
        let px = all.x_of(frame, o.left(), o.right());
        painter.line_segment(
            [pos2(px, o.top()), pos2(px, o.bottom())],
            Stroke::new(1.5, text_color),
        );
    }

    // Background of the frame area, then alternating track rows.
    let frames_rect = Rect::from_min_max(pos2(l.left, l.ruler.top()), pos2(l.right, l.rows.bottom()));
    painter.rect_filled(frames_rect, 2.0, visuals.extreme_bg_color);
    for (i, track) in tracks.iter().enumerate() {
        let top = l.rows.top() + i as f32 * ROW_H;
        let row = Rect::from_min_max(pos2(l.rows.left(), top), pos2(l.right, top + ROW_H));
        if i % 2 == 0 {
            painter.rect_filled(row.with_min_x(l.left), 0.0, visuals.faint_bg_color);
        }
        let label = painter.layout_no_wrap(
            track.label.clone(),
            small.clone(),
            track.label_color.unwrap_or(text_color),
        );
        let clip = Rect::from_min_max(row.min, pos2(l.left - 4.0, row.max.y));
        painter.with_clip_rect(clip).galley(
            pos2(row.left() + 4.0, row.center().y - label.size().y / 2.0),
            label,
            text_color,
        );
        paint_items(painter, track, view, l, row, &small);
    }

    // Ruler: ticks with game-clock labels.
    let step = view::tick_step(view, l.right - l.left, TICK_PX);
    for t in view::ticks(view, step) {
        let x = x_of(t);
        painter.line_segment(
            [pos2(x, l.ruler.bottom() - 5.0), pos2(x, l.rows.bottom())],
            Stroke::new(1.0, line),
        );
        // Labels sit right of their tick; one that would run past the end is left out.
        let label = painter.layout_no_wrap(view::tick_label(t, step), small.clone(), weak);
        if x + 3.0 + label.size().x <= l.right {
            let pos = pos2(x + 3.0, l.ruler.center().y - 2.0 - label.size().y / 2.0);
            painter.galley(pos, label, weak);
        }
    }
    painter.line_segment(
        [pos2(l.left, l.ruler.bottom()), pos2(l.right, l.ruler.bottom())],
        Stroke::new(1.0, line),
    );

    // Hover line, then the playhead on top.
    if let Some(pos) = hover {
        let x = x_of(view.frame_at(pos.x, l.left, l.right));
        painter.line_segment(
            [pos2(x, l.ruler.top()), pos2(x, l.rows.bottom())],
            Stroke::new(1.0, weak.gamma_multiply(0.6)),
        );
    }
    if view.contains(frame) {
        let x = x_of(frame);
        let color = visuals.strong_text_color();
        painter.line_segment(
            [pos2(x, l.ruler.top()), pos2(x, l.rows.bottom())],
            Stroke::new(2.0, color),
        );
        let top = l.ruler.top();
        painter.add(egui::Shape::convex_polygon(
            vec![pos2(x - 6.0, top), pos2(x + 6.0, top), pos2(x, top + 8.0)],
            color,
            Stroke::NONE,
        ));
    }
}

fn paint_items(painter: &egui::Painter, track: &Track, view: View, l: &Layout, row: Rect, font: &FontId) {
    let x_of = |f: Frame| view.x_of(f, l.left, l.right);
    let painter = painter.with_clip_rect(Rect::from_min_max(
        pos2(l.left, row.top()),
        pos2(l.right, row.bottom()),
    ));
    let (top, bottom) = (row.top() + 2.0, row.bottom() - 2.0);
    let (lanes, n) = range_lanes(&track.items);
    for (item, &lane) in track.items.iter().zip(&lanes) {
        if item.last() < view.start || item.start > view.end {
            continue;
        }
        let a = x_of(item.start);
        let label_x = if let Some(end) = item.end {
            let b = x_of(end + 1).max(a + 2.0);
            let (top, bottom) = lane_span(top, bottom, lane, n);
            painter.rect_filled(
                Rect::from_min_max(pos2(a, top), pos2(b, bottom)),
                2.0,
                item.color.gamma_multiply(0.75),
            );
            a + 3.0
        } else {
            painter.line_segment([pos2(a, top), pos2(a, bottom)], Stroke::new(2.0, item.color));
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(a - 4.0, top), pos2(a + 4.0, top), pos2(a, top + 5.0)],
                item.color,
                Stroke::NONE,
            ));
            a + 5.0
        };
        if let Some(text) = item.label.as_ref().filter(|_| item.end.is_none() || n == 1) {
            let room = item.end.map_or(80.0, |e| x_of(e + 1) - label_x - 2.0);
            if room > 12.0 {
                let galley = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
                if galley.size().x <= room {
                    painter.galley(
                        pos2(label_x, row.center().y - galley.size().y / 2.0),
                        galley,
                        Color32::WHITE,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::track::TrackItem;
    use super::*;
    use eframe::egui::{Event, Modifiers, MouseWheelUnit, PointerButton, RawInput};

    const FIRST: Frame = -123;
    const LAST: Frame = 28_677;

    #[test]
    fn overlapping_ranges_get_their_own_lanes() {
        let c = Color32::RED;
        let range = |a, b| TrackItem::range(a, b, c);
        // 0–100 and 50–150 overlap; 120–200 fits after the first; the point needs no lane.
        let items = vec![
            range(50, 150),
            TrackItem::at(60, c),
            range(0, 100),
            range(120, 200),
        ];
        assert_eq!(range_lanes(&items), (vec![1, 0, 0, 0], 2));
        // Ranges that only touch end to start share a lane.
        assert_eq!(range_lanes(&[range(0, 9), range(10, 20)]), (vec![0, 0], 1));
        // No more than MAX_LANES: the fourth shares the lane that frees up first.
        let many = vec![range(0, 100), range(1, 50), range(2, 300), range(3, 10)];
        assert_eq!(range_lanes(&many), (vec![0, 1, 2, 1], MAX_LANES));
        assert_eq!(range_lanes(&[]), (vec![], 1));
        // Lanes split the row without overlapping.
        let (a, b) = (lane_span(0.0, 12.0, 0, 2), lane_span(0.0, 12.0, 1, 2));
        assert!(a.1 < b.0 && a.0 == 0.0 && b.1 == 12.0, "{a:?} {b:?}");
    }

    /// The timeline in a headless egui context, with the tab's part (applying seeks) done here.
    struct Harness {
        ctx: egui::Context,
        timeline: Timeline,
        tracks: Vec<Track>,
        frame: Frame,
        playing: bool,
        actions: Vec<TimelineAction>,
        rect: Rect,
    }

    fn id() -> Id {
        Id::unique("timeline-test")
    }

    impl Harness {
        fn new(tracks: Vec<Track>) -> Self {
            let mut h = Self {
                ctx: egui::Context::default(),
                timeline: Timeline::default(),
                tracks,
                frame: FIRST,
                playing: false,
                actions: Vec::new(),
                rect: Rect::NOTHING,
            };
            h.run(Vec::new());
            h
        }

        fn run(&mut self, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1096.0, 300.0))),
                events,
                ..Default::default()
            };
            let p = Playhead {
                frame: self.frame,
                first: FIRST,
                last: LAST,
                playing: self.playing,
            };
            let (timeline, tracks) = (&mut self.timeline, &self.tracks);
            let mut actions = Vec::new();
            let mut rect = Rect::NOTHING;
            let mut out = self.ctx.run_ui(raw, |ui| {
                actions = timeline.show(ui, id(), Some(&p), tracks);
                rect = ui.min_rect();
            });
            out.textures_delta.clear();
            for a in &actions {
                if let TimelineAction::Seek(f) = a {
                    self.frame = *f;
                }
            }
            self.actions.extend(actions);
            self.rect = rect;
        }

        fn view(&self) -> View {
            self.timeline.view(FIRST, LAST)
        }

        /// Screen x of a frame on the current view (the frame area is 96..1090).
        fn x(&self, frame: Frame) -> f32 {
            self.view().x_of(frame, GUTTER, 1090.0)
        }

        fn ruler_y(&self) -> f32 {
            let zoomed = self.view().is_zoomed(FIRST, LAST);
            2.0 + if zoomed { OVERVIEW_H + 2.0 } else { 0.0 } + RULER_H / 2.0
        }

        fn row_y(&self, row: usize) -> f32 {
            self.ruler_y() + RULER_H / 2.0 + (row as f32 + 0.5) * ROW_H
        }

        fn button(pos: Pos2, pressed: bool) -> Event {
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }
        }

        fn click(&mut self, pos: Pos2) {
            self.run(vec![Event::PointerMoved(pos)]);
            self.run(vec![Self::button(pos, true)]);
            self.run(vec![Self::button(pos, false)]);
            self.run(Vec::new());
        }
    }

    fn stocks_track() -> Track {
        let mut t = Track::new("stocks.p2", "P2 Puff");
        t.items = vec![
            TrackItem::at(5000, Color32::RED).tooltip("lost stock 1"),
            TrackItem::at(9000, Color32::RED).tooltip("lost stock 2"),
        ];
        t
    }

    #[test]
    fn click_and_drag_seek() {
        let mut h = Harness::new(vec![stocks_track()]);
        let y = h.ruler_y();
        h.click(pos2(h.x(14_000), y));
        assert!((h.frame - 14_000).abs() <= 30, "{}", h.frame);
        // Drag from 2000 to 20000: the playhead follows the pointer.
        let (a, b) = (pos2(h.x(2000), y), pos2(h.x(20_000), y));
        h.run(vec![Event::PointerMoved(a)]);
        h.run(vec![Harness::button(a, true)]);
        assert!((h.frame - 2000).abs() <= 30, "pressing seeks: {}", h.frame);
        for k in 1..=10 {
            let x = a.x + (b.x - a.x) * k as f32 / 10.0;
            h.run(vec![Event::PointerMoved(pos2(x, y))]);
        }
        assert!((h.frame - 20_000).abs() <= 30, "{}", h.frame);
        h.run(vec![Harness::button(b, false)]);
        assert!((h.frame - 20_000).abs() <= 30);
    }

    #[test]
    fn middle_drag_pans_and_other_buttons_dont_seek() {
        let mut h = Harness::new(Vec::new());
        // Zoom in so there is something to pan.
        let y = h.ruler_y();
        let mid = pos2(h.x(10_000), y);
        h.run(vec![Event::PointerMoved(mid)]);
        h.run(vec![Event::Zoom(8.0)]);
        h.run(Vec::new());
        let before = h.view();
        assert!(before.is_zoomed(FIRST, LAST));
        let frame = h.frame;
        let press = |button, pressed, pos| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        // Middle-drag 200 px to the right: earlier frames come into view, the playhead stays.
        let y = h.ruler_y();
        let a = pos2(600.0, y);
        h.run(vec![Event::PointerMoved(a)]);
        h.run(vec![press(PointerButton::Middle, true, a)]);
        for k in 1..=10 {
            h.run(vec![Event::PointerMoved(pos2(600.0 + 20.0 * k as f32, y))]);
        }
        h.run(vec![press(PointerButton::Middle, false, pos2(800.0, y))]);
        h.run(Vec::new());
        let after = h.view();
        let expected = (200.0 / (1090.0 - GUTTER) * before.span() as f32) as Frame;
        assert!(
            ((before.start - after.start) - expected).abs() <= expected / 10 + 2,
            "moved {} frames, expected about {expected}",
            before.start - after.start
        );
        assert_eq!(after.span(), before.span());
        assert_eq!(h.frame, frame, "the middle button never seeks");
        // A right click doesn't seek either.
        let b = pos2(300.0, y);
        h.run(vec![Event::PointerMoved(b)]);
        h.run(vec![press(PointerButton::Secondary, true, b)]);
        h.run(vec![press(PointerButton::Secondary, false, b)]);
        h.run(Vec::new());
        assert_eq!(h.frame, frame, "the right button doesn't seek");
        assert!(
            !h.actions.iter().any(|a| matches!(a, TimelineAction::Seek(_))),
            "{:?}",
            h.actions
        );
    }

    #[test]
    fn a_quick_tap_seeks() {
        let mut h = Harness::new(Vec::new());
        let pos = pos2(h.x(10_000), h.ruler_y());
        h.run(vec![Event::PointerMoved(pos)]);
        h.run(vec![Harness::button(pos, true), Harness::button(pos, false)]);
        assert!((h.frame - 10_000).abs() <= 30, "{}", h.frame);
    }

    #[test]
    fn clicking_an_item_jumps_to_it_and_reports_it() {
        let mut h = Harness::new(vec![stocks_track()]);
        // 3 px beside the tick still hits it.
        h.click(pos2(h.x(9000) + 3.0, h.row_y(0)));
        assert_eq!(h.frame, 9000);
        assert!(h.actions.contains(&TimelineAction::ItemClicked {
            track: "stocks.p2".into(),
            index: 1
        }));
        // Clicking an empty spot of the row seeks there instead.
        h.click(pos2(h.x(20_000), h.row_y(0)));
        assert!((h.frame - 20_000).abs() <= 30);
    }

    #[test]
    fn an_item_can_seek_somewhere_else_than_its_start() {
        let mut t = Track::new("events.edgeguard", "Edgeguard");
        t.items = vec![TrackItem::range(9000, 9300, Color32::RED).seek_to(8940)];
        let mut h = Harness::new(vec![t]);
        h.click(pos2(h.x(9100), h.row_y(0)));
        assert_eq!(h.frame, 8940);
    }

    #[test]
    fn ctrl_scroll_zooms_around_the_pointer_and_scroll_pans() {
        let mut h = Harness::new(vec![stocks_track()]);
        let pos = pos2(h.x(10_000), h.ruler_y());
        h.run(vec![Event::PointerMoved(pos)]);
        let wheel = |dy: f32, modifiers| Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, dy),
            modifiers,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        for _ in 0..5 {
            h.run(vec![wheel(1.0, Modifiers::COMMAND)]);
        }
        for _ in 0..30 {
            h.run(Vec::new()); // egui spreads wheel zoom over a few passes
        }
        let v = h.view();
        assert!(v.is_zoomed(FIRST, LAST), "{v:?}");
        assert!(v.span() < (LAST - FIRST) / 2, "{v:?}");
        let under = v.frame_at(pos.x, GUTTER, 1090.0);
        assert!(
            (under - 10_000).abs() < v.span() / 50,
            "the frame under the pointer stays: {under}"
        );
        // Plain scrolling pans (smoothed over a few passes), later in time for wheel-down.
        let before = h.view();
        h.run(vec![wheel(-3.0, Modifiers::NONE)]);
        for _ in 0..30 {
            h.run(Vec::new());
        }
        let after = h.view();
        assert!(after.start > before.start, "{before:?} → {after:?}");
        assert_eq!(after.span(), before.span());
        // Fit goes back to the whole replay.
        let fit = h
            .ctx
            .read_response(Timeline::zoom_button_id(id(), "fit"))
            .expect("fit button");
        h.click(fit.rect.center());
        assert_eq!(h.view(), View::fit(FIRST, LAST));
    }

    #[test]
    fn zoom_buttons_and_following_the_playhead() {
        let mut h = Harness::new(Vec::new());
        h.frame = 1000;
        h.run(Vec::new());
        let zoom_in = h
            .ctx
            .read_response(Timeline::zoom_button_id(id(), "in"))
            .expect("+");
        for _ in 0..4 {
            h.click(zoom_in.rect.center());
        }
        let v = h.view();
        assert_eq!(v.span(), (LAST - FIRST) / 16);
        assert!(v.contains(1000));
        // Playback (or a key) moves the playhead out of view: the view pages after it.
        h.frame = v.end + 500;
        h.run(Vec::new());
        let w = h.view();
        assert!(w.contains(h.frame), "{w:?}");
        assert_eq!(w.span(), v.span());
        assert!(h.actions.is_empty(), "following doesn't seek");
    }

    #[test]
    fn overview_drag_moves_the_view() {
        let mut h = Harness::new(Vec::new());
        let zoom_in = h
            .ctx
            .read_response(Timeline::zoom_button_id(id(), "in"))
            .expect("+");
        for _ in 0..3 {
            h.click(zoom_in.rect.center());
        }
        assert!(h.view().start <= FIRST + 10);
        let o = h.ctx.read_response(id().with("overview")).expect("overview");
        let x = o.rect.left() + o.rect.width() * 0.75;
        h.click(pos2(x, o.rect.center().y));
        let v = h.view();
        let center = (v.start + v.end) / 2;
        let expect = FIRST + ((LAST - FIRST) as f32 * 0.75) as Frame;
        assert!((center - expect).abs() < 100, "{center} vs {expect}");
        assert_eq!(h.frame, FIRST, "moving the view doesn't seek");
    }

    /// Painting the timeline zoomed out over an 8-minute replay with a few thousand items is
    /// cheap (the plan's "smooth at full zoom out").
    #[test]
    fn many_items_paint_quickly() {
        let mut tracks = vec![stocks_track()];
        for t in 0..6 {
            let mut track = Track::new(format!("events.{t}"), format!("Events {t}"));
            track.items = (0..1000)
                .map(|i| TrackItem::range(FIRST + i * 28, FIRST + i * 28 + 20, Color32::GREEN).label("x"))
                .collect();
            tracks.push(track);
        }
        let mut h = Harness::new(tracks);
        let start = std::time::Instant::now();
        for i in 0..60 {
            h.frame = FIRST + i * 400;
            h.run(vec![Event::PointerMoved(pos2(500.0, h.row_y(3)))]);
        }
        let per_frame = start.elapsed() / 60;
        eprintln!("timeline pass with 6000 items: {per_frame:?}");
        // Generous for unoptimised test builds on CI; release is far below a millisecond.
        assert!(
            per_frame < std::time::Duration::from_millis(40),
            "{per_frame:?} per frame"
        );
    }
}
