//! Which animation a fighter plays for an action state.
//!
//! The game's own route, used whenever the executable can be read: the motion-state tables in
//! `main.dol` ([`crate::motion`]) give each state an index into the fighter's action table in
//! `PlXx.dat` ([`ActionTable`], HSDLib's `SBM_FighterActionTable` / `SBM_FighterAction`, MIT,
//! Ploaj), whose entry names the animation by its offset in `PlXxAJ.dat` and carries the flags
//! (root motion among them). [`ActionMap`] joins the two once per fighter.
//!
//! The fallback, without the executable: the action state's public name matched to the animation
//! names in the fighter's animation file. The names of the common action states (0–340) are the
//! public ones the Slippi replay spec links to (its "Action State IDs" sheet), as Slippi Lab
//! transcribes them in `src/common/ids.ts` (`actionNameById`, MIT, Frank Borden; see
//! `THIRD_PARTY_NOTICES`). A state whose name has no animation of the same name (or the same name
//! plus `1`, as `Wait` → `Wait1`) is left unmapped there, and so are the character-specific states.

use crate::anim::{Animation, AnimationFile};
use crate::hsd::archive::{Archive, Result};
use crate::motion::{COMMON_STATES, MotionTables};

/// Action-table flag: the animation moves the fighter itself (rolls, dashes, ledge getups), so
/// its root translation (`TransN`) is zeroed and the replay's position places the fighter
/// (melee-3d-viewer `fighter.ts` `applyAnim`).
pub const ROOT_MOTION: u32 = 0x8000_0000;

/// Bytes per action-table entry (`SBM_FighterAction`).
const ENTRY_SIZE: u32 = 0x18;

/// One entry of a fighter's action table (`SBM_FighterAction`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionEntry {
    /// The animation's symbol (`PlyFox5K_Share_ACTION_Wait1_figatree`), `None` when it has none.
    pub symbol: Option<String>,
    /// Where the animation's archive starts in `PlXxAJ.dat`, and its size.
    pub offset: u32,
    pub size: u32,
    pub flags: u32,
}

impl ActionEntry {
    pub fn has_animation(&self) -> bool {
        self.symbol.as_deref().is_some_and(|s| !s.is_empty()) && self.size > 0
    }

    /// A victim's side of being thrown (`PlyTaro_Share_ACTION_TFoxThrowF...`): a generic skeleton
    /// the game retargets onto the thrower's animation, which this crate doesn't do.
    pub fn is_throw_victim(&self) -> bool {
        self.symbol.as_deref().is_some_and(|s| {
            s.split_once("_Share_ACTION_T")
                .is_some_and(|(_, rest)| rest.starts_with(|c: char| c.is_ascii_uppercase()))
        })
    }
}

/// A fighter's action table (`SBM_FighterData` +0x0C).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionTable {
    pub entries: Vec<ActionEntry>,
}

impl ActionTable {
    /// The table of the fighter data file whose `ftData` root is at `root`. Its length isn't
    /// stored: it runs to the next structure anything points at.
    pub fn parse(a: &Archive, root: u32) -> Result<ActionTable> {
        let Some(table) = a.ptr(root.saturating_add(0x0c))? else {
            return Ok(ActionTable::default());
        };
        let n = (a.extent(table) / ENTRY_SIZE as usize).min(4096) as u32;
        let mut entries = Vec::with_capacity(n as usize);
        for i in 0..n {
            let e = table.saturating_add(i * ENTRY_SIZE);
            let symbol = match a.ptr(e) {
                Ok(Some(s)) => Some(a.string(s)),
                _ => None,
            };
            entries.push(ActionEntry {
                symbol,
                offset: a.u32(e.saturating_add(4))?,
                size: a.u32(e.saturating_add(8))?,
                flags: a.u32(e.saturating_add(0x10))?,
            });
        }
        Ok(ActionTable { entries })
    }
}

/// The animation an action state plays: its index in the fighter's [`AnimationFile`] and the
/// action-table flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateAnimation {
    pub animation: usize,
    pub flags: u32,
}

/// One action table and the animations its offsets refer to: `anims[first..first + count]` of
/// the fighter's animations (Nana's file is her own then Popo's).
#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    pub table: &'a ActionTable,
    pub first: usize,
    pub count: usize,
}

/// Every action state's animation for one fighter. Empty when the tables couldn't be read: then
/// states are matched by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionMap {
    pub states: Vec<Option<StateAnimation>>,
    /// Every action-table entry's own animation (what a replay's animation number names).
    pub entries: Vec<Option<StateAnimation>>,
}

impl ActionMap {
    /// Join the motion tables with the action tables of fighter `code`. For each state the first
    /// source whose entry at the state's index has an animation is used (Nana's own table, then
    /// Popo's at the same index, as melee-3d-viewer's `fighter.ts` does).
    pub fn build(code: &str, motion: &MotionTables, anims: &[Animation], sources: &[Source]) -> ActionMap {
        let entry = |index: usize| {
            sources.iter().find_map(|src| {
                let e = src.table.entries.get(index)?;
                if !e.has_animation() || e.is_throw_victim() {
                    return None;
                }
                let end = src.first.saturating_add(src.count).min(anims.len());
                let i = anims
                    .get(src.first..end)?
                    .iter()
                    .position(|a| a.offset == e.offset)?;
                Some(StateAnimation {
                    animation: src.first + i,
                    flags: e.flags,
                })
            })
        };
        let most = sources.iter().map(|s| s.table.entries.len()).max();
        let entries: Vec<_> = (0..most.unwrap_or(0)).map(entry).collect();
        let n = usize::from(COMMON_STATES) + motion.own_states(code);
        let states = (0..n)
            .map(|s| {
                let index = motion.animation_index(code, u16::try_from(s).ok()?)?;
                entries.get(index).copied().flatten()
            })
            .collect();
        ActionMap { states, entries }
    }

    /// The animation of action state `state` and its flags; by name when the map is empty.
    pub fn animation<'a>(&self, anims: &'a AnimationFile, state: u16) -> Option<(&'a Animation, u32)> {
        if self.states.is_empty() {
            return animation_for(anims, state).map(|a| (a, 0));
        }
        let s = (*self.states.get(usize::from(state))?)?;
        Some((anims.animations.get(s.animation)?, s.flags))
    }

    /// The animation of action-table entry `entry` and its flags.
    pub fn of_entry<'a>(&self, anims: &'a AnimationFile, entry: usize) -> Option<(&'a Animation, u32)> {
        let s = (*self.entries.get(entry)?)?;
        Some((anims.animations.get(s.animation)?, s.flags))
    }

    /// How many states have an animation: (common, the fighter's own).
    pub fn coverage(&self) -> (usize, usize) {
        let c = usize::from(COMMON_STATES).min(self.states.len());
        let (common, own) = self.states.split_at(c);
        (
            common.iter().filter(|s| s.is_some()).count(),
            own.iter().filter(|s| s.is_some()).count(),
        )
    }
}

/// Public names of the common action states, by id.
pub const ACTION_NAMES: [&str; 341] = [
    "DeadDown",
    "DeadLeft",
    "DeadRight",
    "DeadUp",
    "DeadUpStar",
    "DeadUpStarIce",
    "DeadUpFall",
    "DeadUpFallHitCamera",
    "DeadUpFallHitCameraFlat",
    "DeadUpFallIce",
    "DeadUpFallHitCameraIce",
    "Sleep",
    "Rebirth",
    "RebirthWait",
    "Wait",
    "WalkSlow",
    "WalkMiddle",
    "WalkFast",
    "Turn",
    "TurnRun",
    "Dash",
    "Run",
    "RunDirect",
    "RunBrake",
    "KneeBend",
    "JumpF",
    "JumpB",
    "JumpAerialF",
    "JumpAerialB",
    "Fall",
    "FallF",
    "FallB",
    "FallAerial",
    "FallAerialF",
    "FallAerialB",
    "FallSpecial",
    "FallSpecialF",
    "FallSpecialB",
    "DamageFall",
    "Squat",
    "SquatWait",
    "SquatRv",
    "Landing",
    "LandingFallSpecial",
    "Attack11",
    "Attack12",
    "Attack13",
    "Attack100Start",
    "Attack100Loop",
    "Attack100End",
    "AttackDash",
    "AttackS3Hi",
    "AttackS3HiS",
    "AttackS3S",
    "AttackS3LwS",
    "AttackS3Lw",
    "AttackHi3",
    "AttackLw3",
    "AttackS4Hi",
    "AttackS4HiS",
    "AttackS4S",
    "AttackS4LwS",
    "AttackS4Lw",
    "AttackHi4",
    "AttackLw4",
    "AttackAirN",
    "AttackAirF",
    "AttackAirB",
    "AttackAirHi",
    "AttackAirLw",
    "LandingAirN",
    "LandingAirF",
    "LandingAirB",
    "LandingAirHi",
    "LandingAirLw",
    "DamageHi1",
    "DamageHi2",
    "DamageHi3",
    "DamageN1",
    "DamageN2",
    "DamageN3",
    "DamageLw1",
    "DamageLw2",
    "DamageLw3",
    "DamageAir1",
    "DamageAir2",
    "DamageAir3",
    "DamageFlyHi",
    "DamageFlyN",
    "DamageFlyLw",
    "DamageFlyTop",
    "DamageFlyRoll",
    "LightGet",
    "HeavyGet",
    "LightThrowF",
    "LightThrowB",
    "LightThrowHi",
    "LightThrowLw",
    "LightThrowDash",
    "LightThrowDrop",
    "LightThrowAirF",
    "LightThrowAirB",
    "LightThrowAirHi",
    "LightThrowAirLw",
    "HeavyThrowF",
    "HeavyThrowB",
    "HeavyThrowHi",
    "HeavyThrowLw",
    "LightThrowF4",
    "LightThrowB4",
    "LightThrowHi4",
    "LightThrowLw4",
    "LightThrowAirF4",
    "LightThrowAirB4",
    "LightThrowAirHi4",
    "LightThrowAirLw4",
    "HeavyThrowF4",
    "HeavyThrowB4",
    "HeavyThrowHi4",
    "HeavyThrowLw4",
    "SwordSwing1",
    "SwordSwing3",
    "SwordSwing4",
    "SwordSwingDash",
    "BatSwing1",
    "BatSwing3",
    "BatSwing4",
    "BatSwingDash",
    "ParasolSwing1",
    "ParasolSwing3",
    "ParasolSwing4",
    "ParasolSwingDash",
    "HarisenSwing1",
    "HarisenSwing3",
    "HarisenSwing4",
    "HarisenSwingDash",
    "StarRodSwing1",
    "StarRodSwing3",
    "StarRodSwing4",
    "StarRodSwingDash",
    "LipStickSwing1",
    "LipStickSwing3",
    "LipStickSwing4",
    "LipStickSwingDash",
    "ItemParasolOpen",
    "ItemParasolFall",
    "ItemParasolFallSpecial",
    "ItemParasolDamageFall",
    "LGunShoot",
    "LGunShootAir",
    "LGunShootEmpty",
    "LGunShootAirEmpty",
    "FireFlowerShoot",
    "FireFlowerShootAir",
    "ItemScrew",
    "ItemScrewAir",
    "DamageScrew",
    "DamageScrewAir",
    "ItemScopeStart",
    "ItemScopeRapid",
    "ItemScopeFire",
    "ItemScopeEnd",
    "ItemScopeAirStart",
    "ItemScopeAirRapid",
    "ItemScopeAirFire",
    "ItemScopeAirEnd",
    "ItemScopeStartEmpty",
    "ItemScopeRapidEmpty",
    "ItemScopeFireEmpty",
    "ItemScopeEndEmpty",
    "ItemScopeAirStartEmpty",
    "ItemScopeAirRapidEmpty",
    "ItemScopeAirFireEmpty",
    "ItemScopeAirEndEmpty",
    "LiftWait",
    "LiftWalk1",
    "LiftWalk2",
    "LiftTurn",
    "GuardOn",
    "Guard",
    "GuardOff",
    "GuardSetOff",
    "GuardReflect",
    "DownBoundU",
    "DownWaitU",
    "DownDamageU",
    "DownStandU",
    "DownAttackU",
    "DownFowardU",
    "DownBackU",
    "DownSpotU",
    "DownBoundD",
    "DownWaitD",
    "DownDamageD",
    "DownStandD",
    "DownAttackD",
    "DownFowardD",
    "DownBackD",
    "DownSpotD",
    "Passive",
    "PassiveStandF",
    "PassiveStandB",
    "PassiveWall",
    "PassiveWallJump",
    "PassiveCeil",
    "ShieldBreakFly",
    "ShieldBreakFall",
    "ShieldBreakDownU",
    "ShieldBreakDownD",
    "ShieldBreakStandU",
    "ShieldBreakStandD",
    "FuraFura",
    "Catch",
    "CatchPull",
    "CatchDash",
    "CatchDashPull",
    "CatchWait",
    "CatchAttack",
    "CatchCut",
    "ThrowF",
    "ThrowB",
    "ThrowHi",
    "ThrowLw",
    "CapturePulledHi",
    "CaptureWaitHi",
    "CaptureDamageHi",
    "CapturePulledLw",
    "CaptureWaitLw",
    "CaptureDamageLw",
    "CaptureCut",
    "CaptureJump",
    "CaptureNeck",
    "CaptureFoot",
    "EscapeF",
    "EscapeB",
    "Escape",
    "EscapeAir",
    "ReboundStop",
    "Rebound",
    "ThrownF",
    "ThrownB",
    "ThrownHi",
    "ThrownLw",
    "ThrownLwWomen",
    "Pass",
    "Ottotto",
    "OttottoWait",
    "FlyReflectWall",
    "FlyReflectCeil",
    "StopWall",
    "StopCeil",
    "MissFoot",
    "CliffCatch",
    "CliffWait",
    "CliffClimbSlow",
    "CliffClimbQuick",
    "CliffAttackSlow",
    "CliffAttackQuick",
    "CliffEscapeSlow",
    "CliffEscapeQuick",
    "CliffJumpSlow1",
    "CliffJumpSlow2",
    "CliffJumpQuick1",
    "CliffJumpQuick2",
    "AppealR",
    "AppealL",
    "ShoulderedWait",
    "ShoulderedWalkSlow",
    "ShoulderedWalkMiddle",
    "ShoulderedWalkFast",
    "ShoulderedTurn",
    "ThrownFF",
    "ThrownFB",
    "ThrownFHi",
    "ThrownFLw",
    "CaptureCaptain",
    "CaptureYoshi",
    "YoshiEgg",
    "CaptureKoopa",
    "CaptureDamageKoopa",
    "CaptureWaitKoopa",
    "ThrownKoopaF",
    "ThrownKoopaB",
    "CaptureKoopaAir",
    "CaptureDamageKoopaAir",
    "CaptureWaitKoopaAir",
    "ThrownKoopaAirF",
    "ThrownKoopaAirB",
    "CaptureKirby",
    "CaptureWaitKirby",
    "ThrownKirbyStar",
    "ThrownCopyStar",
    "ThrownKirby",
    "BarrelWait",
    "Bury",
    "BuryWait",
    "BuryJump",
    "DamageSong",
    "DamageSongWait",
    "DamageSongRv",
    "DamageBind",
    "CaptureMewtwo",
    "CaptureMewtwoAir",
    "ThrownMewtwo",
    "ThrownMewtwoAir",
    "WarpStarJump",
    "WarpStarFall",
    "HammerWait",
    "HammerWalk",
    "HammerTurn",
    "HammerKneeBend",
    "HammerFall",
    "HammerJump",
    "HammerLanding",
    "KinokoGiantStart",
    "KinokoGiantStartAir",
    "KinokoGiantEnd",
    "KinokoGiantEndAir",
    "KinokoSmallStart",
    "KinokoSmallStartAir",
    "KinokoSmallEnd",
    "KinokoSmallEndAir",
    "Entry",
    "EntryStart",
    "EntryEnd",
    "DamageIce",
    "DamageIceJump",
    "CaptureMasterhand",
    "CapturedamageMasterhand",
    "CapturewaitMasterhand",
    "ThrownMasterhand",
    "CaptureKirbyYoshi",
    "KirbyYoshiEgg",
    "CaptureLeadead",
    "CaptureLikelike",
    "DownReflect",
    "CaptureCrazyhand",
    "CapturedamageCrazyhand",
    "CapturewaitCrazyhand",
    "ThrownCrazyhand",
    "BarrelCannonWait",
];

/// The public name of a common action state (`None` for 341 and up).
pub fn action_name(state: u16) -> Option<&'static str> {
    ACTION_NAMES.get(usize::from(state)).copied()
}

/// The common action state named `name`.
pub fn action_state(name: &str) -> Option<u16> {
    ACTION_NAMES
        .iter()
        .position(|&n| n == name)
        .and_then(|i| u16::try_from(i).ok())
}

/// Our own stand-in for a state whose animation the game takes from another fighter (being
/// thrown, carried or held by a specific character): the held pose (`CaptureWaitHi`), which is
/// closer than standing or falling. `None` for every other state.
pub fn stand_in(state: u16) -> Option<u16> {
    let name = action_name(state)?;
    let held = name.starts_with("Thrown")
        || name.starts_with("Shouldered")
        || (name.starts_with("Capture") && name != "CaptureWaitHi");
    held.then(|| action_state("CaptureWaitHi")).flatten()
}

/// The animation of `anims` for action state `state`, matched by name: the same name, or the
/// same name with `1` after it. `None` when nothing matches.
pub fn animation_for(anims: &AnimationFile, state: u16) -> Option<&Animation> {
    let name = action_name(state)?;
    anims.get(name).or_else(|| anims.get(&format!("{name}1")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::FigaTree;
    use crate::hsd::archive::tests::Builder;

    #[test]
    fn names_by_id() {
        assert_eq!(action_name(14), Some("Wait"));
        assert_eq!(action_name(20), Some("Dash"));
        assert_eq!(action_name(340), Some("BarrelCannonWait"));
        assert_eq!(action_name(341), None);
    }

    fn anim(n: &str, offset: u32) -> Animation {
        Animation {
            more: Vec::new(),
            name: n.into(),
            tree: FigaTree {
                frame_count: 1.0,
                nodes: Vec::new(),
            },
            offset,
        }
    }

    #[test]
    fn matches_by_name_or_name_and_one() {
        let f = AnimationFile {
            animations: vec![anim("Wait1", 0), anim("Dash", 0x20), anim("Wait2", 0x40)],
            damaged: 0,
        };
        assert_eq!(animation_for(&f, 14).map(|a| a.name.as_str()), Some("Wait1"));
        assert_eq!(animation_for(&f, 20).map(|a| a.name.as_str()), Some("Dash"));
        assert!(animation_for(&f, 21).is_none()); // Run: not in this file
        assert!(animation_for(&f, 400).is_none());
        // an empty map matches by name
        let m = ActionMap::default();
        assert_eq!(
            m.animation(&f, 20).map(|(a, fl)| (a.name.as_str(), fl)),
            Some(("Dash", 0))
        );
    }

    /// A data file whose `ftData` (at 0) points to an action table of `n` entries: entry `i` has
    /// animation offset `0x100 * i` and flags `i`; entry 3 has none and entry 4 is a throw victim.
    fn data_file(n: u32) -> (Builder, u32) {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        b.public("ftDataFox", root);
        let table = b.alloc((n * ENTRY_SIZE) as usize);
        b.put_ptr(root + 0x0c, table);
        for i in 0..n {
            let e = table + i * ENTRY_SIZE;
            if i != 3 {
                let name = if i == 4 {
                    "PlyTaro_Share_ACTION_TFoxThrowF_figatree".to_owned()
                } else {
                    format!("PlyFox5K_Share_ACTION_Anim{i}_figatree")
                };
                let s = b.alloc(name.len() + 1);
                b.put_bytes(s, name.as_bytes());
                b.put_ptr(e, s);
                b.put_u32(e + 8, 0x80);
            }
            b.put_u32(e + 4, 0x100 * i);
            b.put_u32(e + 0x10, i);
        }
        (b, root)
    }

    #[test]
    fn reads_the_action_table_as_hsdlib_describes_it() {
        let (b, root) = data_file(8);
        let a = Archive::parse(&b.build()).unwrap();
        let t = ActionTable::parse(&a, root).unwrap();
        assert!(t.entries.len() >= 8);
        assert_eq!(t.entries[2].offset, 0x200);
        assert_eq!(t.entries[2].flags, 2);
        assert!(t.entries[2].has_animation());
        assert!(!t.entries[3].has_animation());
        assert!(t.entries[4].is_throw_victim());
        assert!(!t.entries[2].is_throw_victim());
    }

    #[test]
    fn damaged_data_files_never_panic() {
        let (b, root) = data_file(8);
        crate::hsd::archive::tests::fuzz(&b, |a| {
            let _ = ActionTable::parse(a, root);
        });
    }

    #[test]
    fn joins_motion_and_action_tables() {
        // the synthetic DOL: common state s plays action-table entry s - 2
        let motion = MotionTables::from_dol(&crate::motion::tests::synthetic_dol()).unwrap();
        let (b, root) = data_file(20);
        let a = Archive::parse(&b.build()).unwrap();
        let table = ActionTable::parse(&a, root).unwrap();
        let anims = AnimationFile {
            animations: (0..20).map(|i| anim(&format!("Anim{i}"), 0x100 * i)).collect(),
            damaged: 0,
        };
        let src = [Source {
            table: &table,
            first: 0,
            count: anims.animations.len(),
        }];
        let m = ActionMap::build("Fx", &motion, &anims.animations, &src);
        assert_eq!(m.states.len(), 341 + 35);
        let name = |s| m.animation(&anims, s).map(|(a, f)| (a.name.clone(), f));
        assert_eq!(name(14), Some(("Anim12".into(), 12)));
        assert_eq!(name(0), None); // -1: no animation
        assert_eq!(name(5), None); // entry 3 has none
        assert_eq!(name(6), None); // entry 4: thrown
        assert_eq!(name(341), None); // entry 1000: past the table
        assert_eq!(name(9999), None);
        assert_eq!(m.coverage(), (18, 0));

        // Nana-style: a second source fills what the first lacks, at the same index
        let mut empty = table.clone();
        for e in &mut empty.entries[10..] {
            e.symbol = None;
        }
        let both = AnimationFile {
            animations: anims
                .animations
                .iter()
                .chain(&anims.animations)
                .cloned()
                .collect(),
            damaged: 0,
        };
        let src = [
            Source {
                table: &empty,
                first: 0,
                count: 20,
            },
            Source {
                table: &table,
                first: 20,
                count: 20,
            },
        ];
        let m = ActionMap::build("Fx", &motion, &both.animations, &src);
        assert_eq!(
            m.states[14],
            Some(StateAnimation {
                animation: 32,
                flags: 12
            })
        );
        assert_eq!(
            m.states[9],
            Some(StateAnimation {
                animation: 7,
                flags: 7
            })
        );
    }

    /// How many states the real files map, by the tables and by name; skipped (passes) without
    /// the ISO.
    #[test]
    fn coverage_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let motion = MotionTables::load(&mut files).unwrap();
        let codes = [
            "Ca", "Cl", "Dk", "Dr", "Fc", "Fe", "Fx", "Gn", "Gw", "Kb", "Kp", "Lg", "Lk", "Mr", "Ms", "Mt",
            "Nn", "Ns", "Pc", "Pe", "Pk", "Pp", "Pr", "Sk", "Ss", "Ys", "Zd",
        ];
        let (mut by_table, mut by_name, mut own_all, mut own_mapped) = (0, 0, 0, 0);
        for code in codes {
            let data =
                crate::fighter::FighterData::parse(&files.read(&format!("Pl{code}.dat")).unwrap()).unwrap();
            let table = ActionTable::parse(&data.archive, data.root()).unwrap();
            let mut anims = AnimationFile::parse(&files.read(&format!("Pl{code}AJ.dat")).unwrap());
            let own_n = anims.animations.len();
            let mut tables = vec![table];
            if code == "Nn" {
                let pp = crate::fighter::FighterData::parse(&files.read("PlPp.dat").unwrap()).unwrap();
                tables.push(ActionTable::parse(&pp.archive, pp.root()).unwrap());
                let more = AnimationFile::parse(&files.read("PlPpAJ.dat").unwrap());
                anims.animations.extend(more.animations);
            }
            let mut src = vec![Source {
                table: &tables[0],
                first: 0,
                count: own_n,
            }];
            if let Some(t) = tables.get(1) {
                src.push(Source {
                    table: t,
                    first: own_n,
                    count: anims.animations.len() - own_n,
                });
            }
            let m = ActionMap::build(code, &motion, &anims.animations, &src);
            let (common, own) = m.coverage();
            let named = (0..COMMON_STATES)
                .filter(|&s| animation_for(&anims, s).is_some())
                .count();
            let unmapped: Vec<String> = (0..COMMON_STATES)
                .filter(|&s| m.states[usize::from(s)].is_none() && motion.animation_index(code, s).is_some())
                .map(|s| action_name(s).unwrap_or("?").to_owned())
                .collect();
            eprintln!(
                "{code}: tables {common}/341 common, {own}/{} own; by name {named}/341; \
                 unmapped with an index: {}",
                motion.own_states(code),
                unmapped.join(" ")
            );
            by_table += common;
            by_name += named;
            own_all += motion.own_states(code);
            own_mapped += own;
            assert!(common > 250, "{code}");
            assert!(m.animation(&anims, 14).is_some(), "{code} Wait");
        }
        eprintln!(
            "all: tables {by_table}/{} common, {own_mapped}/{own_all} own; by name {by_name}",
            341 * codes.len()
        );
    }
}
