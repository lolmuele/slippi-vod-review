use super::shield::{Ending, FromShield, How, advantage, best, from_shield, punish, stun};
use super::*;
use svr_render3d::iso::GameFiles;

fn hitbox(id: u8, damage: u16) -> Event {
    Event::Hitbox(Hitbox {
        id,
        bone: 0,
        common_bone: false,
        damage,
        size: 3.0,
        offset: Default::default(),
        angle: 361,
        growth: 100,
        set_knockback: 0,
        base_knockback: 0,
        element: 0,
        severity: 0,
        sound: 0,
        ignore_scale: false,
        clanks: true,
        shield_damage: 0,
        hits_ground: true,
        hits_air: true,
    })
}

fn script(events: &[(f32, Event)]) -> Script {
    Script {
        events: events.to_vec(),
        ..Script::default()
    }
}

fn var(value: u32) -> Event {
    Event::Var { idx: 0, value }
}

fn span(first: u32, last: u32) -> Span {
    Span { first, last }
}

/// A sex kick: 12 % on 4-7, 9 % on 8-31, lag from 4 to 36, free on 42.
fn nair() -> Move {
    let s = script(&[
        (4.0, var(1)),
        (4.0, hitbox(0, 12)),
        (4.0, hitbox(1, 12)),
        (8.0, hitbox(0, 9)),
        (8.0, hitbox(1, 9)),
        (32.0, Event::HitboxesOff),
        (37.0, var(0)),
        (42.0, Event::Interrupt),
    ]);
    Move::new(65, "AttackAirN", 50.0, &s)
}

fn character(moves: Vec<Move>) -> Character {
    let mut c = Character {
        jumpsquat: 3,
        weight: 75.0,
        landing_lag: [15, 22, 20, 18, 18],
        landing: 4,
        moves: vec![None; 400],
    };
    for m in moves {
        let at = usize::from(m.state);
        c.moves[at] = Some(m);
    }
    c
}

#[test]
fn a_move_is_what_its_script_says() {
    let m = nair();
    assert_eq!((m.total, m.iasa, m.free()), (49, Some(42), 42));
    assert_eq!(m.startup(), Some(4));
    assert_eq!(m.active(), [span(4, 31)]);
    assert_eq!(m.hits.len(), 2);
    assert_eq!((m.hits[0].last, m.hits[0].damage()), (7, 12));
    assert_eq!(m.hit_at(8).map(Hit::damage), Some(9));
    assert_eq!((m.hit_at(3), m.hit_at(32)), (None, None));
    // it auto-cancels before and after
    assert_eq!(m.lag_window, Some((4, 36)));
    assert_eq!(
        [3, 4, 36, 37].map(|f| m.lands_with_lag(f)),
        [false, true, true, false]
    );
}

#[test]
fn hits_apart_changes_and_what_never_ends() {
    let s = script(&[
        (-1.0, Event::BodyState { state: 2 }),
        (-1.0, hitbox(0, 5)),
        (2.0, Event::HitboxOff { id: 0 }),
        (3.0, Event::BodyState { state: 0 }),
        (5.0, hitbox(1, 3)),
        (6.0, Event::HitboxDamage { id: 1, damage: 4 }),
        (30.0, Event::Interrupt),
    ]);
    let m = Move::new(360, "SpecialLwStart", 11.0, &s);
    // what runs as the action starts is on its first frame
    assert_eq!(m.active(), [span(1, 1), span(5, 10)]);
    assert_eq!(
        m.hits
            .iter()
            .map(|h| (h.first, h.last, h.damage()))
            .collect::<Vec<_>>(),
        [(1, 1, 5), (5, 5, 3), (6, 10, 4)]
    );
    assert_eq!(m.invulnerable, [span(1, 2)]);
    // a cut that would come after the end isn't one
    assert_eq!((m.iasa, m.free()), (None, 11));
    // the variable means something else in a special
    assert_eq!(
        Move::new(341, "SpecialN", 20.0, &script(&[(3.0, var(1))])).lag_window,
        None
    );
}

#[test]
fn nothing_breaks_on_an_odd_script() {
    let m = Move::new(44, "Attack11", f32::NAN, &Script::default());
    assert_eq!((m.total, m.startup(), m.free()), (1, None, 2));
    // still on at the end, after the end, and all at once
    let s = script(&[
        (90.0, hitbox(0, 1)),
        (90.0, Event::HitboxesOff),
        (95.0, hitbox(0, 1)),
    ]);
    assert_eq!(Move::new(44, "Attack11", 10.0, &s).hits, []);
}

#[test]
fn grabs_begin_a_frame_earlier() {
    let s = script(&[(6.0, hitbox(0, 0)), (8.0, Event::HitboxesOff)]);
    let grab = Move::new(212, "Catch", 30.0, &s);
    assert_eq!(grab.active(), [span(6, 7)]);
    assert_eq!((grab.startup(), grab.nth(7)), (Some(7), 8));
    let c = character(vec![grab.clone()]);
    assert_eq!(best(&c, &grab), None, "a shield doesn't stop a grab");
}

#[test]
fn shield_stun_is_the_known_formula() {
    let known = |d: u16| ((0.45 * f64::from(d) + 2.0) * 200.0 / 201.0) as u32;
    for d in 0..60 {
        assert_eq!(stun(d), known(d), "{d}");
    }
    assert_eq!([stun(3), stun(12), stun(18)], [3, 7, 10]);
}

#[test]
fn who_acts_first_after_a_block() {
    let c = character(vec![nair()]);
    let m = c.state(65).unwrap();
    let lands = |on, l_cancelled| Ending::Lands { on, l_cancelled };
    // 7 frames of stun; an L-cancelled landing right after the hit takes 7
    assert_eq!(advantage(&c, m, 7, lands(0, true)), Some(0));
    assert_eq!(advantage(&c, m, 7, lands(8, false)), Some(-8));
    // 3 frames later to the ground
    assert_eq!(advantage(&c, m, 7, lands(11, true)), Some(-3));
    // auto-cancelled: free on 42 or a plain landing
    assert_eq!(advantage(&c, m, 31, lands(37, true)), Some(6 + 1 - (6 + 4)));
    assert_eq!(advantage(&c, m, 7, Ending::Out), Some(7 + 1 - 35));
    assert_eq!(advantage(&c, m, 32, Ending::Out), None);
    assert_eq!(best(&c, m), Some(0));
}

#[test]
fn what_punishes_a_late_attacker() {
    let grab = Move::new(212, "Catch", 30.0, &script(&[(6.0, hitbox(0, 0))]));
    let shine = Move::new(365, "SpecialAirLwStart", 4.0, &script(&[(-1.0, hitbox(0, 5))]));
    let c = character(vec![nair(), grab, shine]);
    let of = |how, state, frames| FromShield { how, state, frames };
    assert_eq!(
        from_shield(&c),
        [
            of(How::DownSpecial, 365, 4),
            of(How::Grab, 212, 7),
            of(How::Aerial, 65, 7)
        ]
    );
    assert_eq!(punish(&c, -3), None);
    assert_eq!(punish(&c, -4).map(|o| o.how), Some(How::DownSpecial));
    assert_eq!(punish(&c, 2), None);
}

/// The frames these moves hit on and their length, (internal character, state, frames, length), an
/// extract of libmelee's `melee/framedata.csv` (commit 1da9796), recorded from the running game:
/// <https://github.com/altf4/libmelee>, © its contributors, LGPL-3.0; distributed here under
/// GPL-3.0-or-later.
type Known = (u8, u16, &'static [(u32, u32)], u32);
#[rustfmt::skip]
const LIBMELEE: [Known; 50] = [
    // Fox
    (1, 44, &[(2, 3)], 17),
    (1, 56, &[(5, 11)], 23),
    (1, 57, &[(7, 9)], 29),
    (1, 63, &[(7, 17)], 41),
    (1, 64, &[(6, 10)], 49),
    (1, 65, &[(4, 31)], 49),
    (1, 66, &[(6, 8), (16, 18), (24, 26), (33, 35), (43, 45)], 59),
    (1, 67, &[(4, 19)], 39),
    (1, 68, &[(8, 9), (11, 14)], 39),
    (1, 69, &[(5, 6), (8, 9), (11, 12), (14, 15), (17, 18), (20, 21), (23, 24)], 49),
    // Captain Falcon
    (2, 44, &[(3, 5)], 21),
    (2, 56, &[(17, 21)], 39),
    (2, 57, &[(10, 15)], 35),
    (2, 63, &[(21, 22), (27, 28)], 54),
    (2, 64, &[(19, 22), (29, 32)], 49),
    (2, 65, &[(7, 12), (20, 29)], 44),
    (2, 66, &[(14, 30)], 39),
    (2, 67, &[(10, 17)], 35),
    (2, 68, &[(6, 13)], 33),
    (2, 69, &[(16, 20)], 44),
    // Sheik
    (7, 44, &[(2, 3)], 17),
    (7, 56, &[(5, 10), (19, 24)], 33),
    (7, 57, &[(5, 8)], 29),
    (7, 63, &[(12, 12), (14, 16)], 47),
    (7, 64, &[(5, 9), (16, 19), (22, 24)], 49),
    (7, 65, &[(3, 30)], 48),
    (7, 66, &[(5, 7)], 33),
    (7, 67, &[(4, 19)], 37),
    (7, 68, &[(5, 20)], 39),
    (7, 69, &[(15, 33)], 48),
    // Jigglypuff
    (15, 44, &[(5, 6)], 17),
    (15, 56, &[(8, 14)], 23),
    (15, 57, &[(10, 12)], 39),
    (15, 63, &[(7, 10)], 54),
    (15, 64, &[(9, 10)], 54),
    (15, 65, &[(6, 28)], 49),
    (15, 66, &[(7, 22)], 39),
    (15, 67, &[(9, 12)], 39),
    (15, 68, &[(9, 12)], 39),
    (15, 69, &[(5, 6), (8, 9), (11, 12), (14, 15), (17, 18), (20, 21), (23, 24), (26, 27)], 49),
    // Marth
    (18, 44, &[(4, 7)], 27),
    (18, 56, &[(6, 12)], 39),
    (18, 57, &[(7, 9)], 49),
    (18, 63, &[(13, 16)], 54),
    (18, 64, &[(5, 7), (20, 22)], 64),
    (18, 65, &[(6, 7), (15, 21)], 49),
    (18, 66, &[(4, 7)], 33),
    (18, 67, &[(7, 11)], 39),
    (18, 68, &[(5, 8)], 45),
    (18, 69, &[(6, 9)], 59),
];

#[test]
fn the_disc_agrees_with_a_published_table() {
    let Some(mut files) = GameFiles::from_env() else {
        return;
    };
    let data = FrameData::load(&mut files).unwrap();
    assert_eq!(data.characters().count(), 27);
    for (id, state, hits, length) in LIBMELEE {
        let m = data.get(id).and_then(|c| c.state(state)).unwrap();
        let active: Vec<_> = m.active().iter().map(|s| (s.first, s.last)).collect();
        assert_eq!((&active[..], m.total), (hits, length), "{id} {}", m.name);
    }
    // slippi-js's landing lags, L-cancelled or not, of every character
    use crate::stats::framedata::{Aerial, landing_lag};
    let aerials = [
        Aerial::Nair,
        Aerial::Fair,
        Aerial::Bair,
        Aerial::Uair,
        Aerial::Dair,
    ];
    for (id, c) in data.characters() {
        for (state, aerial) in (65..).zip(aerials) {
            let ours = [false, true].map(|l| c.landing_lag_of(state, l));
            let (full, cancelled) = landing_lag(id, aerial).unwrap();
            assert_eq!(ours, [Some(full), Some(cancelled)], "{id} {state}");
        }
    }
    // what everybody knows: a shine out of a shield on 4 for Fox and 6 for Falco, Marth's up special
    let first = |id| from_shield(data.get(id).unwrap())[0];
    assert_eq!((first(1).how, first(1).frames), (How::DownSpecial, 4));
    assert_eq!((first(22).how, first(22).frames), (How::DownSpecial, 6));
    assert_eq!((first(18).how, first(18).frames), (How::UpSpecial, 6));
}
