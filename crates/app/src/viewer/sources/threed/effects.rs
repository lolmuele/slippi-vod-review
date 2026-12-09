//! The game's effects in the 3D view (see `svr_render3d::effects`): the effect models are read
//! with the rest of the scene, each frame's effects are worked out from the replay's frames, and
//! drawn from a pool of renderers per effect model.
//!
//! So far: the blast-zone explosion of a death.

use super::super::twod::frames::GameFrames;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::effects::events::{DEATH_BLAST_MODEL, FighterFrame, last_death};
use svr_render3d::effects::{EffectFile, PosedEffect, PreparedEffect};
use svr_render3d::iso::GameFiles;
use svr_render3d::model::Textures;
use svr_render3d_gl::{Frame as GlFrame, StageRenderer};

/// The effect models the view draws, decoded.
#[derive(Debug, Default)]
pub struct EffectLibrary {
    /// By model index in `EfCoData.dat`.
    models: HashMap<usize, PreparedEffect>,
    textures: Textures,
}

/// Read the effect models from the disc at `iso` (runs on the loader thread). What can't be
/// read is logged and left out.
pub fn load(iso: &Path) -> EffectLibrary {
    let mut lib = EffectLibrary::default();
    let file = GameFiles::open_iso(iso)
        .map_err(|e| e.to_string())
        .and_then(|mut f| EffectFile::load(&mut f, "EfCoData.dat").map_err(|e| e.to_string()));
    let file = match file {
        Ok(f) => f,
        Err(e) => {
            eprintln!("3D view: no effects: {e}");
            return lib;
        }
    };
    for i in [DEATH_BLAST_MODEL] {
        let Some(Some(model)) = file.models.get(i) else {
            eprintln!("3D view: EfCoData.dat has no effect model {i}");
            continue;
        };
        match PreparedEffect::new(&file.archive, model.clone(), &mut lib.textures) {
            Ok(p) => {
                lib.models.insert(i, p);
            }
            Err(e) => eprintln!("3D view: effect model {i}: {e}"),
        }
    }
    lib
}

/// The effects shown on `frame`: per instance, its model and its pose.
pub fn pose(lib: &EffectLibrary, game: &GameFrames, frame: Frame) -> Vec<(usize, PosedEffect)> {
    let mut out = Vec::new();
    if let Some(blast) = lib.models.get(&DEATH_BLAST_MODEL) {
        let within = blast.model.frames.ceil() as i32;
        for track in &game.players {
            let at = |f: Frame| {
                let i = usize::try_from(f - game.first).ok()?;
                let s = track.at(i)?;
                Some(FighterFrame {
                    present: true,
                    state: s.state,
                    x: s.x,
                    y: s.y,
                })
            };
            let Some(death) = last_death(at, frame, within) else {
                continue;
            };
            let age = (frame - death.frame) as f32;
            if blast.ended(age) {
                continue;
            }
            if let Some(place) = death.kind.blast_place(death.x, death.y) {
                out.push((DEATH_BLAST_MODEL, blast.pose(age, place)));
            }
        }
    }
    out
}

/// The posed effects for the next paint (`None`: unchanged since the last one).
pub type Pending = Arc<Mutex<Option<Vec<(usize, PosedEffect)>>>>;

/// GL renderers for effects, made on the GL thread as more instances of a model are on screen.
#[derive(Default)]
pub struct EffectGpu {
    /// Renderers per model; the n-th instance of a model on screen uses the n-th.
    pool: HashMap<usize, Vec<StageRenderer>>,
    /// The instances drawn in the last update, `(model, pool index)`.
    drawn: Vec<(usize, usize)>,
    failed: bool,
}

impl EffectGpu {
    /// Hand over every renderer (to delete them; see `cleanup`).
    pub fn take_renderers(&mut self) -> Vec<StageRenderer> {
        self.drawn.clear();
        self.pool.drain().flat_map(|(_, v)| v).collect()
    }

    /// Take the newly posed effects (if any) into the renderers, then draw the current ones.
    pub fn paint(
        &mut self,
        gl: &eframe::glow::Context,
        lib: &EffectLibrary,
        new: Option<Vec<(usize, PosedEffect)>>,
        f: &GlFrame,
    ) {
        if let Some(effects) = new {
            self.drawn.clear();
            let mut used: HashMap<usize, usize> = HashMap::new();
            for (model, posed) in effects {
                let n = used.entry(model).or_default();
                let pool = self.pool.entry(model).or_default();
                if *n < pool.len() {
                    pool[*n].update_vertices(gl, &posed.meshes);
                } else if !self.failed {
                    match StageRenderer::new(gl, &posed.meshes, &lib.textures.images) {
                        Ok(r) => pool.push(r),
                        Err(e) => {
                            eprintln!("3D view: can't draw effects: {e}");
                            self.failed = true;
                            continue;
                        }
                    }
                } else {
                    continue;
                }
                let r = &mut pool[*n];
                let mats: Vec<_> = posed.meshes.iter().map(|m| m.material).collect();
                r.update_materials(&mats);
                r.set_visible(&posed.visible);
                self.drawn.push((model, *n));
                *n += 1;
            }
        }
        for (model, i) in &self.drawn {
            if let Some(r) = self.pool.get(model).and_then(|p| p.get(*i)) {
                r.paint(gl, f);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_missing_disc_means_no_effects_not_a_panic() {
        let lib = load(&PathBuf::from("/nonexistent/melee.iso"));
        assert!(lib.models.is_empty());
    }

    #[test]
    fn a_blast_shows_from_the_death_frame_when_available() {
        let Some(iso) = svr_render3d::iso::env_iso() else {
            return;
        };
        let lib = load(&iso);
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ko-fd-puff-falcon-v3.20.slp");
        let game = super::super::super::twod::load(&path)
            .expect("fixture reads")
            .game;
        // P1 enters DeadRight on 2055
        assert!(pose(&lib, &game, 2054).is_empty());
        assert_eq!(pose(&lib, &game, 2055).len(), 1);
        assert_eq!(pose(&lib, &game, 2100).len(), 1);
        assert!(pose(&lib, &game, 2200).is_empty());
    }
}
