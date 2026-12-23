//! A report as a page of its own: one HTML file without anything to load, to send to the student. It opens in
//! any browser and prints (or saves as PDF) with the examples unfolded. It has no paths of the coach's computer.

use super::worker::Finished;
use std::fmt::Write;
use svr_analysis::report::{Moment, Report, Row, Trend};
use svr_core::consts::format_frame_time;

/// Examples written out per row; the row says how many there are.
const EXAMPLES: usize = 12;

/// Text as HTML: names come from the replays, which anybody can have made.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            c => out.push(c),
        }
    }
    out
}

const STYLE: &str = "\
:root{color-scheme:light dark;--bg:#fff;--ink:#191919;--soft:#666;--line:#ddd;--mark:#257de0}\
@media(prefers-color-scheme:dark){:root{--bg:#191919;--ink:#efefef;--soft:#a5a5a5;--line:#3a3a3a;--mark:#4a94ea}}\
body{background:var(--bg);color:var(--ink);font:15px/1.45 system-ui,sans-serif;max-width:60rem;margin:2rem auto;padding:0 1rem}\
h1{font-size:1.6rem;margin:0}h2{font-size:1.15rem;margin:2rem 0 .1rem}p{margin:.2rem 0 .7rem;color:var(--soft)}\
table{border-collapse:collapse;width:100%}th,td{text-align:left;padding:.25rem .8rem .25rem 0;border-bottom:1px solid var(--line);vertical-align:top}\
th{font-weight:500;color:var(--soft)}td:not(:first-child){font-variant-numeric:tabular-nums;white-space:nowrap}\
tr.part td:first-child{padding-left:1.4rem}tr.whole td{font-weight:600}tr details{font-weight:400}\
summary{cursor:pointer}ul{margin:.3rem 0 .4rem;padding-left:1.1rem;color:var(--soft);font-size:.9em;font-weight:400}\
.charts{display:grid;grid-template-columns:repeat(auto-fit,minmax(16rem,1fr));gap:1rem 2rem}\
figure{margin:0}figcaption{font-size:.9em}svg{width:100%;height:auto;display:block}\
svg text{fill:var(--soft);font-size:11px}@media print{body{margin:0;max-width:none}tr{break-inside:avoid}}";

/// Unfolds every example for printing.
const SCRIPT: &str =
    "addEventListener('beforeprint',()=>document.querySelectorAll('details').forEach(d=>d.open=true))";

pub fn page(f: &Finished) -> String {
    let r = &f.report;
    let title = format!("{} – report on {} games", esc(&f.player), r.games.len());
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{title}</title><style>{STYLE}</style></head><body>\n<h1>{title}</h1>\n"
    );
    if let (Some(a), Some(b)) = (r.games.first(), r.games.last()) {
        let _ = writeln!(out, "<p>From {} to {}.</p>", esc(&a.label), esc(&b.label));
    }
    let charts: String = r.trends.iter().map(|t| chart(r, t)).collect();
    if !charts.is_empty() {
        let _ = writeln!(
            out,
            "<h2>From game to game</h2><p>{}</p><div class=\"charts\">{charts}</div>",
            super::trend::ABOUT
        );
    }
    for s in &r.sections {
        let _ = writeln!(
            out,
            "<h2>{}</h2><p>{}</p><table><thead><tr><th></th>",
            s.title,
            esc(s.about)
        );
        for c in &s.columns {
            let _ = write!(out, "<th>{}</th>", esc(c));
        }
        out += "</tr></thead><tbody>\n";
        for row in &s.rows {
            let class = if row.part { "part" } else { "whole" };
            let _ = write!(out, "<tr class=\"{class}\"><td>{}</td>", name(r, row));
            for c in &row.cells {
                let _ = write!(out, "<td>{}</td>", esc(c));
            }
            out += "</tr>\n";
        }
        out += "</tbody></table>\n";
    }
    let _ = writeln!(
        out,
        "<p>Made with slippi-vod-review. The app's verdicts are suggestions, not facts.</p><script>{SCRIPT}</script></body></html>"
    );
    out
}

fn name(r: &Report, row: &Row) -> String {
    let mut out = format!("<details><summary>{}</summary>", esc(&row.name));
    if !row.hint.is_empty() {
        let _ = write!(out, "<p>{}</p>", esc(&row.hint));
    }
    out += "<ul>";
    let n = row.moments.len();
    // The newest say most about how the player plays now.
    for m in row.moments.iter().rev().take(EXAMPLES) {
        let _ = write!(out, "<li>{}</li>", esc(&where_at(r, m)));
    }
    if n > EXAMPLES {
        let _ = write!(out, "<li>and {} earlier ones</li>", n - EXAMPLES);
    }
    out + "</ul></details>"
}

/// `2026-12-01 20:14 vs Marth, 1:04.24: Fox missed …`
pub fn where_at(r: &Report, m: &Moment) -> String {
    let game = r.games.get(m.game).map_or("", |g| g.label.as_str());
    if m.text.is_empty() {
        return game.to_string();
    }
    format!("{game}, {}: {}", format_frame_time(m.frame), m.text)
}

fn chart(r: &Report, t: &Trend) -> String {
    const W: f64 = 320.0;
    const H: f64 = 90.0;
    let Some(plot) = super::trend::Plot::new(t) else {
        return String::new();
    };
    let at = |(x, y): (f64, f64)| (8.0 + x * (W - 56.0), 14.0 + (1.0 - y) * (H - 28.0));
    let mut out = format!(
        "<figure><figcaption>{}</figcaption><svg viewBox=\"0 0 {W} {H}\" role=\"img\" aria-label=\"{}, by game\">\
         <line x1=\"8\" x2=\"{}\" y1=\"{}\" y2=\"{}\" stroke=\"var(--line)\"/>",
        esc(t.name),
        esc(t.name),
        W - 48.0,
        H - 14.0,
        H - 14.0
    );
    let line: Vec<String> = plot
        .line
        .iter()
        .map(|&p| at(p))
        .map(|(x, y)| format!("{x:.1},{y:.1}"))
        .collect();
    let _ = write!(
        out,
        "<polyline points=\"{}\" fill=\"none\" stroke=\"var(--mark)\" stroke-width=\"2\" stroke-linejoin=\"round\"/>",
        line.join(" ")
    );
    for d in &plot.dots {
        let (x, y) = at(d.at);
        let game = r.games.get(d.game).map_or("", |g| g.label.as_str());
        let _ = write!(
            out,
            "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"2.5\" fill=\"var(--mark)\" fill-opacity=\".4\"/>\
             <circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"8\" fill=\"transparent\"><title>{}: {}</title></circle>",
            esc(game),
            esc(&d.label)
        );
    }
    if let Some(&end) = plot.line.last() {
        let (x, y) = at(end);
        let _ = write!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\">{}</text>",
            x + 6.0,
            y + 4.0,
            esc(&plot.last)
        );
    }
    out + "</svg></figure>"
}
