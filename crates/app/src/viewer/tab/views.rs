//! Which view a tab shows: 2D, 3D or the HQ video (11.2). A tab wants one; when that can't be shown
//! (no disc, no video yet) it shows the best one that can, and goes to the wanted one once it can.

use super::ViewerTab;
use crate::viewer::sources::threed::{self, ThreeDSource};
use crate::viewer::sources::video::VideoSource;
use std::time::{Duration, Instant};
use svr_core::msg::RenderState;
use svr_core::settings::{Settings, SidePage};
use svr_core::types::SourceKind;

/// The views in the order the switch shows them and `V` goes through them.
pub const VIEWS: [SourceKind; 3] = [SourceKind::TwoD, SourceKind::ThreeD, SourceKind::Video];

/// How long a note over the view stays up.
const NOTE: Duration = Duration::from_millis(3500);

const NO_VIDEO: &str = "No HQ video of this replay yet: \"Make HQ video\" in the top bar makes one";
const NO_DISC: &str = "The 3D view needs your Melee disc: choose it under Settings > Melee disc and Dolphin";

pub fn view_name(v: SourceKind) -> &'static str {
    match v {
        SourceKind::TwoD => "2D",
        SourceKind::ThreeD => "3D",
        SourceKind::Video => "HQ video",
    }
}

/// What the viewer remembers from one tab to the next (kept in the settings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewerPrefs {
    /// The view last switched to; `None` = never switched: 3D when there is a disc.
    pub view: Option<SourceKind>,
    pub page: SidePage,
    /// The first tips were put away.
    pub tips_done: bool,
}

impl ViewerPrefs {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            view: s.viewer_view,
            page: s.viewer_page,
            tips_done: s.viewer_tips_done,
        }
    }

    pub fn store(self, s: &mut Settings) {
        s.viewer_view = self.view;
        s.viewer_page = self.page;
        s.viewer_tips_done = self.tips_done;
    }
}

/// The view to show when `wanted` is asked for and only some can be shown (2D always can).
fn shown(wanted: SourceKind, can: impl Fn(SourceKind) -> bool) -> SourceKind {
    [wanted, SourceKind::ThreeD]
        .into_iter()
        .find(|&v| can(v))
        .unwrap_or(SourceKind::TwoD)
}

/// The view after `now` among those that can be shown; `None` when it's the only one.
fn next(now: SourceKind, can: impl Fn(SourceKind) -> bool) -> Option<SourceKind> {
    let at = VIEWS.iter().position(|&v| v == now)?;
    (1..VIEWS.len())
        .map(|i| VIEWS[(at + i) % VIEWS.len()])
        .find(|&v| can(v))
}

impl ViewerTab {
    /// Why `view` can't be shown now, if it can't.
    pub(super) fn view_problem(&self, view: SourceKind) -> Option<String> {
        match view {
            SourceKind::TwoD => None,
            SourceKind::ThreeD => match self.three.as_ref().and_then(ThreeDSource::error) {
                _ if threed::iso_path(self.iso.as_deref()).is_none() => Some(NO_DISC.into()),
                // (another disc was chosen since: tried again)
                Some(_) if self.disc_changed() => None,
                Some(e) => Some(format!("No 3D view: {e}")),
                None => None,
            },
            SourceKind::Video if self.hq_video.is_some() => {
                let e = self.video.as_ref().and_then(VideoSource::error)?;
                Some(format!("Can't play the HQ video: {e}"))
            }
            SourceKind::Video => Some(match self.video_progress() {
                Some(p) => format!("The HQ video is being made: {:.0} %", p * 100.0),
                None => NO_VIDEO.into(),
            }),
        }
    }

    fn disc_changed(&self) -> bool {
        let iso = threed::iso_path(self.iso.as_deref());
        self.three
            .as_ref()
            .is_some_and(|t| Some(t.iso()) != iso.as_deref())
    }

    /// How far the HQ video is (0–1), while it's being made.
    pub(super) fn video_progress(&self) -> Option<f32> {
        use crate::app::render::{in_progress, progress};
        let state = self.hq_state.as_ref().filter(|s| in_progress(s))?;
        Some(progress(state).unwrap_or(0.0))
    }

    /// The view on screen.
    pub fn view(&self) -> SourceKind {
        let wanted = self.wanted_view.unwrap_or_default();
        shown(wanted, |v| self.view_problem(v).is_none())
    }

    /// The view the tab was switched to (saved with a session).
    pub(super) fn saved_view(&self) -> SourceKind {
        self.wanted_view.unwrap_or_default()
    }

    /// Show this view, without remembering it for new tabs.
    pub fn set_view(&mut self, view: SourceKind) {
        self.wanted_view = Some(view);
    }

    /// A new tab starts in the view used last, once the settings are known.
    pub(super) fn start_view(&mut self) {
        if let (None, Some(p)) = (self.wanted_view, self.prefs) {
            self.wanted_view = Some(p.view.unwrap_or(SourceKind::ThreeD));
        }
    }

    /// The view was picked by the user: at the same frame, playing goes on. One that can't be shown
    /// says why; without a disc, the app opens the window to choose it.
    pub(super) fn choose_view(&mut self, view: SourceKind) {
        if let Some(problem) = self.view_problem(view) {
            self.say(problem);
            if view == SourceKind::ThreeD && threed::iso_path(self.iso.as_deref()).is_none() {
                self.disc_request = true;
                if self.view() == SourceKind::TwoD {
                    self.wanted_view = Some(view); // shown as soon as there is a disc
                }
            }
            return;
        }
        self.wanted_view = Some(view);
        self.update_prefs(|p| p.view = Some(view));
    }

    /// `V`: the next view that can be shown.
    pub(super) fn switch_view(&mut self) {
        match next(self.view(), |v| self.view_problem(v).is_none()) {
            Some(v) => self.choose_view(v),
            None => self.say(
                "Only the 2D view for now: 3D needs your Melee disc (Settings > Melee disc and Dolphin), \
                 and \"Make HQ video\" in the top bar makes a video",
            ),
        }
    }

    pub(super) fn update_prefs(&mut self, change: impl FnOnce(&mut ViewerPrefs)) {
        let mut p = self.prefs.unwrap_or_default();
        change(&mut p);
        if self.prefs != Some(p) {
            self.prefs = Some(p);
            self.prefs_request = Some(p);
        }
    }

    /// What the viewer should remember, after it changed: for the app to store in the settings.
    pub fn take_prefs_request(&mut self) -> Option<ViewerPrefs> {
        self.prefs_request.take()
    }

    /// 3D was asked for without a disc (once per press): the app opens the window to choose it.
    pub fn take_disc_request(&mut self) -> bool {
        std::mem::take(&mut self.disc_request)
    }

    /// Show a note over the view for a moment.
    pub(super) fn say(&mut self, text: impl Into<String>) {
        self.note = Some((Instant::now(), text.into()));
    }

    /// The note to show now, and for how long still.
    pub(super) fn note_now(&mut self) -> Option<(String, Duration)> {
        let (at, text) = self.note.as_ref()?;
        let left = NOTE.saturating_sub(at.elapsed());
        if left.is_zero() {
            self.note = None;
            return None;
        }
        Some((text.clone(), left))
    }

    /// Say so when the HQ video being made is done.
    pub(super) fn notice_new_video(&mut self, key: Option<String>) {
        let making = matches!(&self.hq_state, Some(s) if crate::app::render::in_progress(s));
        let failed = matches!(
            &self.hq_state,
            Some(RenderState::Failed(_) | RenderState::Cancelled)
        );
        if self.video_awaited && self.hq_video.is_some() {
            self.video_awaited = false;
            let how = key.map_or("the switch below the view shows it".into(), |k| {
                format!("{k} or the switch below the view shows it")
            });
            self.say(format!("The HQ video is ready: {how}"));
        } else if failed {
            self.video_awaited = false;
        } else if making && self.hq_video.is_none() {
            self.video_awaited = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SourceKind::{ThreeD, TwoD, Video};

    #[test]
    fn a_view_that_cannot_be_shown_gives_way_to_the_best_that_can() {
        for v in VIEWS {
            assert_eq!(shown(v, |_| true), v);
            assert_eq!(shown(v, |v| v == TwoD), TwoD);
        }
        assert_eq!(shown(Video, |v| v != Video), ThreeD);
        assert_eq!(shown(TwoD, |v| v != Video), TwoD, "2D stays when it's wanted");
    }

    #[test]
    fn v_goes_through_the_views_there_are() {
        assert_eq!(next(TwoD, |_| true), Some(ThreeD));
        assert_eq!(next(ThreeD, |_| true), Some(Video));
        assert_eq!(next(Video, |_| true), Some(TwoD));
        assert_eq!(next(TwoD, |v| v != ThreeD), Some(Video));
        assert_eq!(next(ThreeD, |v| v != Video), Some(TwoD));
        assert_eq!(next(TwoD, |v| v == TwoD), None);
    }

    #[test]
    fn prefs_go_to_the_settings_and_back() {
        let p = ViewerPrefs {
            view: Some(ThreeD),
            page: SidePage::Notes,
            tips_done: true,
        };
        let mut s = Settings::default();
        assert_eq!(ViewerPrefs::from_settings(&s), ViewerPrefs::default());
        p.store(&mut s);
        assert_eq!(ViewerPrefs::from_settings(&s), p);
    }
}
