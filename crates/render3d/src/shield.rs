//! The shield as the game draws it (`ftCo_Guard.c`, `efasync.c`): one of the common effect
//! models on the fighter's shield joint, sized by the shield's health and tinted with the
//! player's colour.
//!
//! Which model: raising it (`GuardOn`, and a powershield's `GuardReflect`) shows effect 0x417
//! (model 0xB), holding it (`Guard`) effect 0x418 (model 0xC), and a hit pushing it back
//! (`GuardSetOff`) effect 0x419 (model 0xD), except after a powershield. Each starts when its action
//! does; letting go (`GuardOff`) shows none. The colour goes into the model's TEV registers: the
//! player's colour as `tev0`, white (grey for the computer's grey) as the constant, whose alpha the
//! shield's own alpha sets. The numbers it is sized and faded by, and the colours, are read from
//! `PlCo.dat` at run time.
//!
//! The same player colours tint the blast of a KO (effect 0x42B, model 25: [`Look::ko_tint`]).

use crate::hsd::archive::{Archive, Result};
use crate::hsd::scene::JointTree;
use crate::model::WorldMesh;

/// The action states the shield is shown in (`GuardOn` to `GuardReflect`).
pub const GUARD_ON: u16 = 178;
pub const GUARD: u16 = 179;
pub const GUARD_OFF: u16 = 180;
pub const GUARD_SET_OFF: u16 = 181;
pub const GUARD_REFLECT: u16 = 182;

/// One of the shield's models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// Being raised (model 0xB).
    Raised,
    /// Held (model 0xC).
    Held,
    /// Pushed back by a hit (model 0xD).
    Pushed,
}

impl Model {
    /// The model's index in the common effect file (`EfCoData.dat`).
    pub fn index(self) -> usize {
        match self {
            Model::Raised => 0xB,
            Model::Held => 0xC,
            Model::Pushed => 0xD,
        }
    }

    /// Which texture of the tinted meshes' material takes the colour.
    pub fn texture(self) -> usize {
        match self {
            Model::Raised => 1,
            Model::Held | Model::Pushed => 0,
        }
    }

    /// How many joints are tinted: the root's first child and the siblings after it.
    pub fn joints(self) -> usize {
        match self {
            Model::Pushed => 7,
            Model::Raised | Model::Held => 1,
        }
    }
}

/// The actions a shield is up in: raised, held, pushed back by a hit, reflecting.
pub const GUARDS: [u16; 4] = [GUARD_ON, GUARD, GUARD_SET_OFF, GUARD_REFLECT];

/// One frame of a fighter for [`model`]: its action state and whether it entered it on that
/// frame (a new action, or the same one again).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardFrame {
    pub state: u16,
    pub entered: bool,
    /// The shield took no damage from the hit that pushed it back.
    pub powershield: bool,
}

/// The model shown on frame `n` and the frame it started, looked up to `back` frames back
/// (`at` gives each frame; `None` where the fighter isn't in the game).
pub fn model(at: impl Fn(i32) -> Option<GuardFrame>, n: i32, back: i32) -> Option<(Model, i32)> {
    let now = at(n)?;
    let shown = match now.state {
        GUARD_ON | GUARD_REFLECT => Model::Raised,
        GUARD => Model::Held,
        GUARD_SET_OFF if !now.powershield => Model::Pushed,
        _ => return None,
    };
    // back to the frame the action was entered
    let entry = |state: u16, from: i32| {
        let mut k = from;
        while k > n - back {
            let Some(f) = at(k) else { break };
            if f.entered || at(k - 1).is_none_or(|p| p.state != state) {
                break;
            }
            k -= 1;
        }
        k
    };
    let mut start = entry(now.state, n);
    // a powershield raised from `GuardOn` keeps its model
    if now.state == GUARD_REFLECT && at(start - 1).is_some_and(|p| p.state == GUARD_ON) {
        start = entry(GUARD_ON, start - 1);
    }
    Some((shown, start))
}

/// What the shield is sized, faded and tinted by (`ftLoadCommonData` in `PlCo.dat`).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// A full shield's health.
    pub full_health: f32,
    /// The smallest a shield gets, as a share of its full size.
    pub smallest: f32,
    /// The size factor at no and at full trigger pressure.
    pub pressure_size: [f32; 2],
    /// The alpha at no trigger pressure (0 to 255).
    pub light_alpha: f32,
    /// The part of a trigger's way that counts as not pressed.
    pub dead_zone: f32,
    /// The colours by [`color_index`] (RGB).
    pub colors: Vec<[u8; 3]>,
    /// The second colours of a KO's blast, by [`color_index`] (RGB).
    pub ko_colors: Vec<[u8; 3]>,
    /// The KO blast model's scale.
    pub ko_size: f32,
}

/// Where the common data is in `ftLoadCommonData` and the colours.
const COLORS_AT: u32 = 0x48;
const KO_COLORS_AT: u32 = 0x4C;
const KO_SIZE_AT: u32 = 0x4F4;
/// The common data's numbers.
const FULL_HEALTH_AT: u32 = 0x260;
const SMALLEST_AT: u32 = 0x264;
const PRESSURE_SIZE_AT: u32 = 0x2D4;
const LIGHT_ALPHA_AT: u32 = 0x2F4;
const DEAD_ZONE_AT: u32 = 0x10;
/// How many colours there are (`fn_80160840` keeps indices below this).
const COLORS: usize = 5;
/// The computer players' colour; their shield's constant colour is grey, not white.
const GREY: [u8; 3] = [0x60, 0x60, 0x60];

impl Look {
    /// Read from `PlCo.dat`; `None` when it has no common data or its numbers are absurd.
    pub fn parse(a: &Archive) -> Result<Option<Look>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let (Some(data), Some(colors), Some(ko_colors)) = (
            a.ptr(root)?,
            a.ptr(root + COLORS_AT)?,
            a.ptr(root + KO_COLORS_AT)?,
        ) else {
            return Ok(None);
        };
        let f = |o: u32| a.f32(data + o).ok().filter(|v| v.is_finite());
        let look = (|| {
            Some(Look {
                full_health: f(FULL_HEALTH_AT).filter(|h| *h > 0.0)?,
                smallest: f(SMALLEST_AT)?,
                pressure_size: [f(PRESSURE_SIZE_AT)?, f(PRESSURE_SIZE_AT + 4)?],
                light_alpha: f(LIGHT_ALPHA_AT)?,
                dead_zone: f(DEAD_ZONE_AT).filter(|d| (0.0..1.0).contains(d))?,
                colors: Vec::new(),
                ko_colors: Vec::new(),
                ko_size: f(KO_SIZE_AT).filter(|s| *s > 0.0)?,
            })
        })();
        let Some(mut look) = look else { return Ok(None) };
        let rgb = |at: u32| -> Result<Vec<[u8; 3]>> {
            let b = a.bytes(at, COLORS * 4)?;
            Ok(b.as_chunks::<4>().0.iter().map(|c| [c[0], c[1], c[2]]).collect())
        };
        look.colors = rgb(colors)?;
        look.ko_colors = rgb(ko_colors)?;
        Ok(Some(look))
    }

    /// The shield joint's scale for a shield of `health` on a fighter whose full shield is `size`,
    /// its trigger pressed `pressure` (0 to 1) (`ftCo_80091D58`).
    pub fn scale(&self, health: f32, size: f32, pressure: f32) -> f32 {
        let [light, hard] = self.pressure_size;
        let left = health / self.full_health * (pressure * (hard - light) + light);
        ((1.0 - self.smallest) * left + self.smallest) * size
    }

    /// How hard a shield is held (0 to 1), its trigger having been at `triggers` since it was
    /// raised, the latest first (`ftCo_80092450`, `ftCo_800925A4`: one let go of keeps the last).
    pub fn pressure(&self, triggers: impl IntoIterator<Item = f32>) -> f32 {
        let held = |t: f32| (t - self.dead_zone) / (1.0 - self.dead_zone);
        let mut held = triggers.into_iter().map(held);
        held.find(|p| *p >= 0.0).unwrap_or(0.0).min(1.0)
    }

    /// The tinted meshes' constant alpha (0 to 1) at trigger pressure `pressure`.
    pub fn alpha(&self, pressure: f32) -> f32 {
        let a = self.light_alpha + (pressure * (255.0 - self.light_alpha)).trunc();
        f32::from(a.clamp(0.0, 255.0) as u8) / 255.0
    }

    /// The `tev0` colour and the constant colour (RGB, 0 to 1) of colour `index`.
    pub fn tint(&self, index: u8) -> Option<([f32; 3], [f32; 3])> {
        let c = *self.colors.get(usize::from(index))?;
        let k = if c == GREY { 0x80 } else { 0xFF };
        Some((c.map(unit), [unit(k); 3]))
    }

    /// A KO blast's constant colour and `tev0` colour (RGB, 0 to 1) for colour `index`
    /// (`ftCo_800D3680` and the other `Dead` entries).
    pub fn ko_tint(&self, index: u8) -> Option<([f32; 3], [f32; 3])> {
        let i = usize::from(index);
        Some((self.ko_colors.get(i)?.map(unit), self.colors.get(i)?.map(unit)))
    }
}

/// Tint the meshes of shield model `m` (`tree` its joints) posed as `meshes`: the player's
/// colour `tev0`, the constant colour `konst` at `alpha` (from [`Look::tint`], [`Look::alpha`]),
/// on the textures the game sets them on (`efLib_SetTevKonstColor`, `efLib_Cb_ApplyStoredAlpha`).
pub fn tint(
    meshes: &mut [WorldMesh],
    tree: &JointTree,
    m: Model,
    tev0: [f32; 3],
    konst: [f32; 3],
    alpha: f32,
) {
    set_tev(meshes, tree, m.joints(), m.texture(), konst, tev0, Some(alpha));
}

/// Set the TEV colours of texture `texture` of the meshes on the first `joints` children of the
/// model's root (as `efLib_SetTevKonstColor` does): `konst` and `tev0` (RGB), and the constant's
/// alpha when given.
pub fn set_tev(
    meshes: &mut [WorldMesh],
    tree: &JointTree,
    joints: usize,
    texture: usize,
    konst: [f32; 3],
    tev0: [f32; 3],
    alpha: Option<f32>,
) {
    let Some(root) = tree.joints.first() else { return };
    let on: Vec<usize> = root.children.iter().take(joints).copied().collect();
    for mesh in meshes.iter_mut().filter(|mesh| on.contains(&mesh.joint)) {
        let Some(Some(t)) = mesh.material.textures.get_mut(texture) else {
            continue;
        };
        if let Some(tev) = t.tev.as_mut() {
            let [r, g, b] = tev0;
            tev.tev0 = [r, g, b, tev.tev0[3]];
            let [r, g, b] = konst;
            tev.konst = [r, g, b, alpha.unwrap_or(tev.konst[3])];
        }
    }
}

fn unit(v: u8) -> f32 {
    f32::from(v) / 255.0
}

/// A player's shield colour (`gm_80160854`, kept below [`COLORS`] by `fn_80160840`): by port,
/// or by team colour (0 red, 1 blue, 2 green) in a team battle; grey for the computer outside
/// teams and on a team the game doesn't colour.
pub fn color_index(port: u8, team: Option<u8>, human: bool) -> u8 {
    let i = match team {
        Some(0) => {
            if human {
                0
            } else {
                5
            }
        }
        Some(1) => {
            if human {
                1
            } else {
                6
            }
        }
        Some(2) => {
            if human {
                3
            } else {
                8
            }
        }
        Some(3) => {
            if human {
                2
            } else {
                7
            }
        }
        Some(_) => 4,
        None if !human => 4,
        None => port.min(3),
    };
    i.min(COLORS as u8 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::{Builder, fuzz};

    fn frames(list: &[(u16, bool)]) -> impl Fn(i32) -> Option<GuardFrame> + '_ {
        move |n| {
            let &(state, entered) = list.get(usize::try_from(n).ok()?)?;
            Some(GuardFrame {
                state,
                entered,
                powershield: false,
            })
        }
    }

    #[test]
    fn a_trigger_let_go_of_keeps_its_last_pressure() {
        let look = Look {
            full_health: 60.0,
            smallest: 0.15,
            pressure_size: [1.0, 1.0],
            light_alpha: 128.0,
            dead_zone: 0.25,
            colors: Vec::new(),
            ko_colors: Vec::new(),
            ko_size: 1.0,
        };
        assert_eq!(look.pressure([1.0]), 1.0);
        assert_eq!(look.pressure([0.625, 1.0]), 0.5);
        assert_eq!(look.pressure([0.0, 0.1, 0.625, 1.0]), 0.5);
        assert_eq!(look.pressure([0.0, 0.0]), 0.0);
        assert_eq!(look.pressure([]), 0.0);
    }

    #[test]
    fn each_model_starts_with_its_action() {
        let list = [
            (14, false),
            (GUARD_ON, true),
            (GUARD_ON, false),
            (GUARD, true),
            (GUARD, false),
            (GUARD_SET_OFF, true),
            (GUARD_SET_OFF, false),
            (GUARD_SET_OFF, true),
            (GUARD, true),
            (GUARD_OFF, true),
        ];
        let at = frames(&list);
        let m = |n| model(&at, n, 60);
        assert_eq!(m(0), None);
        assert_eq!(m(2), Some((Model::Raised, 1)));
        assert_eq!(m(4), Some((Model::Held, 3)));
        assert_eq!(m(6), Some((Model::Pushed, 5)));
        // hit again while pushed back: starts again
        assert_eq!(m(7), Some((Model::Pushed, 7)));
        assert_eq!(m(8), Some((Model::Held, 8)));
        assert_eq!(m(9), None);
        // no further back than asked
        assert_eq!(model(&at, 4, 0), Some((Model::Held, 4)));
    }

    #[test]
    fn a_powershield_keeps_the_raised_model_and_shows_no_push() {
        let list = [
            (GUARD_ON, true),
            (GUARD_ON, false),
            (GUARD_REFLECT, true),
            (GUARD_REFLECT, false),
        ];
        let at = frames(&list);
        assert_eq!(model(&at, 3, 60), Some((Model::Raised, 0)));
        // straight into it (from standing): its own start
        let list = [(14, false), (GUARD_REFLECT, true), (GUARD_REFLECT, false)];
        assert_eq!(model(frames(&list), 2, 60), Some((Model::Raised, 1)));
        let pushed = |n| {
            (n == 0).then_some(GuardFrame {
                state: GUARD_SET_OFF,
                entered: true,
                powershield: true,
            })
        };
        assert_eq!(model(pushed, 0, 60), None);
    }

    #[test]
    fn colours_by_port_team_and_player_kind() {
        assert_eq!(color_index(0, None, true), 0);
        assert_eq!(color_index(3, None, true), 3);
        assert_eq!(color_index(7, None, true), 3);
        assert_eq!(color_index(1, None, false), 4);
        // teams: red, blue, green; the computer on a team is grey
        assert_eq!(color_index(3, Some(0), true), 0);
        assert_eq!(color_index(0, Some(1), true), 1);
        assert_eq!(color_index(0, Some(2), true), 3);
        assert_eq!(color_index(0, Some(1), false), 4);
    }

    fn archive() -> Builder {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        let data = b.alloc(0x500);
        b.put_ptr(root, data);
        b.put_f32(data + FULL_HEALTH_AT, 60.0);
        b.put_f32(data + SMALLEST_AT, 0.25);
        b.put_f32(data + PRESSURE_SIZE_AT, 1.5);
        b.put_f32(data + PRESSURE_SIZE_AT + 4, 1.0);
        b.put_f32(data + LIGHT_ALPHA_AT, 100.0);
        let colors = b.alloc(COLORS * 4);
        b.put_bytes(
            colors,
            &[
                255, 0, 0, 0, 0, 0, 255, 0, 255, 255, 0, 0, 0, 255, 0, 0, 0x60, 0x60, 0x60, 0,
            ],
        );
        b.put_ptr(root + COLORS_AT, colors);
        let ko = b.alloc(COLORS * 4);
        b.put_bytes(ko, &[1, 2, 3, 0, 4, 5, 6, 0]);
        b.put_ptr(root + KO_COLORS_AT, ko);
        b.put_f32(data + KO_SIZE_AT, 1.25);
        b.public("ftLoadCommonData", root);
        b
    }

    #[test]
    fn sized_faded_and_tinted_as_the_game() {
        let a = Archive::parse(&archive().build()).unwrap();
        let look = Look::parse(&a).unwrap().unwrap();
        // full, hard: the whole size; empty: the smallest share
        assert_eq!(look.scale(60.0, 10.0, 1.0), 10.0);
        assert_eq!(look.scale(0.0, 10.0, 1.0), 2.5);
        // half, lightly pressed: bigger
        assert_eq!(look.scale(30.0, 10.0, 0.0), (0.75 * 0.75 + 0.25) * 10.0);
        assert_eq!(look.alpha(1.0), 1.0);
        assert_eq!(look.alpha(0.0), 100.0 / 255.0);
        assert_eq!(look.tint(1), Some(([0.0, 0.0, 1.0], [1.0; 3])));
        assert_eq!(
            look.tint(4),
            Some(([0x60 as f32 / 255.0; 3], [0x80 as f32 / 255.0; 3]))
        );
        assert_eq!(look.tint(5), None);
        assert_eq!(look.ko_size, 1.25);
        assert_eq!(look.ko_tint(1), Some(([4, 5, 6].map(unit), [0.0, 0.0, 1.0])));
    }

    #[test]
    fn damaged_files_never_panic() {
        fuzz(&archive(), |a| {
            let _ = Look::parse(a);
        });
    }
}
