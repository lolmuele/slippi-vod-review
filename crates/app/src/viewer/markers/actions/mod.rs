//! Marker actions (plan 3.4): what happens when playback reaches a marker: pause (optionally
//! resuming by itself), show or hide a layer, change the speed.
//!
//! [`MarkerRuntime`] is one tab's state for them, pure and tested against the playback
//! controller. Actions fire only from [`PlaybackEvent::Crossed`], so seeks, steps, skips and
//! scrubbing never run them, and playing across a marker again runs them again. A jump also
//! drops what actions did to layers and a pending auto-resume: the layers then follow their
//! rules again.
//!
//! The editor for a marker's actions is [`ui`].

pub mod ui;

use crate::viewer::playback::{Clock, PlaybackController, PlaybackEvent};
use std::time::Duration;
use svr_core::Frame;
use svr_core::types::{Marker, MarkerAction};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct MarkerRuntime {
    /// Actions run when playback reaches a marker. Off while preparing a tab.
    armed: bool,
    /// While paused on a marker, new drawings are bound to it until playback resumes.
    bind_drawings: bool,
    /// Layers shown (`true`) or hidden by actions since the last jump; later entries win.
    forced: Vec<(Uuid, bool)>,
    /// Clock time at which a pause action resumes playback.
    resume_at: Option<Duration>,
}

impl Default for MarkerRuntime {
    fn default() -> Self {
        Self {
            armed: true,
            bind_drawings: false,
            forced: Vec::new(),
            resume_at: None,
        }
    }
}

impl MarkerRuntime {
    /// A copy for a duplicated tab: the same switches, nothing that playback did.
    pub fn duplicate(&self) -> Self {
        Self {
            armed: self.armed,
            bind_drawings: self.bind_drawings,
            ..Self::default()
        }
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    /// Switching actions off also drops what they did and a pending auto-resume.
    pub fn set_armed(&mut self, armed: bool) {
        self.armed = armed;
        if !armed {
            self.reset();
        }
    }

    pub fn bind_drawings(&self) -> bool {
        self.bind_drawings
    }

    pub fn set_bind_drawings(&mut self, on: bool) {
        self.bind_drawings = on;
    }

    /// Layers shown or hidden by actions (for [`crate::viewer::overlay::layers::Scene`]).
    pub fn forced(&self) -> &[(Uuid, bool)] {
        &self.forced
    }

    /// The marker new drawings go to: with binding on, while paused exactly on a marker.
    pub fn bind_target(&self, frame: Frame, playing: bool, markers: &[Marker]) -> Option<Uuid> {
        if !self.bind_drawings || playing {
            return None;
        }
        markers.iter().find(|m| m.frame == frame).map(|m| m.id)
    }

    /// How long until a pending auto-resume (zero when it is due).
    pub fn resume_in(&self, now: Duration) -> Option<Duration> {
        self.resume_at.map(|t| t.saturating_sub(now))
    }

    fn reset(&mut self) {
        self.forced.clear();
        self.resume_at = None;
    }

    /// Resume playback if a pause action's time is up. Call before [`PlaybackController::tick`].
    pub fn poll<C: Clock>(&mut self, pb: &mut PlaybackController<C>) {
        if let Some(t) = self.resume_at
            && pb.clock().now() >= t
        {
            self.resume_at = None;
            pb.play();
        }
    }

    /// React to the controller's events since the last call (pass all of them, in order): run
    /// the actions of the markers playback crossed, in frame order. A pause stops playback on
    /// its marker's exact frame (at 2× playback may have gone past it) and the markers after it
    /// wait for the next crossing. Returns whether playback was paused (and moved back), so the
    /// source should be shown the frame again.
    ///
    /// The controller's events caused by the actions are dropped, so they don't look like a
    /// jump next time.
    pub fn handle<C: Clock>(
        &mut self,
        pb: &mut PlaybackController<C>,
        events: &[PlaybackEvent],
        markers: &[Marker],
    ) -> bool {
        let mut after_crossing = false;
        let mut paused = false;
        for e in events {
            match e {
                PlaybackEvent::Crossed { from, to } => {
                    after_crossing = true;
                    if self.armed && self.fire(pb, *from, *to, markers) {
                        paused = true;
                        break;
                    }
                    continue;
                }
                // A frame change that playback didn't cross to is a jump.
                PlaybackEvent::FrameChanged(_) if !after_crossing => self.reset(),
                // The user paused or played themselves: the auto-resume is off.
                PlaybackEvent::PlayingChanged(_) => self.resume_at = None,
                _ => {}
            }
            after_crossing = false;
        }
        if paused {
            pb.take_events();
        }
        paused
    }

    /// Go to `marker` as if playback had just reached it (presentation mode's `←` / `→`, 3.5):
    /// what actions did so far is dropped, its show / hide / speed actions run (when armed), and
    /// playback stops on it, resuming by itself if its pause says so.
    pub fn arrive<C: Clock>(&mut self, pb: &mut PlaybackController<C>, marker: &Marker) {
        self.reset();
        pb.pause();
        pb.seek(marker.frame);
        if self.armed {
            self.run_actions(pb, marker);
        }
        pb.take_events();
    }

    /// Run `marker`'s actions except the pause; returns its pause's auto-resume (`None`: no
    /// pause, `Some(None)`: a pause that waits for the user).
    fn run_actions<C: Clock>(
        &mut self,
        pb: &mut PlaybackController<C>,
        marker: &Marker,
    ) -> Option<Option<u32>> {
        let mut pause = None;
        for action in &marker.actions {
            match action {
                MarkerAction::Pause { auto_resume_after_ms } => pause = Some(*auto_resume_after_ms),
                MarkerAction::ShowLayer { layer_id } => self.forced.push((*layer_id, true)),
                MarkerAction::HideLayer { layer_id } => self.forced.push((*layer_id, false)),
                MarkerAction::SetSpeed { speed } => pb.set_speed(*speed),
            }
        }
        if let Some(auto) = pause {
            self.resume_at = auto.map(|ms| pb.clock().now() + Duration::from_millis(u64::from(ms)));
        }
        pause
    }

    /// Run the actions of the markers in `from + 1 ..= to`; returns whether one paused.
    fn fire<C: Clock>(
        &mut self,
        pb: &mut PlaybackController<C>,
        from: Frame,
        to: Frame,
        markers: &[Marker],
    ) -> bool {
        let mut reached: Vec<&Marker> = markers
            .iter()
            .filter(|m| m.frame > from && m.frame <= to)
            .collect();
        reached.sort_by_key(|m| m.frame);
        for m in reached {
            if self.run_actions(pb, m).is_some() {
                pb.pause();
                pb.seek(m.frame);
                return true;
            }
        }
        false
    }
}

/// Make sure `marker` pauses playback (the binding flow: drawings bound until resume need
/// playback to stop there). Returns whether a pause was added.
pub fn ensure_pause(marker: &mut Marker) -> bool {
    if marker
        .actions
        .iter()
        .any(|a| matches!(a, MarkerAction::Pause { .. }))
    {
        return false;
    }
    marker.actions.insert(
        0,
        MarkerAction::Pause {
            auto_resume_after_ms: None,
        },
    );
    true
}

/// "pauses, shows Arrows, 0.25×": what a marker does, for tooltips (`layer_name` names layers).
pub fn summary(actions: &[MarkerAction], layer_name: impl Fn(Uuid) -> Option<String>) -> String {
    let name = |id| layer_name(id).unwrap_or_else(|| "a deleted layer".into());
    actions
        .iter()
        .map(|a| match a {
            MarkerAction::Pause {
                auto_resume_after_ms: None,
            } => "pauses".to_string(),
            MarkerAction::Pause {
                auto_resume_after_ms: Some(ms),
            } => format!("pauses for {}", seconds_text(*ms)),
            MarkerAction::ShowLayer { layer_id } => format!("shows {}", name(*layer_id)),
            MarkerAction::HideLayer { layer_id } => format!("hides {}", name(*layer_id)),
            MarkerAction::SetSpeed { speed } => {
                format!("plays at {}", crate::viewer::tab::transport::speed_label(*speed))
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// "1.5 s" for 1500 ms (at most two decimals).
pub fn seconds_text(ms: u32) -> String {
    let s = f64::from(ms) / 1000.0;
    let t = format!("{s:.2}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    format!("{t} s")
}

#[cfg(test)]
mod tests;
