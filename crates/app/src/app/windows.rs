//! Where the app's windows open (11.1).

use eframe::egui::{self, Align2};

/// `window`, opened in the middle of the app's window the first time (it can be moved from there),
/// never wider than the app. Its top edge stays put when it grows, so nothing moves away from
/// under the pointer.
pub fn centred<'a>(ctx: &egui::Context, window: egui::Window<'a>) -> egui::Window<'a> {
    let screen = ctx.content_rect();
    window
        .pivot(Align2::CENTER_TOP)
        .default_pos(egui::pos2(
            screen.center().x,
            screen.top() + screen.height() * 0.14,
        ))
        .max_width((screen.width() - 32.0).max(320.0))
}
