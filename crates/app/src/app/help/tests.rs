//! What keeps the guide true: its links, keys, events and kinds of mistakes are checked against the app.

use super::*;
use crate::app::keybinds::commands::{COMMANDS, CommandId};
use md::{Span, Text, plain};
use svr_analysis::attribution::{CLASSES, SUBCATEGORIES};
use svr_analysis::events::EVENT_TYPES;

fn texts(blocks: &[Block]) -> Vec<&Text> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Heading { text, .. } | Block::Paragraph(text) | Block::Item { text, .. } => out.push(text),
            Block::Table { head, rows } => {
                out.extend(head);
                out.extend(rows.iter().flatten());
            }
        }
    }
    out
}

fn spans(page: Page) -> Vec<&'static Span> {
    texts(&read(page).blocks).into_iter().flatten().collect()
}

/// The first cells of the page's table rows.
fn first_cells(page: Page) -> Vec<String> {
    let mut out = Vec::new();
    for b in &read(page).blocks {
        if let Block::Table { rows, .. } = b {
            out.extend(rows.iter().filter_map(|r| r.first()).map(|c| plain(c)));
        }
    }
    out
}

#[test]
fn every_page_is_built_in() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|f| f.ends_with(".md"))
        .collect();
    files.sort();
    let mut known: Vec<_> = PAGES.iter().map(|p| p.1.to_string()).collect();
    known.sort();
    assert_eq!(files, known);
}

#[test]
fn links_lead_somewhere() {
    for r in pages() {
        let links: Vec<_> = spans(r.page).iter().filter_map(|s| s.link.as_deref()).collect();
        for l in links {
            if l.starts_with("https://") {
                continue;
            }
            let to = follow(r.page, l).unwrap_or_else(|| panic!("{}: {l}", r.file));
            if let Some(a) = to.anchor {
                let found = read(to.page)
                    .blocks
                    .iter()
                    .any(|b| matches!(b, Block::Heading { text, .. } if md::anchor(&plain(text)) == a));
                assert!(found, "{}: no heading for {l}", r.file);
            }
        }
    }
    for t in TOPICS {
        let mut blocks = read(t.page).blocks.iter();
        let found =
            blocks.any(|b| matches!(b, Block::Heading { text, .. } if md::anchor(&plain(text)) == t.anchor));
        assert!(found, "{t:?}");
    }
    // Every page is linked from the first.
    let from_start: Vec<_> = spans(Page::Start)
        .iter()
        .filter_map(|s| follow(Page::Start, s.link.as_deref()?))
        .map(|p| p.page)
        .collect();
    for r in pages().iter().skip(1) {
        assert!(from_start.contains(&r.page), "{}", r.file);
    }
}

#[test]
fn only_the_markdown_that_is_drawn_is_used() {
    for (_, file, text) in PAGES {
        for line in text.lines() {
            let t = line.trim_start();
            let bad = t.starts_with("```") || t.starts_with('>') || t.starts_with('<') || t.starts_with("* ");
            assert!(!bad, "{file}: {line}");
            assert_eq!(
                line.matches("**").count() % 2,
                0,
                "{file}: bold over two lines: {line}"
            );
            assert_eq!(
                line.matches('`').count() % 2,
                0,
                "{file}: code over two lines: {line}"
            );
        }
    }
}

#[test]
fn every_command_has_its_default_key_in_the_guide() {
    let codes: Vec<_> = spans(Page::Settings)
        .into_iter()
        .filter(|s| s.code)
        .map(|s| s.text.as_str())
        .collect();
    let mut defaults = Vec::new();
    for d in COMMANDS {
        let Some(k) = d.default.map(|k| k.label()) else {
            continue;
        };
        // (the tools are listed as "1 to 7")
        let tool = matches!(k.as_str(), "2" | "3" | "4" | "5" | "6");
        assert!(tool || codes.contains(&k.as_str()), "{} ({k}) is missing", d.id);
        defaults.push(k);
    }
    // And no key that does nothing: those of the tables.
    for b in &read(Page::Settings).blocks {
        if let Block::Table { head, rows } = b
            && plain(&head[0]) == "Key"
        {
            for s in rows.iter().flat_map(|r| &r[0]).filter(|s| s.code) {
                assert!(defaults.contains(&s.text), "{} isn't a key of the app", s.text);
            }
        }
    }
}

#[test]
fn keys_beside_a_text_are_the_commands_keys() {
    let key = |c: CommandId| c.def().default.unwrap().label();
    for (page, c) in [
        (Page::Notes, CommandId::ToggleDrawMode),
        (Page::Notes, CommandId::AddMarker),
        (Page::Notes, CommandId::BindDrawings),
        (Page::Notes, CommandId::Presentation),
        (Page::Notes, CommandId::ToggleDrawings),
        (Page::Events, CommandId::NextEvent),
        (Page::Dolphin, CommandId::TakeOver),
        (Page::Watching, CommandId::SwitchSource),
        (Page::Watching, CommandId::Fullscreen),
        (Page::Sessions, CommandId::SaveSession),
        (Page::Sessions, CommandId::OpenSession),
        (Page::FirstSteps, CommandId::TogglePlay),
        (Page::Start, CommandId::Help),
    ] {
        let k = key(c);
        assert!(
            spans(page).iter().any(|s| s.code && s.text == k),
            "{page:?} doesn't name {k} for {c:?}"
        );
    }
}

#[test]
fn every_event_and_mistake_is_explained() {
    let events = first_cells(Page::Events);
    for t in &EVENT_TYPES {
        assert!(events.iter().any(|e| e == t.name), "{}", t.name);
    }
    let mut mistakes = first_cells(Page::Mistakes);
    let bold = spans(Page::Mistakes).into_iter().filter(|s| s.bold);
    mistakes.extend(bold.map(|s| s.text.clone()));
    for (_, name) in CLASSES {
        assert!(mistakes.iter().any(|m| m == name), "{name}");
    }
    for s in &SUBCATEGORIES {
        assert!(mistakes.iter().any(|m| m == s.name), "{}", s.name);
    }
}

#[test]
fn search_finds_every_word() {
    assert!(search("").is_empty());
    assert!(search("zzzz").is_empty());
    let hits = search("gamecube ADAPTER");
    assert!(hits.iter().any(|h| h.place.page == Page::Problems));
    for h in &hits {
        let all = format!("{} {}", h.heading, h.text).to_lowercase();
        assert!(all.contains("gamecube") && all.contains("adapter"));
    }
}

#[test]
fn the_window_shows_every_page_and_goes_back() {
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::app::fonts::fonts());
    let mut w = HelpWindow::default();
    let frame = |w: &mut HelpWindow| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024.0, 640.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| w.show(ui.ctx()));
        out.textures_delta.clear();
    };
    frame(&mut w);
    assert!(!w.open);
    for r in pages() {
        open(&ctx, r.page);
        frame(&mut w);
        frame(&mut w);
        assert!(w.open);
        assert_eq!(w.at.page, r.page);
    }
    assert_eq!(w.back.len(), PAGES.len() - 1);
    w.query = "marker".into();
    frame(&mut w);
    // Every character of the guide can be drawn.
    for (_, file, text) in PAGES {
        for c in text.chars().filter(|c| !c.is_whitespace()) {
            for font in [egui::FontId::proportional(14.0), egui::FontId::monospace(14.0)] {
                assert!(ctx.fonts_mut(|f| f.has_glyph(&font, c)), "{file}: {c}");
            }
        }
    }
}
