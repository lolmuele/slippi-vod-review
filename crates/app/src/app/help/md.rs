//! The part of markdown the guide's pages use, read into blocks and drawn with egui: headings,
//! paragraphs, lists, tables, `code` (keys), **bold** and links. Pictures are left out (they are for
//! the pages on GitHub). A test keeps other syntax out of the pages.

use eframe::egui::{self, RichText, Ui};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub code: bool,
    pub link: Option<String>,
}

pub type Text = Vec<Span>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: usize,
        text: Text,
    },
    Paragraph(Text),
    /// `mark` is "•" or "1."
    Item {
        mark: String,
        text: Text,
    },
    Table {
        head: Vec<Text>,
        rows: Vec<Vec<Text>>,
    },
}

/// The words of a text, without their style.
pub fn plain(text: &[Span]) -> String {
    text.iter().map(|s| s.text.as_str()).collect()
}

/// The anchor GitHub gives a heading: `## The report` is `#the-report`.
pub fn anchor(heading: &str) -> String {
    let kept = heading
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    kept.collect::<String>().trim().to_lowercase().replace(' ', "-")
}

pub fn parse(source: &str) -> Vec<Block> {
    let mut out = Vec::new();
    // The paragraph or list item being read, and its mark.
    let mut open: Option<(Option<String>, String)> = None;
    let close = |open: &mut Option<(Option<String>, String)>, out: &mut Vec<Block>| {
        if let Some((mark, text)) = open.take() {
            let text = spans(&text);
            out.push(match mark {
                Some(mark) => Block::Item { mark, text },
                None => Block::Paragraph(text),
            });
        }
    };
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("![") {
            close(&mut open, &mut out);
        } else if t.starts_with('#') {
            close(&mut open, &mut out);
            let level = t.chars().take_while(|&c| c == '#').count();
            out.push(Block::Heading {
                level,
                text: spans(t[level..].trim()),
            });
        } else if t.starts_with('|') {
            close(&mut open, &mut out);
            let head = cells(t);
            let mut rows = Vec::new();
            while let Some(row) = lines.next_if(|l| l.trim().starts_with('|')) {
                let row = row.trim();
                if !row.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                    rows.push(cells(row));
                }
            }
            out.push(Block::Table { head, rows });
        } else if let Some((mark, rest)) = item(t) {
            close(&mut open, &mut out);
            open = Some((Some(mark), rest.to_string()));
        } else {
            match &mut open {
                Some((_, text)) => {
                    text.push(' ');
                    text.push_str(t);
                }
                None => open = Some((None, t.to_string())),
            }
        }
    }
    close(&mut open, &mut out);
    out
}

/// `- text` or `1. text`.
fn item(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix("- ") {
        return Some(("•".into(), rest));
    }
    let (number, rest) = line.split_once(". ")?;
    let digits = (1..=2).contains(&number.len()) && number.chars().all(|c| c.is_ascii_digit());
    digits.then(|| (format!("{number}."), rest))
}

fn cells(row: &str) -> Vec<Text> {
    let row = row.strip_prefix('|').unwrap_or(row);
    let row = row.strip_suffix('|').unwrap_or(row);
    row.split('|').map(|c| spans(c.trim())).collect()
}

fn spans(text: &str) -> Text {
    let mut out: Text = Vec::new();
    let mut bold = false;
    let mut rest = text;
    let push = |out: &mut Text, text: &str, bold: bool, code: bool, link: Option<&str>| {
        if !text.is_empty() {
            out.push(Span {
                text: text.to_string(),
                bold,
                code,
                link: link.map(String::from),
            });
        }
    };
    while !rest.is_empty() {
        let at = rest.find(['`', '*', '[']).unwrap_or(rest.len());
        let (before, from) = rest.split_at(at);
        push(&mut out, before, bold, false, None);
        if let Some(code) = from.strip_prefix('`')
            && let Some((code, after)) = code.split_once('`')
        {
            push(&mut out, code, bold, true, None);
            rest = after;
        } else if let Some(after) = from.strip_prefix("**") {
            bold = !bold;
            rest = after;
        } else if let Some((label, after)) = from.strip_prefix('[').and_then(|l| l.split_once("]("))
            && let Some((target, after)) = after.split_once(')')
        {
            push(&mut out, label, bold, false, Some(target));
            rest = after;
        } else {
            let mut chars = from.chars();
            if let Some(c) = chars.next() {
                push(&mut out, &c.to_string(), bold, false, None);
            }
            rest = chars.as_str();
        }
    }
    out
}

/// Draw the blocks; returns the link clicked, if any. `to` scrolls the heading with that anchor to
/// the top.
pub fn show(ui: &mut Ui, id: egui::Id, blocks: &[Block], to: Option<&str>) -> Option<String> {
    let mut clicked = None;
    for (i, b) in blocks.iter().enumerate() {
        match b {
            Block::Heading { level, text } => {
                ui.add_space(if i == 0 { 0.0 } else { 10.0 });
                let words = plain(text);
                let size = [22.0, 18.0, 15.5].get(level.saturating_sub(1)).unwrap_or(&15.0);
                let r = ui.label(RichText::new(&words).size(*size).strong());
                if to.is_some_and(|a| a == anchor(&words)) {
                    r.scroll_to_me(Some(egui::Align::TOP));
                }
                ui.add_space(3.0);
            }
            Block::Paragraph(text) => {
                line(ui, text, &mut clicked);
                ui.add_space(5.0);
            }
            Block::Item { mark, text } => {
                ui.horizontal_top(|ui| {
                    ui.add_space(8.0);
                    ui.label(mark);
                    ui.vertical(|ui| line(ui, text, &mut clicked));
                });
                if !matches!(blocks.get(i + 1), Some(Block::Item { .. })) {
                    ui.add_space(5.0);
                }
            }
            Block::Table { head, rows } => {
                table(ui, id.with(i), head, rows, &mut clicked);
                ui.add_space(8.0);
            }
        }
    }
    clicked
}

fn line(ui: &mut Ui, text: &[Span], clicked: &mut Option<String>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for s in text {
            let mut t = RichText::new(&s.text);
            if s.bold {
                t = t.strong();
            }
            if s.code {
                t = t.code().strong();
            }
            match &s.link {
                Some(url) if url.starts_with("https://") => {
                    ui.hyperlink_to(t, url);
                }
                Some(target) => {
                    if ui.link(t).clicked() {
                        *clicked = Some(target.clone());
                    }
                }
                None => {
                    ui.label(t);
                }
            }
        }
    });
}

/// Column widths for what each needs, in `room`: the narrow ones get what they need, the wide ones
/// share the rest.
fn widths(needs: &[f32], room: f32) -> Vec<f32> {
    let mut out = vec![None; needs.len()];
    let mut left = room.max(0.0);
    loop {
        let open = out.iter().filter(|w| w.is_none()).count();
        if open == 0 {
            break;
        }
        let share = left / open as f32;
        let mut fitted = false;
        for (w, &need) in out.iter_mut().zip(needs) {
            if w.is_none() && need <= share {
                *w = Some(need);
                left -= need;
                fitted = true;
            }
        }
        if !fitted {
            for w in out.iter_mut().filter(|w| w.is_none()) {
                *w = Some(share);
            }
        }
    }
    out.into_iter().flatten().collect()
}

fn table(ui: &mut Ui, id: egui::Id, head: &[Text], rows: &[Vec<Text>], clicked: &mut Option<String>) {
    const GAP: f32 = 14.0;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let need = |c: usize| {
        let all = std::iter::once(head).chain(rows.iter().map(Vec::as_slice));
        let texts = all.filter_map(|r| r.get(c)).map(|t| plain(t));
        texts
            .map(|t| {
                let g = ui
                    .painter()
                    .layout_no_wrap(t, font.clone(), egui::Color32::PLACEHOLDER);
                g.size().x * 1.12 + 4.0 // (bold and code are wider)
            })
            .fold(0.0, f32::max)
    };
    let needs: Vec<f32> = (0..head.len()).map(need).collect();
    let room = ui.available_width() - GAP * (head.len().saturating_sub(1)) as f32 - 4.0;
    let widths = widths(&needs, room);
    let mut row = |ui: &mut Ui, cells: &[Text], strong: bool| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (c, &w) in cells.iter().zip(&widths) {
                ui.vertical(|ui| {
                    ui.set_width(w);
                    if strong {
                        ui.strong(plain(c));
                    } else {
                        line(ui, c, clicked);
                    }
                });
            }
        });
    };
    ui.push_id(id, |ui| {
        if head.iter().any(|c| !c.is_empty()) {
            row(ui, head, true);
        }
        ui.add(egui::Separator::default().spacing(4.0));
        for (i, r) in rows.iter().enumerate() {
            if i > 0 {
                ui.add(egui::Separator::default().spacing(3.0));
            }
            row(ui, r, false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_guide_uses() {
        let text = "# Title\n\nOne `Ctrl+S` and\n**two *x** [three](a.md#b).\n\n- a\n  more\n- b\n1. c\n\n| K | V |\n|---|---|\n| `[` | x |\n![pic](p.png)\n";
        let b = parse(text);
        assert_eq!(b.len(), 6, "{b:#?}");
        assert!(matches!(&b[0], Block::Heading { level: 1, text } if plain(text) == "Title"));
        let Block::Paragraph(p) = &b[1] else { panic!() };
        assert_eq!(plain(p), "One Ctrl+S and two *x three.");
        assert!(p[1].code && !p[0].code);
        assert!(p.iter().any(|s| s.bold && s.text == "two "));
        assert!(p.iter().any(|s| s.link.as_deref() == Some("a.md#b")));
        assert!(matches!(&b[2], Block::Item { mark, text } if mark == "•" && plain(text) == "a more"));
        assert!(matches!(&b[4], Block::Item { mark, .. } if mark == "1."));
        let Block::Table { head, rows } = &b[5] else {
            panic!()
        };
        assert_eq!((head.len(), rows.len()), (2, 1));
        assert_eq!(plain(&rows[0][0]), "[");
    }

    #[test]
    fn odd_text_is_kept_as_it_is() {
        for t in ["a [b", "a ` b", "[x](y", "*", "é [ü] ß"] {
            let Block::Paragraph(p) = &parse(t)[0] else {
                panic!()
            };
            assert_eq!(plain(p), t);
        }
    }

    #[test]
    fn anchors_are_githubs() {
        assert_eq!(anchor("The report"), "the-report");
        assert_eq!(anchor("2D, 3D and HQ video"), "2d-3d-and-hq-video");
        assert_eq!(anchor("It says my disc is wrong!"), "it-says-my-disc-is-wrong");
    }

    #[test]
    fn narrow_columns_get_what_they_need() {
        assert_eq!(widths(&[50.0, 500.0], 300.0), [50.0, 250.0]);
        assert_eq!(widths(&[50.0, 60.0], 300.0), [50.0, 60.0]);
        assert_eq!(widths(&[400.0, 500.0], 300.0), [150.0, 150.0]);
        assert_eq!(widths(&[400.0, 500.0, 10.0], 310.0), [150.0, 150.0, 10.0]);
    }
}
