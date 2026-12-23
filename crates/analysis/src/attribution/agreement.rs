//! How often the verdicts agree with the coach (plan step 9.9): what the rules say now, next to the
//! reviews saved in a session (9.7).
//!
//! Only what was reviewed counts, and the coach saw the app's answer before giving theirs, so the numbers
//! lean towards agreement. The coverage per class says how much of each class was looked at.

use super::{Attribution, CLASSES, Confidence, UNCLEAR};
use std::collections::BTreeMap;
use svr_core::types::{ReviewStatus, VerdictReview};

/// What came of one reviewed verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The same class and, where the coach named one, the same subcategory.
    Same,
    /// The right class, another subcategory.
    SameClass,
    Wrong,
    /// The app didn't say (`unclear`), the coach did.
    Undecided,
    /// The coach can't say either: neither right nor wrong.
    CoachUnclear,
}

pub fn outcome(found: &Attribution, review: &VerdictReview) -> Outcome {
    if review.class == UNCLEAR {
        Outcome::CoachUnclear
    } else if found.class == UNCLEAR {
        Outcome::Undecided
    } else if found.class != review.class {
        Outcome::Wrong
    } else if review.subcategory.is_none() || review.subcategory == found.subcategory {
        Outcome::Same
    } else {
        Outcome::SameClass
    }
}

/// Decided verdicts the coach reviewed, and how many of them were right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub reviewed: u32,
    pub class: u32,
    pub subcategory: u32,
}

impl Tally {
    fn add(&mut self, o: Outcome) {
        self.reviewed += 1;
        self.class += u32::from(o != Outcome::Wrong);
        self.subcategory += u32::from(o == Outcome::Same);
    }
}

/// `class/subcategory`, or the class alone.
type Kind = String;

/// The comparison over any number of games.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agreement {
    pub all: Tally,
    /// By what the app found.
    pub by_kind: BTreeMap<Kind, Tally>,
    pub by_confidence: BTreeMap<Confidence, Tally>,
    /// What the app found and what the coach said, where these differ (an `unclear` of the app's too).
    pub differences: BTreeMap<(Kind, Kind), u32>,
    /// The app said `unclear`, the coach knew.
    pub undecided: u32,
    pub coach_unclear: u32,
    /// Dismissed: not worth mentioning, which says nothing about right or wrong.
    pub dismissed: u32,
    /// Reviews of punishes the rules don't find (any more).
    pub not_found: u32,
    /// Per class of what the app found: how many there were, and how many were confirmed or changed.
    pub coverage: BTreeMap<String, (u32, u32)>,
}

fn kind(class: &str, sub: Option<&str>) -> Kind {
    sub.map_or(class.to_string(), |s| format!("{class}/{s}"))
}

impl Agreement {
    /// Add a game: everything the rules found in it, and its reviews.
    pub fn add(&mut self, verdicts: &[Attribution], reviews: &[VerdictReview]) {
        for v in verdicts {
            self.coverage.entry(v.class.clone()).or_default().0 += 1;
        }
        for r in reviews {
            let Some(v) = verdicts.iter().find(|v| (v.frame, v.port) == (r.frame, r.port)) else {
                self.not_found += 1;
                continue;
            };
            if r.status == ReviewStatus::Dismissed {
                self.dismissed += 1;
                continue;
            }
            self.coverage.entry(v.class.clone()).or_default().1 += 1;
            let found = kind(&v.class, v.subcategory.as_deref());
            let o = outcome(v, r);
            match o {
                Outcome::Undecided => self.undecided += 1,
                Outcome::CoachUnclear => self.coach_unclear += 1,
                _ => {
                    self.all.add(o);
                    self.by_kind.entry(found.clone()).or_default().add(o);
                    self.by_confidence.entry(v.confidence).or_default().add(o);
                }
            }
            let said = kind(&r.class, r.subcategory.as_deref());
            if o != Outcome::Same && said != found {
                *self.differences.entry((found, said)).or_default() += 1;
            }
        }
    }
}

fn share(n: u32, of: u32) -> String {
    if of == 0 {
        return "-".into();
    }
    format!("{:.0}% ({n} of {of})", f64::from(n) * 100.0 / f64::from(of))
}

impl std::fmt::Display for Agreement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let line = |f: &mut std::fmt::Formatter<'_>, name: &str, t: &Tally| {
            let (class, sub) = (share(t.class, t.reviewed), share(t.subcategory, t.reviewed));
            writeln!(f, "  {name:<36} class {class:<18} exactly {sub}")
        };
        line(f, "All decided verdicts", &self.all)?;
        writeln!(f, "\nBy what the app said:")?;
        for (k, t) in &self.by_kind {
            line(f, k, t)?;
        }
        writeln!(f, "\nBy how sure it was:")?;
        for (c, t) in self.by_confidence.iter().rev() {
            line(f, &format!("{c:?}"), t)?;
        }
        if !self.differences.is_empty() {
            writeln!(f, "\nWhere you said something else:")?;
            let mut d: Vec<_> = self.differences.iter().collect();
            d.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
            for ((found, said), n) in d {
                writeln!(f, "  {n:>3}x  app: {found:<32} you: {said}")?;
            }
        }
        writeln!(f, "\nLooked at, of all it found:")?;
        for (class, _) in CLASSES {
            if let Some(&(all, seen)) = self.coverage.get(class) {
                writeln!(f, "  {class:<12} {}", share(seen, all))?;
            }
        }
        writeln!(
            f,
            "\nNot counted as right or wrong: {} the app left unclear and you didn't, {} unclear to you, \
             {} dismissed, {} it doesn't find any more.",
            self.undecided, self.coach_unclear, self.dismissed, self.not_found
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(frame: i32, class: &str, sub: Option<&str>, confidence: Confidence) -> Attribution {
        Attribution {
            event: None,
            frame,
            port: 0,
            by: Some(1),
            damage: 0.0,
            stock: false,
            class: class.into(),
            subcategory: sub.map(Into::into),
            mistake_frame: None,
            evidence: Vec::new(),
            confidence,
            text: String::new(),
        }
    }

    fn said(frame: i32, status: ReviewStatus, class: &str, sub: Option<&str>) -> VerdictReview {
        VerdictReview {
            frame,
            port: 0,
            status,
            class: class.into(),
            subcategory: sub.map(Into::into),
        }
    }

    #[test]
    fn compares_every_reviewed_verdict_once() {
        use Confidence::{High, Low};
        use ReviewStatus::{Changed, Confirmed, Dismissed};
        let verdicts = [
            found(1, "execution", Some("missed-tech"), High),
            found(2, "decision", Some("whiffed-move"), High),
            found(3, "decision", Some("whiffed-move"), Low),
            found(4, "unclear", None, Low),
            found(5, "outplayed", None, Low),
            found(6, "decision", Some("held-shield"), Low),
            found(7, "decision", Some("held-shield"), Low),
        ];
        let mut a = Agreement::default();
        a.add(
            &verdicts,
            &[
                said(1, Confirmed, "execution", Some("missed-tech")),
                said(2, Changed, "decision", Some("unsafe-on-shield")),
                said(3, Changed, "outplayed", None),
                said(4, Changed, "decision", None),
                said(5, Changed, "unclear", None),
                said(6, Dismissed, "decision", Some("held-shield")),
                said(99, Confirmed, "decision", None),
            ],
        );
        let t = |reviewed, class, subcategory| Tally {
            reviewed,
            class,
            subcategory,
        };
        assert_eq!(a.all, t(3, 2, 1));
        assert_eq!(a.by_kind["decision/whiffed-move"], t(2, 1, 0));
        assert_eq!(a.by_confidence[&High], t(2, 2, 1));
        assert_eq!(a.by_confidence[&Low], t(1, 0, 0));
        assert_eq!(
            (a.undecided, a.coach_unclear, a.dismissed, a.not_found),
            (1, 1, 1, 1)
        );
        assert_eq!(a.coverage["decision"], (4, 2));
        assert_eq!(a.differences.len(), 4);
        let text = a.to_string();
        assert!(text.contains("67% (2 of 3)"), "{text}");
    }

    #[test]
    fn another_player_on_the_same_frame_is_another_punish() {
        let mut review = said(1, ReviewStatus::Confirmed, "decision", None);
        review.port = 1;
        let mut a = Agreement::default();
        a.add(&[found(1, "decision", None, Confidence::Low)], &[review]);
        assert_eq!((a.not_found, a.all.reviewed), (1, 0));
    }

    #[test]
    fn nothing_reviewed_is_no_percentage() {
        let text = Agreement::default().to_string();
        assert!(!text.contains('%') && !text.contains("NaN"), "{text}");
    }
}
