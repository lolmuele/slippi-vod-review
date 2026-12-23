//! The side panel's "Mistakes" section (9.7): the summary card, and the verdicts to go through. A click
//! on one pauses where the mistake began and opens it: the evidence (each frame a link), and buttons to
//! confirm, change or dismiss it. [`summary`] is also in the library's details panel (1.4).

use super::model::{ClassCount, GameAnalysis, Judged, Key, class_explained, class_name, counts, kind_name};
use super::{Filter, State, TabAnalysis, Which, color32, unsure};
use eframe::egui::{self, Id, RichText, Ui};
use svr_analysis::attribution::{CLASSES, DECISION, EXECUTION, SUBCATEGORIES};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::types::ReviewStatus;

/// What the user asked for that isn't the section's own business.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Pause and show this frame.
    Show(Frame),
    /// Play from here (a little before the hit).
    Watch(Frame),
    /// A marker on each of these verdicts, where it began.
    CreateMarkers(Vec<Key>),
}

/// A player as the section names them.
pub struct Named {
    pub port: u8,
    pub name: String,
    pub color: egui::Color32,
}

/// Where the replay is.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub frame: Frame,
    pub first: Frame,
    pub lead_in: Frame,
}

/// Where the section keeps the rects of its buttons in egui's temp data, so tests can click them.
pub fn button_id(section: Id, name: &str) -> Id {
    section.with(("button", name))
}

fn remember(ui: &Ui, section: Id, name: &str, r: &egui::Response) {
    ui.ctx()
        .data_mut(|d| d.insert_temp(button_id(section, name), r.rect));
}

/// Show the section; reviews and switches are applied to `t` directly.
pub fn section(
    ui: &mut Ui,
    id: Id,
    t: &mut TabAnalysis,
    players: &[Named],
    place: Option<Place>,
) -> Vec<Action> {
    let mut out = Vec::new();
    let analysis = match &t.state {
        State::Idle | State::Waiting(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Looking for mistakes…").weak());
            });
            return out;
        }
        State::Failed(_, e) => {
            ui.colored_label(ui.visuals().warn_fg_color, format!("No analysis: {e}"));
            return out;
        }
        State::Ready(_, a) => a.clone(),
    };
    if analysis.verdicts.is_empty() {
        let why = if analysis.players.len() == 2 {
            "Nobody was punished in this game."
        } else {
            "Only for games of two players."
        };
        ui.label(RichText::new(why).weak());
        return out;
    }
    if let Some(e) = &analysis.no_frame_data {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("Without your Melee disc more punishes stay unclear ({e})."),
        );
    }
    ui.weak(
        "Why each punish happened, as far as a replay shows it. Go through them with Next, and confirm each or say what it was.",
    );
    egui::CollapsingHeader::new("Summary")
        .id_salt(id.with("summary"))
        .default_open(true)
        .show(ui, |ui| {
            summary(ui, id.with("card"), &analysis, &t.judged(), players);
        });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut t.rows, "On the timeline").on_hover_text(
            "A row per player with their execution and decision mistakes, from where each began to the hit",
        );
        ui.checkbox(&mut t.notes, "Evidence in the view").on_hover_text(
            "From where a mistake began to the hit: what there is to see, and the player's controller",
        );
    });
    filters(ui, id, &mut t.filter, players);
    list(ui, id, t, place, &mut out);
    out
}

fn filters(ui: &mut Ui, id: Id, f: &mut Filter, players: &[Named]) {
    let which = |w: Which| match w {
        Which::Mistakes => "Mistakes",
        Which::Class(c) => class_name(c),
        Which::All => "Every punish",
    };
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt(id.with("which"))
            .selected_text(which(f.which))
            .show_ui(ui, |ui| {
                let classes = CLASSES.iter().map(|c| Which::Class(c.0));
                for w in [Which::Mistakes].into_iter().chain(classes).chain([Which::All]) {
                    let r = ui.selectable_value(&mut f.which, w, which(w));
                    r.on_hover_text(match w {
                        Which::Mistakes => "Execution and decision mistakes",
                        Which::Class(c) => class_explained(c),
                        Which::All => "Also those without a mistake, and the unclear ones",
                    });
                }
            });
        for p in players {
            let mut on = f.port.is_none_or(|q| q == p.port);
            let r = ui
                .toggle_value(&mut on, RichText::new(format!("P{}", p.port + 1)).color(p.color))
                .on_hover_text(format!("{}'s", p.name));
            if r.clicked() {
                // With two players: a click leaves the other one, or brings both back.
                f.port = match f.port {
                    None => players.iter().find(|q| q.port != p.port).map(|q| q.port),
                    Some(_) => None,
                };
            }
            remember(ui, id, &format!("p{}", p.port + 1), &r);
        }
        ui.checkbox(&mut f.open, "Not looked at")
            .on_hover_text("Only those you haven't confirmed, changed or dismissed yet");
    });
}

fn list(ui: &mut Ui, id: Id, t: &mut TabAnalysis, place: Option<Place>, out: &mut Vec<Action>) {
    let mut go = None;
    ui.horizontal(|ui| {
        let frame = place.map_or(Frame::MIN, |p| p.frame);
        for (name, forward) in [("Previous", false), ("Next", true)] {
            let to = t.step(forward, frame).map(|j| (j.key(), j.at()));
            let r = ui
                .add_enabled(to.is_some(), egui::Button::new(name).small())
                .on_hover_text("Go to it and open it");
            remember(ui, id, name, &r);
            if r.clicked() {
                go = to;
            }
        }
        let (seen, all) = t.progress();
        ui.label(RichText::new(format!("{seen} of {all} looked at")).weak());
    });

    let mut review = None;
    let judged = t.listed();
    if judged.is_empty() {
        ui.label(RichText::new("None of these.").weak());
    }
    // (tall enough for a screenful of rows; the panel scrolls)
    egui::ScrollArea::vertical()
        .id_salt(id.with("scroll"))
        .max_height(ui.spacing().interact_size.y * 16.0)
        .min_scrolled_height(ui.spacing().interact_size.y * 16.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, j) in judged.iter().enumerate() {
                let open = t.selected == Some(j.key());
                let r = row(ui, j, open);
                remember(ui, id, &format!("row{i}"), &r);
                if r.clicked() {
                    go = Some((j.key(), j.at()));
                }
                if open {
                    if go.is_none() && t.selected != ui.data(|d| d.get_temp(id.with("shown"))).flatten() {
                        r.scroll_to_me(None);
                    }
                    ui.indent(id.with("open"), |ui| {
                        opened(ui, id, j, place, out, &mut review);
                    });
                }
            }
        });
    let n = judged.len();
    let keys: Vec<Key> = judged.iter().map(Judged::key).collect();
    let selected = t.selected;
    ui.data_mut(|d| d.insert_temp(id.with("shown"), selected));

    ui.checkbox(&mut t.pause_markers, "Markers made here pause playback");
    let bulk = ui
        .add_enabled(n > 0, egui::Button::new(format!("Create markers for these {n}")))
        .on_hover_text("A marker where each listed mistake began, with the evidence as its note (frames that have one are skipped)");
    remember(ui, id, "bulk", &bulk);
    if bulk.clicked() {
        out.push(Action::CreateMarkers(keys));
    }
    if let Some(note) = &t.note {
        ui.label(RichText::new(note).weak());
    }

    if let Some((key, at)) = go {
        t.selected = Some(key);
        out.push(Action::Show(at));
    }
    match review {
        Some((key, Review::Confirm)) => t.confirm(key),
        Some((key, Review::Dismiss)) => t.dismiss(key),
        Some((key, Review::Reset)) => t.reset(key),
        Some((key, Review::Change(class, sub))) => t.change(key, class, sub),
        None => {}
    }
}

#[derive(Clone, Copy)]
enum Review {
    Confirm,
    Dismiss,
    Reset,
    Change(&'static str, Option<&'static str>),
}

fn row(ui: &mut Ui, j: &Judged, open: bool) -> egui::Response {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(6.0, 14.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, color32(j.class));
        let mut text = format!(
            "{}  P{}  {}",
            format_frame_time(j.at()),
            j.found.port + 1,
            j.name()
        );
        if unsure(j) {
            text.push('?');
        }
        text += match j.review {
            Some(ReviewStatus::Confirmed) => " – confirmed",
            Some(ReviewStatus::Changed) => " – changed",
            _ => "",
        };
        let mut text = RichText::new(text);
        if j.dismissed() {
            text = text.strikethrough().weak();
        }
        ui.add(egui::Button::selectable(open, text).truncate())
            .on_hover_text(super::describe(j))
    })
    .inner
}

/// The opened verdict: why, the frames that show it, and the coach's buttons.
fn opened(
    ui: &mut Ui,
    id: Id,
    j: &Judged,
    place: Option<Place>,
    out: &mut Vec<Action>,
    review: &mut Option<(Key, Review)>,
) {
    let a = j.found;
    if j.review == Some(ReviewStatus::Changed) {
        let was = kind_name(&a.class, a.subcategory.as_deref());
        ui.label(RichText::new(format!("You changed this from: {was}")).weak());
    }
    ui.label(&a.text);
    for e in &a.evidence {
        let now = place.is_some_and(|p| p.frame == e.frame);
        if ui
            .selectable_label(now, format!("{}  {}", format_frame_time(e.frame), e.note))
            .on_hover_text("Go to this frame")
            .clicked()
        {
            out.push(Action::Show(e.frame));
        }
    }
    let cost = match (a.damage > 0.0, a.stock) {
        (true, true) => format!("It cost {:.0}% and the stock.", a.damage),
        (true, false) => format!("It cost {:.0}%.", a.damage),
        (false, true) => "It cost the stock.".into(),
        (false, false) => String::new(),
    };
    if !cost.is_empty() {
        ui.label(RichText::new(cost).weak());
    }
    ui.horizontal_wrapped(|ui| {
        let mut button = |ui: &mut Ui, name: &str, hint: &str, what: Review| {
            let r = ui.small_button(name).on_hover_text(hint);
            remember(ui, id, name, &r);
            if r.clicked() {
                *review = Some((j.key(), what));
            }
        };
        if j.review.is_none() {
            button(ui, "Confirm", "That's what it was", Review::Confirm);
        }
        if !j.dismissed() {
            button(
                ui,
                "Dismiss",
                "Leave it out of the timeline and the counts",
                Review::Dismiss,
            );
        }
        if j.review.is_some() {
            button(
                ui,
                "Undo",
                "Take your verdict back: what was found stands again",
                Review::Reset,
            );
        }
        if let Some(p) = place
            && ui
                .small_button("Play")
                .on_hover_text("Watch it from a little before")
                .clicked()
        {
            out.push(Action::Watch((j.at() - p.lead_in.max(0)).max(p.first)));
        }
    });
    let r = ui.menu_button("It was something else…", |ui| {
        for (class, name) in CLASSES {
            let menu = ui.menu_button(RichText::new(name).color(color32(class)), |ui| {
                let here = SUBCATEGORIES.iter().filter(|s| s.class == class);
                for s in here {
                    if ui.button(s.name).on_hover_text(s.description).clicked() {
                        *review = Some((j.key(), Review::Change(s.class, Some(s.id))));
                        ui.close();
                    }
                }
                if ui.button(format!("Just \"{name}\"")).clicked() {
                    *review = Some((j.key(), Review::Change(class, None)));
                    ui.close();
                }
            });
            menu.response.on_hover_text(class_explained(class));
        }
    });
    r.response
        .on_hover_text("Pick what it was: that is what counts from now on");
}

/// The per-game summary: what each player was punished for, how well they punished, their habits.
pub fn summary(ui: &mut Ui, id: Id, analysis: &GameAnalysis, judged: &[Judged], players: &[Named]) {
    let ports: Vec<u8> = players.iter().map(|p| p.port).collect();
    let reports: Vec<_> = ports
        .iter()
        .map(|&p| analysis.players.iter().find(|r| r.port == p))
        .collect();
    egui::Grid::new(id)
        .num_columns(players.len() + 1)
        .striped(true)
        .spacing([12.0, 2.0])
        .show(ui, |ui| {
            ui.label("Punished for");
            for p in players {
                ui.label(RichText::new(&p.name).color(p.color).strong());
            }
            ui.end_row();
            for c in counts(judged, &ports) {
                class_rows(ui, &c);
            }
            let mut row = |name: &str, hint: &str, value: &dyn Fn(&super::model::PlayerReport) -> String| {
                ui.label(name).on_hover_text(hint);
                for r in &reports {
                    ui.label(r.map_or("–".into(), value));
                }
                ui.end_row();
            };
            row("Punishes", "Punishes they got, and how many of them took the stock", &|r| {
                format!(
                        "{} ({} {})",
                        r.punishes,
                        r.kills,
                        if r.kills == 1 { "kill" } else { "kills" }
                    )
            });
            row("Damage per punish", "On average", &|r| match r.punishes {
                0 => "–".into(),
                n => format!("{:.0}%", r.damage / f64::from(n)),
            });
            row(
                "Dropped punishes",
                "Stopped while the opponent was still in a bad spot: a missed tech, helpless offstage, a missed regrab",
                &|r| r.dropped.to_string(),
            );
            row(
                "No DI",
                "Hits where DI would plausibly have saved the stock or escaped the combo, and the stick was left alone",
                &|r| r.no_di.to_string(),
            );
            row("Wrong DI", "The same, with DI held the wrong way", &|r| {
                r.wrong_di.to_string()
            });
        });
    for (p, r) in players.iter().zip(&reports) {
        for h in r.iter().flat_map(|r| &r.habits) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("P{}", p.port + 1)).color(p.color));
                let punished = match h.punished {
                    0 => String::new(),
                    n => format!(", punished {n}×"),
                };
                ui.label(format!(
                    "{}: {} {} of {} times{punished}",
                    h.situation, h.option, h.count, h.total
                ));
            });
        }
    }
}

fn class_rows(ui: &mut Ui, c: &ClassCount) {
    if c.total.iter().all(|&n| n == 0) {
        return;
    }
    let mistake = [EXECUTION, DECISION].contains(&c.class);
    let text = RichText::new(c.name).color(color32(c.class));
    ui.label(if mistake { text.strong() } else { text })
        .on_hover_text(class_explained(c.class));
    for n in &c.total {
        let n = RichText::new(n.to_string());
        ui.label(if mistake { n.strong() } else { n });
    }
    ui.end_row();
    // The kinds of the mistakes only: the rest is there to show how many weren't.
    for (name, n) in c.kinds.iter().filter(|_| mistake) {
        ui.label(RichText::new(format!("    {name}")).small());
        for n in n {
            ui.label(RichText::new(n.to_string()).small());
        }
        ui.end_row();
    }
}
