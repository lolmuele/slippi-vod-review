//! The user guide in the app (11.3): the pages of `docs/guide`, built in, so that it works without a
//! network and always fits this version. F1 and the Help menu open it, and a "?" beside something
//! opens the page about it ([`button`]).

mod md;

use crate::app::windows::centred;
use eframe::egui::{self, Id, RichText, Ui};
use md::Block;
use std::sync::OnceLock;

/// The pages, in the order the guide lists them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Start,
    FirstSteps,
    Library,
    Watching,
    Mistakes,
    Events,
    Notes,
    Sessions,
    Students,
    Dolphin,
    Settings,
    Words,
    Problems,
}

/// Something a "?" explains: a page, and the heading on it (none: the top).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Topic {
    page: Page,
    anchor: &'static str,
}

impl From<Page> for Topic {
    fn from(page: Page) -> Self {
        Self { page, anchor: "" }
    }
}

const fn topic(page: Page, anchor: &'static str) -> Topic {
    Topic { page, anchor }
}

pub const HQ_VIDEOS: Topic = topic(Page::Dolphin, "hq-videos");
pub const TAKE_OVER: Topic = topic(Page::Dolphin, "taking-over-a-player");
pub const REPORT: Topic = topic(Page::Students, "the-report");
#[cfg(test)]
const TOPICS: [Topic; 3] = [HQ_VIDEOS, TAKE_OVER, REPORT];

macro_rules! page {
    ($page:ident, $file:literal) => {
        (
            Page::$page,
            $file,
            include_str!(concat!("../../../../../docs/guide/", $file)),
        )
    };
}

const PAGES: [(Page, &str, &str); 13] = [
    page!(Start, "README.md"),
    page!(FirstSteps, "first-steps.md"),
    page!(Library, "library.md"),
    page!(Watching, "watching.md"),
    page!(Mistakes, "mistakes.md"),
    page!(Events, "events.md"),
    page!(Notes, "notes.md"),
    page!(Sessions, "sessions.md"),
    page!(Students, "students.md"),
    page!(Dolphin, "dolphin.md"),
    page!(Settings, "settings.md"),
    page!(Words, "words.md"),
    page!(Problems, "problems.md"),
];

struct Read {
    page: Page,
    file: &'static str,
    title: String,
    blocks: Vec<Block>,
}

fn pages() -> &'static [Read] {
    static READ: OnceLock<Vec<Read>> = OnceLock::new();
    READ.get_or_init(|| {
        let read = |&(page, file, text): &(Page, &'static str, &str)| {
            let blocks = md::parse(text);
            let title = blocks.iter().find_map(|b| match b {
                Block::Heading { text, .. } => Some(md::plain(text)),
                _ => None,
            });
            let title = match page {
                // (its heading is the guide's own name)
                Page::Start => Some("Overview".to_string()),
                _ => title,
            };
            Read {
                page,
                file,
                title: title.unwrap_or_else(|| file.to_string()),
                blocks,
            }
        };
        PAGES.iter().map(read).collect()
    })
}

fn read(page: Page) -> &'static Read {
    let all = pages();
    all.iter().find(|r| r.page == page).unwrap_or(&all[0])
}

/// Where a link in `from` leads: a page and a heading on it.
fn follow(from: Page, target: &str) -> Option<Place> {
    let (file, anchor) = match target.split_once('#') {
        Some((f, a)) => (f, Some(a.to_string())),
        None => (target, None),
    };
    let page = if file.is_empty() {
        from
    } else {
        pages().iter().find(|r| r.file == file)?.page
    };
    Some(Place { page, anchor })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    page: Page,
    anchor: Option<String>,
}

/// Something found by [`search`]: the heading it's under, and its text.
struct Hit {
    place: Place,
    heading: String,
    text: String,
}

/// The parts of the guide that have every word of `query`.
fn search(query: &str) -> Vec<Hit> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut out = Vec::new();
    if words.is_empty() {
        return out;
    }
    for r in pages() {
        let mut heading = r.title.clone();
        let mut add = |heading: &str, text: String| {
            let all = format!("{heading} {text}").to_lowercase();
            if words.iter().all(|w| all.contains(w)) {
                let anchor = (heading != r.title).then(|| md::anchor(heading));
                out.push(Hit {
                    place: Place { page: r.page, anchor },
                    heading: heading.to_string(),
                    text,
                });
            }
        };
        for b in &r.blocks {
            match b {
                Block::Heading { text, .. } => heading = md::plain(text),
                Block::Paragraph(t) | Block::Item { text: t, .. } => add(&heading, md::plain(t)),
                Block::Table { rows, .. } => {
                    for row in rows {
                        let cells: Vec<String> = row.iter().map(|c| md::plain(c)).collect();
                        add(&heading, cells.join(" – "));
                    }
                }
            }
        }
    }
    // Those that say it in the text or heading first: a word may only be in the page's heading.
    out.sort_by_key(|h| !words.iter().any(|w| h.text.to_lowercase().contains(w)));
    out
}

fn request_id() -> Id {
    Id::unique("open-the-guide-at")
}

/// Open the guide at a page or topic (from anywhere: [`HelpWindow::show`] picks it up).
pub fn open(ctx: &egui::Context, at: impl Into<Topic>) {
    let at: Topic = at.into();
    ctx.data_mut(|d| d.insert_temp(request_id(), at));
    ctx.request_repaint();
}

/// A small "?" that opens the guide's page about what it's beside.
pub fn button(ui: &mut Ui, at: impl Into<Topic>) {
    let at: Topic = at.into();
    let tip = format!("Read about this in the guide: {}", read(at.page).title);
    if ui.small_button("?").on_hover_text(tip).clicked() {
        open(ui.ctx(), at);
    }
}

pub struct HelpWindow {
    pub open: bool,
    at: Place,
    /// Pages to go back to.
    back: Vec<Page>,
    /// Scroll to `at` when next drawn.
    go: bool,
    query: String,
}

impl Default for HelpWindow {
    fn default() -> Self {
        Self {
            open: false,
            at: Place {
                page: Page::Start,
                anchor: None,
            },
            back: Vec::new(),
            go: false,
            query: String::new(),
        }
    }
}

impl HelpWindow {
    fn go(&mut self, to: Place) {
        if to.page != self.at.page {
            self.back.push(self.at.page);
        }
        self.at = to;
        self.go = true;
        self.query.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if let Some(t) = ctx.data_mut(|d| d.remove_temp::<Topic>(request_id())) {
            self.go(Place {
                page: t.page,
                anchor: (!t.anchor.is_empty()).then(|| t.anchor.to_string()),
            });
            self.open = true;
        }
        if !self.open {
            return;
        }
        let screen = ctx.content_rect();
        let size = egui::vec2(
            (screen.width() - 60.0).min(920.0),
            (screen.height() * 0.8 - 60.0).max(240.0),
        );
        let mut open = self.open;
        centred(ctx, egui::Window::new("Guide"))
            .open(&mut open)
            .collapsible(false)
            .default_size(size)
            .show(ctx, |ui| {
                let nav = egui::Panel::left("guide-pages").resizable(false);
                nav.exact_size(196.0).show(ui, |ui| self.pages(ui));
                egui::CentralPanel::default().show(ui, |ui| self.page(ui));
            });
        self.open &= open;
    }

    fn pages(&mut self, ui: &mut Ui) {
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Find in the guide")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            for r in pages() {
                let here = self.query.trim().is_empty() && self.at.page == r.page;
                if ui.add(egui::Button::selectable(here, &r.title).wrap()).clicked() {
                    self.go(Place {
                        page: r.page,
                        anchor: None,
                    });
                }
            }
        });
    }

    fn page(&mut self, ui: &mut Ui) {
        if !self.query.trim().is_empty() {
            self.results(ui);
            return;
        }
        let mut to = None;
        if let Some(&page) = self.back.last()
            && ui
                .small_button(format!("← {}", read(page).title))
                .on_hover_text("Go back")
                .clicked()
        {
            self.back.pop();
            self.at = Place { page, anchor: None };
            self.go = true;
        }
        let r = read(self.at.page);
        let go = std::mem::take(&mut self.go);
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("guide", r.file))
            .auto_shrink([false, false]);
        if go && self.at.anchor.is_none() {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            // (a line of text is hard to follow when it's very long)
            ui.set_max_width(ui.available_width().min(680.0));
            let anchor = self.at.anchor.as_deref().filter(|_| go);
            to = md::show(ui, Id::unique(("guide-page", r.file)), &r.blocks, anchor);
        });
        if let Some(place) = to.and_then(|t| follow(self.at.page, &t)) {
            self.go(place);
        }
    }

    fn results(&mut self, ui: &mut Ui) {
        const MOST: usize = 40;
        let hits = search(&self.query);
        if hits.is_empty() {
            ui.weak("Nothing in the guide has all of these words.");
        }
        let mut to = None;
        egui::ScrollArea::vertical()
            .id_salt("guide-results")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for h in hits.into_iter().take(MOST) {
                    let title = &read(h.place.page).title;
                    let name = match h.heading == *title {
                        true => title.clone(),
                        false => format!("{title}: {}", h.heading),
                    };
                    if ui.link(RichText::new(name).strong()).clicked() {
                        to = Some(h.place);
                    }
                    ui.label(h.text);
                    ui.add_space(6.0);
                }
            });
        if let Some(place) = to {
            self.go(place);
        }
    }
}

#[cfg(test)]
mod tests;
