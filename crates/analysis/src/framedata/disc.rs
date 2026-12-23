//! Reading the moves from the disc.

use super::{Character, FrameData, Move};
use std::collections::BTreeMap;
use svr_render3d::LoadError;
use svr_render3d::actions::{ActionMap, ActionTable, Source};
use svr_render3d::anim::AnimationFile;
use svr_render3d::effects::knock::WEIGHT;
use svr_render3d::fighter::{FighterData, NANA};
use svr_render3d::iso::{GameFiles, IsoError};
use svr_render3d::motion::{COMMON_STATES, MotionTables};
use svr_render3d::script::action_scripts;
use svr_render3d::thrown::INTERNAL_CODES;

/// Byte offsets in the common attributes (HSDLib's `SBM_CommonFighterAttributes`).
const JUMPSQUAT: usize = 0x38;
const LANDING: usize = 0xe4;
const LANDING_LAG: usize = 0xe8;

impl FrameData {
    /// Read every character from the disc. Slow (it reads some 60 MB): not for the UI thread.
    /// Characters whose files are damaged are left out; an error when none can be read.
    pub fn load(files: &mut GameFiles) -> Result<FrameData, LoadError> {
        let motion = MotionTables::load(files)?;
        let mut characters = BTreeMap::new();
        let mut problem = None;
        for (id, code) in (0u8..).zip(INTERNAL_CODES) {
            match character(files, code, &motion) {
                Ok(c) => {
                    characters.insert(id, c);
                }
                Err(e) => problem = Some(e),
            }
        }
        match problem {
            Some(e) if characters.is_empty() => Err(e),
            _ => Ok(FrameData { characters }),
        }
    }

    /// Read one more character, by internal id (nothing to do when it is there already).
    pub fn add(&mut self, files: &mut GameFiles, internal: u8) -> Result<(), LoadError> {
        if !self.characters.contains_key(&internal) {
            self.characters
                .extend(FrameData::load_one(files, internal)?.characters);
        }
        Ok(())
    }

    /// Read one character, by internal id.
    pub fn load_one(files: &mut GameFiles, internal: u8) -> Result<FrameData, LoadError> {
        let code = INTERNAL_CODES
            .get(usize::from(internal))
            .ok_or_else(|| LoadError::Missing(format!("character {internal}")))?;
        let motion = MotionTables::load(files)?;
        let c = character(files, code, &motion)?;
        Ok(FrameData {
            characters: BTreeMap::from([(internal, c)]),
        })
    }
}

fn read(files: &mut GameFiles, name: &str) -> Result<Vec<u8>, LoadError> {
    files.read(name).map_err(|e| match e {
        IsoError::NotFound(_) => LoadError::Missing(name.to_owned()),
        source => LoadError::Read {
            file: name.to_owned(),
            source,
        },
    })
}

fn character(files: &mut GameFiles, code: &str, motion: &MotionTables) -> Result<Character, LoadError> {
    let data = FighterData::load(files, &format!("Pl{code}.dat"))?;
    let mut anims = AnimationFile::parse(&read(files, &format!("Pl{code}AJ.dat"))?);
    let own = anims.animations.len();
    let mut tables = vec![ActionTable::parse(&data.archive, data.root()).unwrap_or_default()];
    if code == NANA {
        // her own file has only her special moves' animations; the rest are Popo's
        let popo = AnimationFile::parse(&read(files, "PlPpAJ.dat")?);
        anims.animations.extend(popo.animations);
        let popo = FighterData::load(files, "PlPp.dat")?;
        tables.push(ActionTable::parse(&popo.archive, popo.root()).unwrap_or_default());
    }
    let all = anims.animations.len();
    let sources: Vec<Source> = tables
        .iter()
        .enumerate()
        .map(|(i, table)| Source {
            table,
            first: if i == 0 { 0 } else { own },
            count: if i == 0 { own } else { all - own },
        })
        .collect();
    let map = ActionMap::build(code, motion, &anims.animations, &sources);
    let scripts = action_scripts(&data.archive, data.root());
    let states = COMMON_STATES + motion.own_states(code) as u16;
    let moves = (0..states)
        .map(|state| {
            let script = scripts.get(motion.animation_index(code, state)?)?;
            let (animation, _) = map.animation(&anims, state)?;
            Some(Move::new(
                state,
                &animation.name,
                animation.tree.frame_count,
                script,
            ))
        })
        .collect();
    let attributes = data.common_attributes();
    let number = |at: usize| {
        attributes
            .get(at / 4)
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    };
    let frames = |at: usize| number(at).clamp(0.0, 1000.0) as u32;
    Ok(Character {
        jumpsquat: frames(JUMPSQUAT),
        weight: number(usize::from(WEIGHT)),
        landing_lag: std::array::from_fn(|i| frames(LANDING_LAG + 4 * i)),
        landing: frames(LANDING),
        moves,
    })
}
