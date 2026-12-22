//! The fighters' colour animations in the 3D view (see `svr_render3d::colanim`): each frame,
//! every fighter's two slots are run from a while back to the frame shown. They are started by
//! the fighters' scripts, by changes of action state and body state, by hits (by their element
//! and strength), by powershields and by the invincibility the replay records.

use super::super::twod::frames::{GameFrames, Hurtbox, PlayerState};
use super::effects::{into_the_floor, landing, let_go, shield_hit, state_at, unmoved};
use super::fighters::{Fighter, shown};
use super::items::Places;
use super::wear;
use glam::Vec3;
use svr_core::Frame;
use svr_render3d::charged;
use svr_render3d::colanim::{self, Lasting, Look, Table, id};
use svr_render3d::copies::KIRBY;
use svr_render3d::effects::events::{Begins, begins, damage_frames, script_events, swallowed};
use svr_render3d::effects::hits::element;
use svr_render3d::item::ItemLibrary;
use svr_render3d::material::{LightUse, Lighting};
use svr_render3d::rollout;
use svr_render3d::script::Event;
use svr_render3d::shake::Shaking;
use svr_render3d_gl::Glow;

/// How far back the animations are run: longer than the ones that end by themselves last.
const LOOKBACK: i32 = 240;

/// How far back the start of the action is looked for that a full charge's glow began with.
const LONGEST_GLOW: i32 = 1800;

/// The damage actions (`DamageHi1` to `DamageFlyRoll`): their value is the hitstun left.
const DAMAGE: std::ops::RangeInclusive<u16> = 75..=91;
/// `DamageIce`.
const FROZEN: u16 = 325;

/// Coming back on the platform.
const REBIRTH: u16 = 12;

/// One fighter's colour animations on a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Colors {
    /// What it looks like now.
    pub look: Look,
    /// The effects its animations started since `from` (frame, the script's effect).
    pub effects: Vec<(Frame, Event)>,
    /// The background's colour animations its hits started (see [`colanim::background`]).
    pub background: Vec<(Frame, u8)>,
    /// How far it is shaken from its place now (x, y).
    pub shake: [f32; 2],
}

/// The colour animations of every fighter (as `fighters`) on `frame`, with the effects they
/// started from `effects_from` on.
pub fn run(
    table: Option<&Table>,
    fighters: &[Fighter],
    items: &ItemLibrary,
    game: &GameFrames,
    frame: Frame,
    effects_from: Frame,
) -> Vec<Colors> {
    run_long(table, fighters, items, game, frame, effects_from, LOOKBACK)
}

/// [`run`], looking `back` this many frames.
pub fn run_long(
    table: Option<&Table>,
    fighters: &[Fighter],
    items: &ItemLibrary,
    game: &GameFrames,
    frame: Frame,
    effects_from: Frame,
    back: i32,
) -> Vec<Colors> {
    let Some(table) = table else {
        return vec![Colors::default(); fighters.len()];
    };
    let places = &Places::new(items, fighters, game);
    (0..fighters.len())
        .map(|k| one(table, fighters, places, game, k, frame, effects_from, back))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn one(
    table: &Table,
    fighters: &[Fighter],
    places: &Places,
    game: &GameFrames,
    k: usize,
    frame: Frame,
    effects_from: Frame,
    back: i32,
) -> Colors {
    let f = &fighters[k];
    let Some(track) = game.players.get(f.track) else {
        return Colors::default();
    };
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let state = |n: Frame| -> Option<PlayerState> {
        let s = track.at(usize::try_from(n - game.first).ok()?)?;
        shown(&models, k, s.character).then_some(*s)
    };
    let mut from = (frame - back).max(game.first);
    // the glow of a full charge, while a Kirby has the ability it is of
    let full = |n: Frame| -> Option<u8> {
        let i = usize::try_from(n - game.first).ok()?;
        let of = f.cues.full(i)?;
        let copy = || {
            let copy = wear::on(f, i)?.copy?;
            Some(f.assets.copies.get(usize::from(copy))?.code == of)
        };
        if f.assets.code == KIRBY && copy() != Some(true) {
            return None;
        }
        charged::glow(&f.assets.code, of)
    };
    // (it goes on from the start of the action, however long that is ago)
    if full(from).is_some()
        && let Some(now) = state(from).map(|s| s.state)
    {
        let before = (from - LONGEST_GLOW..from).rev();
        let same = before.take_while(|&n| state(n).is_some_and(|s| s.state == now));
        from = same.last().unwrap_or(from).max(game.first);
    }
    let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
    let mut events = script_events(&f.assets.code, at, |st| f.assets.script(st), from, frame)
        .into_iter()
        .peekable();
    let mut hits = damage_frames(|n| state(n).map(|s| s.percent), from, frame);
    hits.retain(|&n| {
        !state(n - 1)
            .zip(state(n))
            .is_some_and(|(b, s)| unmoved(&b, &s) || into_the_floor(&b, &s))
    });
    let mut anim = colanim::Fighter::default();
    let mut body = 0u8;
    let mut out = Colors::default();
    let mut spawned = Vec::new();
    // which of the body's parts the next effect starts at (the game counts from the start of a
    // life, here from the last hit that burns, shocks or freezes)
    let mut turn = 0;
    // the last hit it took, and the smash attack it holds: since when, for how long, its colours
    let mut hit: Option<(Frame, Shaking)> = None;
    let mut charge: Option<(Frame, i32, u8)> = None;
    for n in from..=frame {
        let Some(now) = state(n) else {
            // not in the game (dead, or the other of Zelda and Sheik): starts afresh
            anim = colanim::Fighter::default();
            body = 0;
            while events.next_if(|(e, _)| *e <= n).is_some() {}
            continue;
        };
        let before = state(n - 1);
        // (a new life starts afresh)
        if now.state == REBIRTH && before.is_some_and(|b| b.state != REBIRTH) {
            anim = colanim::Fighter::default();
        }
        anim.full = full(n);
        if n == from {
            anim.state_changed(table);
        }
        let lasting = |body: u8| Lasting {
            invincible: now.hurtbox != Hurtbox::Vulnerable && body == 0,
        };
        spawned.clear();
        if hits.contains(&n) {
            turn = 0;
        }
        // The game runs the animations once a frame in its animation phase (`Fighter_procAnim`),
        // before input, physics and hits. A change of action state steps them once more
        // (`Fighter_ChangeMotionState`), then runs the new state's first script commands. So a
        // state entered when its animation ended (in that phase: its first frame shows age 0)
        // gets the frame's step after its commands; one entered later in the frame (age 1 on
        // its first frame: by input, landing, a hit) gets none until the next frame.
        let looped = at(n).is_some_and(|s| s.looped);
        // (another idle animation isn't another action)
        let goes_on = looped || colanim::IDLE.contains(&now.state);
        let changed = before.is_some_and(|b| b.state != now.state || now.state_age < b.state_age && !goes_on);
        // (but for the techs and bounces, which show age 0 though the collision phase made them)
        let late = changed
            && !before.is_some_and(|b| {
                colanim::full_charge(&f.assets.code, b.state, now.state) || colanim::early(b.state, now.state)
            })
            && (now.state_age > 0.0
                || colanim::FROM_COLLISION.contains(&now.state)
                || before.is_some_and(|b| rollout::begins_late(&f.assets.code, b.state, now.state)));
        // the invincibility ran out: its pulse ends (`Fighter_procAnim`)
        if before.is_some_and(|b| b.hurtbox != Hurtbox::Vulnerable)
            && now.hurtbox == Hurtbox::Vulnerable
            && anim.slots[0].id == id::INVINCIBLE
        {
            anim.end(table, id::INVINCIBLE, Lasting { invincible: false });
        }
        if late {
            anim.step(table, lasting(body), &mut spawned);
        }
        if let (Some(a), Some(b)) = (state(n - 2), before)
            && b.hitlag <= 1.0
            && rollout::too_slow(&f.assets, b.state, b.x - a.x)
        {
            anim.state_changed(table);
        }
        if changed {
            let between = before.is_some_and(|b| {
                // (landings go faster than their animation)
                let earlier = state(n - 2).filter(|a| a.state == b.state && a.state_age < b.state_age);
                let rate = earlier.map_or(1.0, |a| b.state_age - a.state_age);
                colanim::jumped_between(b.state, now.state)
                    || (colanim::stood_between(b.state, now.state)
                        || colanim::fell_between(b.state, now.state))
                        && f.assets.ran_out(b.state, b.state_age, rate)
            });
            let kept = before.is_some_and(|b| colanim::kept_from(&f.assets.code, b.state, now.state));
            let body_kept = before.is_some_and(|b| colanim::body_kept_from(b.state, now.state));
            let before = before.map(|b| (b.state, b.state_age));
            let begun = begins(&f.assets.code, before, (now.state, now.state_age));
            let kept = kept || begun == Begins::Carried && !colanim::reset_carried(&f.assets.code, now.state);
            if !kept {
                anim.state_changed(table);
                // an action carried on has run its last step's commands by then: their colours go
                if begun == Begins::Carried {
                    let colors = |e: &Event| matches!(e, Event::Color { .. } | Event::ColorEnd { .. });
                    while events.next_if(|(f, e)| *f <= n && colors(e)).is_some() {}
                }
            }
            if body != 0 && !body_kept {
                body = 0;
                anim.start(table, id::BODY_NORMAL, 0);
            }
            // (only an action whose animation starts from its first frame: not one that carries
            // on, nor one without an animation, which shows age -1)
            if begun == Begins::Anew && now.state_age >= 0.0 {
                anim.step(table, lasting(body), &mut spawned);
            }
            // (standing, falling or jumping did, whatever came after)
            if between {
                anim.step(table, lasting(body), &mut spawned);
            }
        }
        let set_body = |anim: &mut colanim::Fighter, state: u8| {
            let id = match state {
                1 => id::BODY_INVINCIBLE,
                2 => id::BODY_INTANGIBLE,
                _ => id::BODY_NORMAL,
            };
            anim.start(table, id, 0);
        };
        // (its age stands still while a smash is held)
        let held = state(n + 1)
            .is_some_and(|a| a.state == now.state && a.state_age == now.state_age && a.hitlag <= 0.0)
            && now.hitlag <= 0.0;
        let mut begins = false;
        while let Some((_, e)) = events.next_if(|(e, _)| *e <= n) {
            match e {
                Event::Charge { frames, color } if held => {
                    charge = Some((n, i32::from(frames), color));
                    begins = true;
                }
                Event::Color { id, frames } => {
                    anim.start(table, id, frames);
                }
                Event::ColorEnd { id } => anim.end(table, id, lasting(body)),
                Event::BodyState { state } => {
                    body = state;
                    set_body(&mut anim, state);
                }
                _ => {}
            }
        }
        // the body state the action's code sets once its first commands ran
        if changed && let Some(state) = colanim::body_on_entry(now.state) {
            body = state;
            set_body(&mut anim, state);
        }
        let own = before.filter(|_| changed).map(|b| b.state);
        // (a round of Sheik's charge with all the needles there starts the glow anew)
        if before.is_some_and(|b| {
            let round = b.state == now.state && now.state_age < b.state_age;
            round && charged::needles_go_round(&f.assets.code, now.state)
        }) && let Some(id) = full(n - 1)
        {
            anim.start(table, id, 0);
        }
        if let Some(id) = own.and_then(|b| charged::starts(&f.assets.code, b, now.state)) {
            anim.start(table, id, 0);
        }
        if changed && let Some(id) = colanim::on_entry(now.state, before.map(|b| b.state)) {
            anim.start(table, id, 0);
        }
        // invincible (a respawn, a throw) or intangible (the ledge, a tech on a wall, bouncing off
        // one) by a timer, not by the body state: the game starts the pulse when it sets the
        // timer, the same for both (`ftColl_8007B7A4`, `ftColl_8007B760`)
        // (stepping off the respawn platform: later on the frame)
        let respawned = changed && before.is_some_and(|b| matches!(b.state, 12 | 13)) && now.state > 13;
        let pulse = lasting(body).invincible
            && (before.is_some_and(|b| b.hurtbox != now.hurtbox)
                || changed && colanim::TIMED.contains(&now.state)
                || respawned);
        if pulse && !respawned {
            anim.start(table, id::INVINCIBLE, 0);
        }
        if !late {
            anim.step(table, lasting(body), &mut spawned);
        }
        if pulse && respawned {
            anim.start(table, id::INVINCIBLE, 0);
        }
        if let Some((since, frames, color)) = charge {
            // (0x7B has no colours: the game leaves it out)
            if begins && color != id::NO_CHARGE {
                anim.start(table, color, 0);
            } else if !begins && (!held || n - since >= frames) {
                charge = None;
                anim.end(table, color, lasting(body));
            }
        }
        // a powershield's flash, started by the hit, then stepped by the push-back's change of
        // action state
        if before.and_then(|b| shield_hit(&b, &now)) == Some(true) && anim.start(table, id::POWERSHIELD, 0) {
            anim.step(table, lasting(body), &mut spawned);
        }
        if hits.contains(&n) && !before.is_some_and(|b| swallowed(b.state, now.state)) {
            // the hit's flash, by its element and strength, run once at once (`ftCo_8008DA4C`)
            let (elem, knockback) = match landing(fighters, places, game, k, n) {
                Some((_, l)) => (l.element, l.knockback),
                None => (
                    let_go(fighters, game, k, n).unwrap_or(element::NORMAL),
                    super::effects::knockback(f, &now, usize::try_from(n - game.first).ok()),
                ),
            };
            // (freezing begins another action right after the hit's: no shaking, no flash)
            let frozen = elem == element::ICE && now.state == FROZEN;
            if now.hitlag > 0.0
                && !frozen
                && !matches!(
                    elem,
                    element::CAPE | element::DISABLE | element::NAP | element::SLEEP
                )
            {
                let kind = match (elem, before.is_some_and(|b| b.airborne)) {
                    (element::ELECTRIC, _) => Shaking::Electric,
                    (_, true) => Shaking::Air,
                    _ => Shaking::Ground,
                };
                hit = Some((n, kind));
            }
            if let Some(id) = table.background_for_hit(elem, knockback) {
                out.background.push((n, id));
            }
            let level = table.levels.map_or(0, |l| l.level(knockback));
            // (one that turns somebody round and does nothing else has none)
            let turned = elem == element::CAPE && !DAMAGE.contains(&now.state);
            if !turned && !frozen && anim.start(table, colanim::for_hit(elem, level), 0) {
                anim.step(table, lasting(body), &mut spawned);
                // let go of by a throw, in the thrower's animation phase: a fighter whose own
                // comes after that (its action is a step further then) has this frame's step yet
                if changed && now.hitlag <= 0.0 && now.state_age >= 2.0 {
                    anim.step(table, lasting(body), &mut spawned);
                }
            }
        }
        for e in &mut spawned {
            if let Event::Gfx {
                bone, common_bone, ..
            } = e
                && let Some(part) = f.assets.spread.part(*bone, &mut turn)
            {
                (*bone, *common_bone) = (part, false);
            }
        }
        if n >= effects_from {
            out.effects.extend(spawned.drain(..).map(|e| (n, e)));
        }
    }
    out.look = anim.look();
    if let Some(shakes) = &table.shakes
        && let Some(now) = state(frame)
    {
        let mut add = |[x, y]: [f32; 2]| {
            out.shake[0] += x;
            out.shake[1] += y;
        };
        if let Some((n, kind)) = hit
            && let Some(hitlag) = state(n).map(|s| s.hitlag)
        {
            let [x, y] = shakes.hit(kind, hitlag, frame - n);
            add([x * if now.facing < 0.0 { -1.0 } else { 1.0 }, y]);
        }
        if let Some((n, _, _)) = charge {
            add(shakes.charge(frame - n));
        }
    }
    // dev aid for checking colour animations against the game
    if std::env::var_os("SVR_FX_DEBUG").is_some() {
        let ids = anim.slots.each_ref().map(|s| s.id);
        let st = state(frame).map(|s| (s.state, s.state_age));
        eprintln!(
            "colours: frame {frame} fighter {k} {st:?} ids {ids:?} {:?}",
            out.look
        );
    }
    out
}

/// The colour (RGBA, 0..1) the strong hits in `colors` lay over the picture on `frame`.
pub fn background(table: Option<&Table>, colors: &[Colors], frame: Frame) -> Option<[f32; 4]> {
    let mut started: Vec<(Frame, u8)> = colors.iter().flat_map(|c| c.background.iter().copied()).collect();
    started.sort_by_key(|(f, _)| *f);
    colanim::background(table?, &started, frame)
}

/// The colour a fighter is mixed toward: its team shade (`1` light, `2` dark) with its colour
/// animation's colour, as the game mixes them (`[r, g, b, amount]`, amount 0 none).
pub fn tint(table: Option<&Table>, shade: u8, look: &Look) -> [f32; 4] {
    let shade = usize::from(shade)
        .checked_sub(1)
        .and_then(|i| table?.shades.get(i).copied());
    colanim::mixed(shade, look.color).unwrap_or([0.0; 4])
}

/// The light a colour animation shines on a fighter `turned` around the vertical (π/2 facing
/// right), as the game places it (`ftCo_8009F5AC`): turned with it.
pub fn light(look: &Look, turned: f32) -> Option<Shine> {
    let l = look.light?;
    let [x, yz] = l.rot.map(f32::to_radians);
    let x = x * turned / std::f32::consts::FRAC_PI_2;
    let dir = Vec3::new(yz.cos() * x.sin(), yz.sin(), yz.cos() * x.cos());
    Some(if l.on_top {
        Shine::OnTop(Glow { rgba: l.rgba, dir })
    } else {
        let [r, g, b, _] = l.rgba;
        Shine::Alone(LightUse::infinite(dir, [r, g, b], true, false))
    })
}

/// How a colour animation's light lights a fighter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shine {
    /// Added over the colours the scene's lights give.
    OnTop(Glow),
    /// The only light besides the scene's ambient one.
    Alone(LightUse),
}

impl Shine {
    /// What a fighter lit by `scene` is lit with, if this changes it.
    pub fn lighting(&self, scene: &Lighting) -> Option<Lighting> {
        match self {
            Shine::OnTop(_) => None,
            Shine::Alone(l) => Some(Lighting {
                ambient: scene.ambient,
                lights: vec![*l],
            }),
        }
    }

    pub fn glow(&self) -> Option<Glow> {
        match self {
            Shine::OnTop(g) => Some(*g),
            Shine::Alone(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_turns_with_the_fighter() {
        let look = Look {
            color: None,
            light: Some(colanim::Light {
                rgba: [1.0; 4],
                rot: [90.0, 0.0],
                on_top: true,
            }),
        };
        let dir = |facing: f32| {
            light(&look, facing * std::f32::consts::FRAC_PI_2)
                .and_then(|s| s.glow())
                .map(|g| g.dir)
        };
        let (right, left) = (dir(1.0), dir(-1.0));
        assert!(right.is_some_and(|d| (d - Vec3::X).length() < 1e-5), "{right:?}");
        assert!(left.is_some_and(|d| (d + Vec3::X).length() < 1e-5), "{left:?}");
        assert_eq!(light(&Look::default(), 1.0), None);
    }

    #[test]
    fn a_light_not_on_top_is_the_only_one() {
        let look = Look {
            color: None,
            light: Some(colanim::Light {
                rgba: [1.0, 0.5, 0.0, 1.0],
                rot: [0.0, 0.0],
                on_top: false,
            }),
        };
        let scene = Lighting::default();
        let lit = light(&look, 1.0).and_then(|s| s.lighting(&scene)).unwrap();
        assert_eq!(lit.ambient, scene.ambient);
        assert_eq!(lit.lights.len(), 1);
        assert_eq!(lit.lights[0].color, [1.0, 0.5, 0.0]);
        assert!(!lit.lights[0].specular);
    }

    #[test]
    fn no_table_no_tint_but_the_animation_colour() {
        let look = Look {
            color: Some([1.0, 1.0, 0.0, 0.5]),
            light: None,
        };
        assert_eq!(tint(None, 1, &look), [1.0, 1.0, 0.0, 0.5]);
        assert_eq!(tint(None, 0, &Look::default()), [0.0; 4]);
    }
}
