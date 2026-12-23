//! The app's fonts: egui's own, with the monospace one as the last resort for characters the normal one lacks
//! (the arrows of shortcuts such as `Shift+←`), which would be drawn as empty boxes.

use eframe::egui::{FontDefinitions, FontFamily};

pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let mono = f
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let normal = f.families.entry(FontFamily::Proportional).or_default();
    for name in mono {
        if !normal.contains(&name) {
            normal.push(name);
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, FontId, Key, RawInput};

    #[test]
    fn every_special_character_of_the_ui_is_there() {
        let ctx = Context::default();
        ctx.set_fonts(fonts());
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
        let keys = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown];
        let keys = keys.map(crate::app::keybinds::chord::key_label);
        for t in keys.into_iter().chain(["…“”–•·×−°±", "←→↑↓"]) {
            for font in [FontId::proportional(14.0), FontId::monospace(14.0)] {
                assert!(ctx.fonts_mut(|f| f.has_glyphs(&font, t)), "{t} in {font:?}");
            }
        }
    }
}
