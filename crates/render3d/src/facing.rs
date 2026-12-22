//! Which way a fighter's model is turned while the way it faces changes in the middle of an
//! action. The game turns the model as an action starts (`Fighter_ChangeMotionState`), and leaves
//! it so where the action's animation brings the fighter round itself: turning, rolling, a throw
//! or a kick backward. Other changes of facing turn the model along: a special move aimed the
//! other way, or a hit from behind that doesn't stop the fighter, which turns it bit by bit.
//!
//! Own code after the public decompilation's description (`ftCo_Turn_Anim`, `ftCo_Escape_Anim`,
//! `ftCo_ItemThrow_Anim`, `ftCo_800C37A0`, ...).

use std::f32::consts::{FRAC_PI_2, PI};

/// How many frames a hit from behind takes to turn a fighter round (`ftCommonData` +0x648).
const ROUND: usize = 8;
/// The fighters' own actions, their special moves.
const OWN_ACTIONS: u16 = 341;

/// One frame of a fighter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub state: u16,
    pub age: f32,
    pub facing: f32,
    pub percent: f32,
}

/// Whether the animation of fighter `code`'s action `state` turns it round, not its code: facing
/// the other way halfway through doesn't turn the model.
pub fn stays(code: &str, state: u16) -> bool {
    match state {
        // turning, turning in a run; attacks in the air, throwing items, throws, dodges
        18 | 19 | 65..=69 | 94..=120 | 219..=222 | 233..=236 => true,
        OWN_ACTIONS.. => match code {
            // carrying: turning, then throws
            "Dk" => matches!(state, 345 | 355 | 361..=368),
            // attacks in her float
            "Pe" => (344..=348).contains(&state),
            // the claw's throws
            "Kp" => matches!(state, 351 | 352 | 357 | 358),
            // attacks in the air, Oil Panic
            "Gw" => matches!(state, 347..=349 | 375..=380),
            _ => false,
        },
        _ => false,
    }
}

/// Whether `state` going on in the air or on the ground as another (at the same age) leaves the
/// model as it was turned.
fn goes_on(code: &str, state: u16) -> bool {
    match state {
        94..=120 => true,
        OWN_ACTIONS.. => matches!(code, "Dk" | "Kp") && stays(code, state),
        _ => false,
    }
}

/// What the fighter did on the first frame of the action it is in on frame `i` (`now`).
fn start(code: &str, i: usize, now: Moment, at: &impl Fn(usize) -> Option<Moment>) -> Moment {
    let (mut j, mut first) = (i, now);
    while let Some(p) = j.checked_sub(1).and_then(at) {
        let same = p.state == first.state && first.age >= p.age;
        let on = p.state != first.state
            && goes_on(code, p.state)
            && goes_on(code, first.state)
            && first.age > 1.01
            && (first.age - p.age).abs() <= 1.6;
        if !same && !on {
            break;
        }
        (j, first) = (j - 1, p);
    }
    first
}

/// Laid in an egg, spat out as a star: its facing changes once the action has turned the model.
const CARRIED_OFF: [u16; 4] = [277, 290, 291, 332];

/// How fighter `code`'s model is turned about the vertical on frame `i` (a quarter turn for
/// facing right), and how far its body (`FtPart_TransN`) is on its way round on top of that.
/// `at(j)`: what it did on frame `j`. `led`: a Nana that does as Popo did some frames ago, down
/// to the way he faced, which doesn't turn her model (`ftCo_800B0AF4`).
pub fn turned(code: &str, led: bool, i: usize, at: impl Fn(usize) -> Option<Moment>) -> Option<(f32, f32)> {
    let now = at(i)?;
    if CARRIED_OFF.contains(&now.state) {
        let before = (0..i).rev().map_while(&at).find(|p| p.state != now.state);
        return Some((before.unwrap_or(now).facing * FRAC_PI_2, 0.0));
    }
    if stays(code, now.state) || led && now.state < OWN_ACTIONS {
        return Some((start(code, i, now, &at).facing * FRAC_PI_2, 0.0));
    }
    let facing = now.facing * FRAC_PI_2;
    if now.state >= OWN_ACTIONS {
        return Some((facing, 0.0));
    }
    // it faces the other way soon, in the same action and not by another hit
    let mut last = now;
    for k in 1..ROUND - 1 {
        let Some(next) = at(i + k).filter(|n| n.state == now.state && n.percent <= last.percent + 0.01)
        else {
            break;
        };
        if next.facing * now.facing < 0.0 {
            return Some((facing, PI * (ROUND - 1 - k) as f32 / ROUND as f32));
        }
        last = next;
    }
    Some((facing, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(code: &str, led: bool, frames: &[(u16, f32, f32)]) -> Vec<(i32, i32)> {
        let at = |j: usize| {
            frames.get(j).map(|&(state, age, facing)| Moment {
                state,
                age,
                facing,
                percent: 10.0,
            })
        };
        let all = (0..frames.len()).filter_map(|i| turned(code, led, i, at));
        let round = |a: f32| a.to_degrees().round() as i32;
        all.map(|(a, b)| (round(a), round(b))).collect()
    }

    #[test]
    fn the_animation_turns_it_in_a_turn() {
        // standing, turning (faces left on its third frame), running off
        let f = [
            (14, 0.0, 1.0),
            (18, 1.0, 1.0),
            (18, 2.0, 1.0),
            (18, 3.0, -1.0),
            (20, 0.0, -1.0),
        ];
        assert_eq!(
            run("Fx", false, &f),
            [(90, 0), (90, 0), (90, 0), (90, 0), (-90, 0)]
        );
        // the same action again is another start
        let f = [(18, 1.0, 1.0), (18, 2.0, -1.0), (18, 1.0, -1.0), (18, 2.0, 1.0)];
        assert_eq!(run("Fx", false, &f), [(90, 0), (90, 0), (-90, 0), (-90, 0)]);
    }

    #[test]
    fn an_egg_stays_as_its_captive_was_turned() {
        let f = [
            (276, 20.0, 1.0),
            (277, 0.0, -1.0),
            (277, 1.0, -1.0),
            (277, 0.0, -1.0),
        ];
        assert_eq!(run("Fx", false, &f), [(90, 0); 4]);
    }

    #[test]
    fn a_throw_carried_off_an_edge_goes_on_as_it_was() {
        let f = [
            (109, 4.0, 1.0),
            (109, 5.0, -1.0),
            (113, 6.0, -1.0),
            (113, 7.0, -1.0),
            (29, 0.0, -1.0),
        ];
        assert_eq!(
            run("Cl", false, &f),
            [(90, 0), (90, 0), (90, 0), (90, 0), (-90, 0)]
        );
    }

    #[test]
    fn a_special_move_aimed_the_other_way_turns_the_model() {
        let f = [(354, 11.0, 1.0), (354, 12.0, 1.0), (354, 13.0, -1.0)];
        assert_eq!(run("Ca", false, &f), [(90, 0), (90, 0), (-90, 0)]);
        assert!(stays("Pe", 346) && !stays("Pe", 363) && !stays("Fx", 346));
    }

    #[test]
    fn a_hit_from_behind_turns_it_over_eight_frames() {
        let mut f = vec![(14, 0.0, 1.0); 9];
        f.extend([(14, 0.0, -1.0); 2]);
        let r = run("Fx", false, &f);
        assert_eq!(r[1..4], [(90, 0), (90, 0), (90, 23)]);
        assert_eq!(r[8..], [(90, 135), (-90, 0), (-90, 0)]);
    }

    #[test]
    fn nana_is_made_to_face_as_popo_did_without_being_turned() {
        // running, braking: his way of a while ago comes over her for three frames
        let f = [(21, 5.6, 1.0), (23, 0.0, -1.0), (23, 1.0, -1.0), (23, 2.0, 1.0)];
        assert_eq!(run("Nn", true, &f), [(90, 0), (-90, 0), (-90, 0), (-90, 0)]);
        // an attack begun by her buttons, after she was made to face left
        let f = [(42, 5.0, 1.0), (44, 1.0, -1.0), (44, 2.0, 1.0)];
        assert_eq!(run("Nn", true, &f), [(90, 0), (-90, 0), (-90, 0)]);
    }
}
