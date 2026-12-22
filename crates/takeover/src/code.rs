//! The Gecko codes that hand a player over to a controller. (Slippi's own playback codes are
//! GPL-3.0-or-later like this app; they are read from the user's install, not shipped.)
//!
//! Two of Slippi's playback codes run each frame of a replay:
//! - *fetch*, once per frame, asks Dolphin for the replay's next frame (and learns when it is over);
//! - *restore*, once per fighter, writes that frame's inputs over the ones the game just read
//!   from the controllers, and corrects the fighter where the replay disagrees with the game.
//!
//! Dolphin lets only one code sit at an address, and the last one installed wins. So ours go to the
//! same addresses: a few instructions of our own, then a copy of the installed code, which we skip
//! when it shouldn't run. Before the take-over nothing is skipped and the replay plays as always.

use crate::ppc::{Asm, When, add, addi, andi, cmpw, cmpwi, lbz, li, li32, lwz, mulli, slwi, srw, srwi, stb};
use crate::react::Reacts;
use svr_core::Frame;
use svr_core::msg::{Reaction, TakeOverRole};

/// Where Slippi's two codes sit, and the game's instruction each replaced (their last one).
const FETCH: Hook = Hook {
    address: 0x8016_d298,
    original: 0x881f_0008, // lbz r0, 8(r31)
};
const RESTORE: Hook = Hook {
    address: 0x8006_b0dc,
    original: 0x881f_2219, // lbz r0, 0x2219(r31)
};

/// Slippi's frame counter, from r13.
const FRAME: i32 = -0x49ac;
/// The controllers as the game last read them: one entry of `PAD_SIZE` bytes per port, with 0xff
/// at `PAD_ERROR` when nothing is plugged in.
const PADS: u32 = 0x804c_21cc;
const PAD_SIZE: i32 = 0x44;
const PAD_ERROR: i32 = 0x41;
/// In a fighter: the player's port, and the controller port it reads.
const PLAYER: i32 = 0x0c;
const CONTROLLER: i32 = 0x618;
/// What the fetch code leaves in its buffer when the game should go on.
const GO_ON: i32 = 1;

const NOP: u32 = 0x6000_0000;
const NAME: &str = "Take-over";

struct Hook {
    address: u32,
    original: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The first frame controllers play.
    pub frame: Frame,
    /// The last frame of the replay to use.
    pub last: Frame,
    pub roles: [TakeOverRole; 4],
    /// The controller port to try first.
    pub controller: Option<u8>,
    pub reaction: Reaction,
    /// |x| of the stage's ledges, if known: outside it, a player that reacts recovers.
    pub edge: Option<f32>,
}

/// The lines of a C2 code (insert at an address) in a GameSettings file, as instructions, without
/// the padding at its end.
fn installed(settings: &str, hook: &Hook) -> Option<Vec<u32>> {
    let head = format!("C2{:06X}", hook.address & 0x00ff_ffff);
    let hex = |s: Option<&str>| s.and_then(|s| u32::from_str_radix(s, 16).ok());
    let mut lines = settings.lines();
    let count = lines.by_ref().find_map(|l| {
        let mut parts = l.split_whitespace();
        let first = parts.next()?;
        first.eq_ignore_ascii_case(&head).then(|| hex(parts.next()))
    })??;
    let mut words = Vec::new();
    for line in lines.take(count as usize) {
        let mut parts = line.split_whitespace();
        words.push(hex(parts.next())?);
        words.push(hex(parts.next())?);
    }
    if words.len() != count as usize * 2 {
        return None;
    }
    while matches!(words.last(), Some(&0 | &NOP)) {
        words.pop();
    }
    (words.last() == Some(&hook.original)).then_some(words)
}

/// The offset in the first `op d, offset(a)` of `words` whose upper half is `upper`.
fn offset_of(words: &[u32], upper: u32) -> Option<i32> {
    let w = words.iter().find(|w| *w >> 16 == upper)?;
    Some(i32::from(*w as u16 as i16))
}

/// A C2 code as Gecko text lines.
fn lines(hook: &Hook, mut words: Vec<u32>) -> String {
    // The last word is where Dolphin puts the jump back; codes are whole lines of two words.
    if words.len().is_multiple_of(2) {
        words.push(NOP);
    }
    words.push(0);
    let mut out = format!(
        "{:08X} {:08X}\n",
        0xc200_0000 | hook.address & 0x01ff_ffff,
        words.len() / 2
    );
    for pair in words.chunks(2) {
        if let [a, b] = pair {
            out.push_str(&format!("{a:08X} {b:08X}\n"));
        }
    }
    out
}

/// `ours`, then the installed code. `ours` can jump to "installed", and to "skip" to run only the
/// game's own instruction.
fn wrap(mut ours: Asm, mut installed: Vec<u32>) -> Option<Vec<u32>> {
    let original = installed.pop()?;
    ours.label("installed")
        .put(installed)
        .label("skip")
        .put([original])
        .finish()
}

/// Four small numbers in one word, the first in the lowest bits, for a table in a register.
fn nibbles(values: [u32; 4]) -> u32 {
    values
        .iter()
        .enumerate()
        .fold(0, |word, (i, v)| word | v << (4 * i))
}

/// Which pick of the controllers each port gets: "you" first, then freed players, then the rest.
fn picks(roles: &[TakeOverRole; 4]) -> [u32; 4] {
    let mut out = [0; 4];
    let mut next = 0;
    let rank = |role: &TakeOverRole| match role {
        TakeOverRole::You => 0,
        TakeOverRole::Free => 1,
        TakeOverRole::Replay | TakeOverRole::Reacts => 2,
    };
    for wanted in 0..3 {
        for (pick, _) in out.iter_mut().zip(roles).filter(|(_, r)| rank(r) == wanted) {
            *pick = next;
            next += 1;
        }
    }
    out
}

/// The controller ports in the order they are tried.
fn port_order(first: Option<u8>) -> [u32; 4] {
    let first = u32::from(first.unwrap_or(0).min(3));
    let mut out = [first, 0, 0, 0];
    for (slot, port) in out[1..].iter_mut().zip((0..4).filter(|p| *p != first)) {
        *slot = port;
    }
    out
}

fn restore(plan: &Plan, installed: Vec<u32>) -> Option<Vec<u32>> {
    // `lwz r25, buffer(r13)` and the first `lbz r3, resync(r25)`: these move between versions.
    let buffer = offset_of(&installed, 0x832d)?;
    let resync = offset_of(&installed, 0x8879)?;
    let mut a = Asm::default();
    let ports = |role| {
        (0..)
            .zip(plan.roles)
            .filter(move |(_, r)| *r == role)
            .map(|(p, _)| p)
    };
    let reacts = Reacts {
        reaction: plan.reaction,
        you: ports(TakeOverRole::You).next().unwrap_or(-1),
        ports: ports(TakeOverRole::Reacts).collect(),
        edge: plan.edge,
        last: plan.last,
    };
    if !reacts.ports.is_empty() {
        reacts.start(&mut a);
    }
    // From one frame early, so the controller's previous frame is known at the take-over.
    a.put([lwz(3, FRAME, 13)])
        .put(li32(4, (plan.frame - 1) as u32))
        .put([cmpw(3, 4)])
        .branch(When::Less, "installed")
        .put([lbz(5, PLAYER, 31), cmpwi(5, 3)])
        .branch(When::Greater, "installed");
    // r6 = which pick this player gets. Then go over the ports twice, first the ones with a
    // controller and then the ones without, and take the r6th: every player gets another port.
    a.put([slwi(0, 5, 2)])
        .put(li32(6, nibbles(picks(&plan.roles))))
        .put([srw(6, 6, 0), andi(6, 6, 15)])
        .put(li32(9, PADS))
        .put(li32(11, nibbles(port_order(plan.controller))))
        .put([li(7, 0)])
        .label("port")
        // r12 = the port, r8 = 1 if nothing is plugged in, r0 = the round.
        .put([andi(8, 7, 3), slwi(8, 8, 2), srw(12, 11, 8), andi(12, 12, 15)])
        .put([mulli(8, 12, PAD_SIZE), add(8, 9, 8), lbz(8, PAD_ERROR, 8)])
        .put([addi(8, 8, 1), srwi(8, 8, 8), srwi(0, 7, 2), cmpw(8, 0)])
        .branch(When::NotEqual, "next")
        .put([cmpwi(6, 0)])
        .branch(When::Equal, "found")
        .put([addi(6, 6, -1)])
        .label("next")
        .put([addi(7, 7, 1), cmpwi(7, 8)])
        .branch(When::Less, "port")
        .label("found")
        .put([stb(12, CONTROLLER, 31)]);
    a.put(li32(4, plan.frame as u32))
        .put([cmpw(3, 4)])
        .branch(When::Less, "installed");
    // The game goes its own way now: correcting it towards the replay would undo that.
    a.put([lwz(6, buffer, 13), li(0, 0), stb(0, resync, 6)]);
    if !reacts.ports.is_empty() {
        reacts.play(&mut a);
    }
    a.put(li32(4, plan.last as u32))
        .put([cmpw(3, 4)])
        .branch(When::Greater, "skip");
    for port in ports(TakeOverRole::You).chain(ports(TakeOverRole::Free)) {
        a.put([cmpwi(5, port)]).branch(When::Equal, "skip");
    }
    wrap(a, installed)
}

fn fetch(plan: &Plan, installed: Vec<u32>) -> Option<Vec<u32>> {
    // `lwz r3, buffer(r13)`.
    let buffer = offset_of(&installed, 0x806d)?;
    let mut a = Asm::default();
    // After the replay's last frame, don't ask for more (the answer would end the game).
    a.put([lwz(3, FRAME, 13)])
        .put(li32(4, plan.last as u32))
        .put([cmpw(3, 4)])
        .branch(When::NotGreater, "installed")
        .put([lwz(3, buffer, 13), lwz(3, 0, 3), li(0, GO_ON), stb(0, 0, 3)])
        .branch(When::Always, "skip");
    wrap(a, installed)
}

/// Our user folder's `GameSettings/GALE01.ini` for a take-over, made from the playback Dolphin's
/// own `Sys/GameSettings/GALE01r2.ini`. `None` if that has no playback codes we know.
pub fn game_settings(slippi: &str, plan: &Plan) -> Option<String> {
    let restore = restore(plan, installed(slippi, &RESTORE)?)?;
    let fetch = fetch(plan, installed(slippi, &FETCH)?)?;
    Some(format!(
        "[Gecko]\n${NAME}\n{}{}[Gecko_Enabled]\n${NAME}\n",
        lines(&RESTORE, restore),
        lines(&FETCH, fetch)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use TakeOverRole::{Free, Reacts, Replay, You};
    use std::collections::HashMap;
    use svr_core::types::{After, Di, Tech};

    /// Stand-ins for Slippi's codes: what matters is the offsets, and a mark that they ran
    /// (`stb r0, 0x700(r31)`, `stb r0, 0x701(r31)`).
    const SETTINGS: &str = "[Gecko_Enabled]\n$Required: Slippi Playback\n[Gecko]\n\
        $Required: Slippi Playback [Fizzi]\n\
        C216D298 00000003 #Playback/Core/FetchGameFrame.asm\n\
        806DAFC0 38000001\n981F0701 881F0008\n60000000 00000000\n\
        040DEBE8 38000000 #Playback/Core/PreventDressRemoval.asm\n\
        C206B0DC 00000003 #Playback/Core/RestoreGameFrame.asm\n\
        832DAFC0 8879072F\n38000001 981F0700\n881F2219 00000000\n";

    const FIGHTER: u32 = 0x8100_0000;
    const R13: u32 = 0x804d_b6a0;
    const BUFFER: u32 = 0x8120_0000;
    const EXI: u32 = 0x8130_0000;

    fn plan(roles: [TakeOverRole; 4]) -> Plan {
        Plan {
            frame: 600,
            last: 5000,
            roles,
            controller: None,
            reaction: Reaction::default(),
            edge: Some(85.57),
        }
    }

    /// Where the code is in memory.
    const CODE: u32 = 0x8000_2000;

    /// Just enough of a PowerPC to run the codes.
    struct Machine {
        regs: [u32; 32],
        floats: [f32; 2],
        lr: u32,
        ctr: u32,
        /// Calls into the game: (address, r4).
        calls: Vec<(u32, u32)>,
        mem: HashMap<u32, u8>,
        order: std::cmp::Ordering,
    }

    impl Machine {
        fn new(frame: Frame, player: u8, plugged: [bool; 4]) -> Self {
            let mut m = Self {
                regs: [0; 32],
                floats: [0.0; 2],
                lr: 0,
                ctr: 0,
                calls: Vec::new(),
                mem: HashMap::new(),
                order: std::cmp::Ordering::Equal,
            };
            m.regs[13] = R13;
            m.regs[31] = FIGHTER;
            m.store32(R13.wrapping_add(FRAME as u32), frame as u32);
            m.store32(R13 - 0x5040, BUFFER);
            m.store32(BUFFER, EXI);
            m.mem.insert(BUFFER + 0x72f, 1);
            m.mem.insert(FIGHTER + 0xc, player);
            m.mem.insert(FIGHTER + 0x618, player);
            for (i, p) in (0..).zip(plugged) {
                m.mem.insert(PADS + i * 0x44 + 0x41, if p { 0 } else { 0xff });
            }
            m
        }

        fn store32(&mut self, at: u32, v: u32) {
            for (i, b) in (0..).zip(v.to_be_bytes()) {
                self.mem.insert(at + i, b);
            }
        }

        fn byte(&self, at: u32) -> u8 {
            self.mem.get(&at).copied().unwrap_or(0)
        }

        fn load32(&self, at: u32) -> u32 {
            u32::from_be_bytes([0, 1, 2, 3].map(|i| self.byte(at + i)))
        }

        fn install(&mut self, code: &[u32]) {
            for (i, w) in (0..).zip(code) {
                self.store32(CODE + i * 4, *w);
            }
        }

        fn run(&mut self, code: &[u32]) {
            let mut pc = 0i32;
            for _ in 0..4000 {
                let Some(&w) = code.get(pc as usize) else { return };
                let (d, a, b) = (
                    (w >> 21 & 31) as usize,
                    (w >> 16 & 31) as usize,
                    (w >> 11 & 31) as usize,
                );
                let imm = i32::from(w as u16 as i16);
                let next = CODE + (pc as u32 + 1) * 4;
                let at = self.regs[a].wrapping_add(imm as u32);
                let mut step = 1;
                match w >> 26 {
                    7 => self.regs[d] = self.regs[a].wrapping_mul(imm as u32),
                    10 => self.order = self.regs[a].cmp(&(w & 0xffff)),
                    11 => self.order = (self.regs[a] as i32).cmp(&imm),
                    14 => self.regs[d] = if a == 0 { imm as u32 } else { at },
                    15 => self.regs[d] = (imm as u32) << 16,
                    16 => {
                        let set = match a {
                            0 => self.order.is_lt(),
                            1 => self.order.is_gt(),
                            2 => self.order.is_eq(),
                            _ => panic!("condition {a}"),
                        };
                        if set == (d == 12) {
                            step = imm / 4;
                        }
                    }
                    18 => {
                        if w & 1 == 1 {
                            self.lr = next;
                        }
                        step = ((w & 0x03ff_fffc) << 6) as i32 >> 8;
                    }
                    19 => {
                        assert_eq!(w, 0x4e80_0421, "bctrl");
                        self.lr = next;
                        self.calls.push((self.ctr, self.regs[4]));
                        assert_eq!(self.regs[3], FIGHTER);
                        self.store32(FIGHTER + 0x1a94, self.regs[4]);
                        // What a function may leave behind.
                        self.regs[0] = 0xdead_beef;
                        self.regs[3..13].fill(0xdead_beef);
                    }
                    21 => {
                        let (sh, mb, me) = (b as u32, w >> 6 & 31, w >> 1 & 31);
                        assert!(mb <= me);
                        let mask = (u32::MAX >> mb) & (u32::MAX << (31 - me));
                        self.regs[a] = self.regs[d].rotate_left(sh) & mask;
                    }
                    24 => self.regs[a] = self.regs[d] | w & 0xffff,
                    28 => self.regs[a] = self.regs[d] & w & 0xffff,
                    31 => match w >> 1 & 0x3ff {
                        0 => self.order = (self.regs[a] as i32).cmp(&(self.regs[b] as i32)),
                        235 => self.regs[d] = self.regs[a].wrapping_mul(self.regs[b]),
                        339 => self.regs[d] = self.lr,
                        467 => self.ctr = self.regs[d],
                        266 => self.regs[d] = self.regs[a].wrapping_add(self.regs[b]),
                        536 => self.regs[a] = self.regs[d].checked_shr(self.regs[b]).unwrap_or(0),
                        x => panic!("instruction 31/{x}"),
                    },
                    32 => self.regs[d] = self.load32(at),
                    36 => self.store32(at, self.regs[d]),
                    34 => self.regs[d] = self.byte(at).into(),
                    38 => {
                        self.mem.insert(at, self.regs[d] as u8);
                    }
                    48 => self.floats[d] = f32::from_bits(self.load32(at)),
                    63 => self.order = self.floats[a].partial_cmp(&self.floats[b]).unwrap(),
                    op => panic!("instruction {op}"),
                }
                pc += step;
            }
            panic!("the code doesn't end");
        }
    }

    /// Run the restore code for one fighter: (the controller port it reads now, whether the
    /// replay's inputs were restored, whether it still gets corrected).
    fn restored(plan: &Plan, frame: Frame, player: u8, plugged: [bool; 4]) -> (u8, bool, bool) {
        let code = restore(plan, installed(SETTINGS, &RESTORE).unwrap()).unwrap();
        let mut m = Machine::new(frame, player, plugged);
        m.run(&code);
        (
            m.byte(FIGHTER + 0x618),
            m.byte(FIGHTER + 0x700) == 1,
            m.byte(BUFFER + 0x72f) == 1,
        )
    }

    #[test]
    fn the_player_is_handed_over_at_the_frame() {
        let p = plan([Replay, You, Replay, Replay]);
        let plugged = [true, false, false, false];
        assert_eq!(restored(&p, -123, 1, plugged), (1, true, true));
        assert_eq!(restored(&p, 598, 1, plugged), (1, true, true));
        // The controller is assigned a frame early; the replay still plays.
        assert_eq!(restored(&p, 599, 1, plugged), (0, true, true));
        assert_eq!(restored(&p, 600, 1, plugged), (0, false, false));
        // The others go on with the replay, uncorrected, until it ends.
        assert_eq!(restored(&p, 600, 0, plugged), (1, true, false));
        assert_eq!(restored(&p, 5000, 0, plugged), (1, true, false));
        assert_eq!(restored(&p, 5001, 0, plugged), (1, false, false));
    }

    #[test]
    fn a_take_over_near_the_start_compares_negative_frames() {
        let p = Plan {
            frame: -20,
            ..plan([You, Replay, Replay, Replay])
        };
        let one = [true, false, false, false];
        assert_eq!(restored(&p, -21, 0, one), (0, true, true));
        assert_eq!(restored(&p, -20, 0, one), (0, false, false));
        assert_eq!(restored(&p, 3, 0, one), (0, false, false));
    }

    #[test]
    fn everyone_gets_a_controller_port_of_their_own() {
        let role_sets = [
            [You, Replay, Replay, Replay],
            [Replay, Replay, You, Free],
            [Free, Free, Free, You],
        ];
        for roles in role_sets {
            for controller in [None, Some(0), Some(2), Some(3)] {
                for bits in 0..16u8 {
                    let plugged = [0, 1, 2, 3].map(|i| bits >> i & 1 == 1);
                    let p = Plan {
                        controller,
                        ..plan(roles)
                    };
                    let ports = [0, 1, 2, 3].map(|i| restored(&p, 700, i, plugged).0);
                    let mut sorted = ports;
                    sorted.sort();
                    assert_eq!(sorted, [0, 1, 2, 3], "{p:?} {plugged:?}");
                    let you = ports[roles.iter().position(|r| *r == You).unwrap()];
                    let wanted = controller
                        .filter(|c| plugged[usize::from(*c)])
                        .or_else(|| (0..4).find(|c| plugged[usize::from(*c)]))
                        .or(controller)
                        .unwrap_or(0);
                    assert_eq!(you, wanted, "{p:?} {plugged:?}");
                }
            }
        }
    }

    #[test]
    fn a_second_controller_goes_to_the_freed_player() {
        let p = plan([Replay, You, Free, Replay]);
        let ports = [0, 1, 2, 3].map(|i| restored(&p, 700, i, [false, true, false, true]));
        assert_eq!(ports.map(|x| x.0), [0, 1, 3, 2]);
        assert_eq!(ports.map(|x| x.1), [true, false, false, true]);
    }

    #[test]
    fn the_replays_end_does_not_end_the_game() {
        let code = fetch(&plan([You; 4]), installed(SETTINGS, &FETCH).unwrap()).unwrap();
        let run = |frame| {
            let mut m = Machine::new(frame, 0, [true; 4]);
            m.mem.insert(EXI, 2);
            m.run(&code);
            (m.byte(FIGHTER + 0x701) == 1, m.byte(EXI))
        };
        assert_eq!(run(5000), (true, 2), "the installed code asks Dolphin");
        assert_eq!(run(5001), (false, 1));
    }

    #[test]
    fn the_settings_file() {
        let text = game_settings(SETTINGS, &plan([You, Replay, Replay, Replay])).unwrap();
        assert!(text.starts_with("[Gecko]\n$Take-over\nC206B0DC "));
        assert!(text.ends_with("[Gecko_Enabled]\n$Take-over\n"));
        // Reads back as codes that end in the game's own instruction.
        for hook in [&RESTORE, &FETCH] {
            assert!(installed(&text, hook).is_some());
        }
    }

    #[test]
    fn an_unknown_dolphin_is_refused() {
        let p = plan([You, Replay, Replay, Replay]);
        assert_eq!(game_settings("", &p), None);
        assert_eq!(game_settings("[Gecko]\nC216D298\n", &p), None);
        assert_eq!(game_settings("[Gecko]\nC216D298 00000005\n1 2\n", &p), None);
        assert_eq!(game_settings(&SETTINGS.replace("881F2219", "881F2218"), &p), None);
        assert_eq!(game_settings(&SETTINGS.replace("8879072F", "60000000"), &p), None);
    }

    /// P2 reacting to P1, frame by frame.
    struct Match {
        code: Vec<u32>,
        m: Machine,
        frame: Frame,
    }

    const ACTION: u32 = 0x10;
    const HIT: u32 = 88;
    const FALL: u32 = 29;
    const STAND: u32 = 14;

    impl Match {
        fn new(reaction: Reaction) -> Self {
            let plan = Plan {
                reaction,
                ..plan([You, Reacts, Replay, Replay])
            };
            let code = restore(&plan, installed(SETTINGS, &RESTORE).unwrap()).unwrap();
            let mut m = Machine::new(700, 1, [true, false, false, false]);
            m.install(&code);
            Self { code, m, frame: 700 }
        }

        fn set(&mut self, at: u32, v: u32) {
            self.m.store32(FIGHTER + at, v);
        }

        fn stick(&self) -> [f32; 2] {
            [0x620, 0x624].map(|at| f32::from_bits(self.m.load32(FIGHTER + at)))
        }

        /// Run a frame for `player`; returns whether the replay's inputs were restored.
        fn step(&mut self, player: u8) -> bool {
            self.m.mem.insert(FIGHTER + 0xc, player);
            self.m.mem.insert(FIGHTER + 0x700, 0);
            self.m.store32(R13.wrapping_add(FRAME as u32), self.frame as u32);
            self.m.regs[31] = FIGHTER;
            self.m.run(&self.code);
            self.m.byte(FIGHTER + 0x700) == 1
        }

        /// P1 reads its controller at `x`, then P2 has a frame in `action`.
        fn frame(&mut self, action: u32, hitlag: bool, hitstun: bool) -> bool {
            self.frame += 1;
            let mine = self.m.load32(FIGHTER + 0xb0);
            self.set(0xb0, (-10.0f32).to_bits());
            self.step(0);
            self.set(0xb0, mine);
            self.set(ACTION, action);
            self.m.mem.insert(FIGHTER + 0x221a, if hitlag { 0x20 } else { 0 });
            self.m.mem.insert(FIGHTER + 0x221c, if hitstun { 2 } else { 0 });
            self.step(1)
        }

        fn hit(&mut self) -> [f32; 2] {
            self.set(0x18c4, 0);
            self.set(0xe0, 1);
            assert!(!self.frame(HIT, true, false));
            let di = self.stick();
            for _ in 0..4 {
                self.frame(HIT, true, false);
                assert_eq!(self.stick(), di, "held through hitlag");
            }
            for _ in 0..3 {
                self.frame(HIT, false, true);
                assert_eq!(self.stick(), di, "and just after");
            }
            self.frame(HIT, false, true);
            di
        }

        fn techs(&self) -> bool {
            self.m.byte(FIGHTER + 0x680) == 0 && self.m.byte(FIGHTER + 0x684) == 0xff
        }

        fn cpu_plays(&self) -> bool {
            self.m.load32(0x8045_3088 + 0xe90) == 1 && self.m.load32(FIGHTER + 0x1a94) != 5
        }
    }

    #[test]
    fn replays_until_you_hit_it() {
        let mut g = Match::new(Reaction::default());
        assert!(g.frame(STAND, false, false));
        g.set(0x18c4, 2);
        assert!(g.frame(HIT, true, false), "somebody else's hit");
        g.set(0x18c4, 0);
        assert!(g.frame(HIT, false, true), "a hit from before the take-over");
        assert!(g.frame(STAND, true, false), "hitlag of its own attack");
        assert!(g.m.calls.is_empty());
        assert!(!g.frame(HIT, true, false));
        assert_eq!(g.m.calls, [(0x800a_101c, 5)]);
        assert!(!g.cpu_plays());
        assert!(!g.frame(STAND, false, false), "no way back to the replay");
        assert_eq!(g.m.calls.len(), 1);
        // The others know nothing of it.
        assert!(g.step(2));
        assert!(!g.step(0));
    }

    #[test]
    fn a_grab_counts_as_a_hit() {
        let mut g = Match::new(Reaction {
            di: Di::Away,
            ..Reaction::default()
        });
        g.set(0x18c4, 6);
        assert!(!g.frame(223, false, false));
        assert_eq!(g.stick(), [0.0, 0.0]);
        assert!(!g.frame(241, false, false));
        assert_eq!(g.stick(), [1.0, 0.0], "thrown");
        // Swung to the other side of P1 before it is let go.
        g.set(0xb0, (-20.0f32).to_bits());
        g.frame(241, false, false);
        assert_eq!(g.stick(), [-1.0, 0.0]);
    }

    #[test]
    fn after_the_replays_end_it_waits_to_be_hit() {
        let mut g = Match::new(Reaction::default());
        g.frame = 5000;
        assert!(!g.frame(STAND, false, false));
        assert!(g.m.calls.is_empty());
        g.set(0x18c4, 0);
        g.frame(HIT, true, false);
        assert_eq!(g.m.calls.len(), 1);
    }

    #[test]
    fn di_as_chosen() {
        let of = |di, x: f32| {
            let mut g = Match::new(Reaction {
                di,
                ..Reaction::default()
            });
            g.set(0xb0, x.to_bits());
            g.hit()
        };
        // P1 stands at -10.
        assert_eq!(of(Di::Away, 5.0), [1.0, 0.0]);
        assert_eq!(of(Di::Away, -30.0), [-1.0, 0.0]);
        assert_eq!(of(Di::Toward, 5.0), [-1.0, 0.0]);
        assert_eq!(of(Di::Toward, -30.0), [1.0, 0.0]);
        assert_eq!(of(Di::None, 5.0), [0.0, 0.0]);
    }

    #[test]
    fn random_di_and_techs_use_every_choice_and_differ_between_tries() {
        let mut g = Match::new(Reaction::default());
        let mut di = HashMap::new();
        let mut techs = HashMap::new();
        for _ in 0..900 {
            let [x, y] = g.hit();
            *di.entry([x.to_bits(), y.to_bits()]).or_insert(0) += 1;
            let side = if g.techs() {
                Some(g.stick()[0] as i32)
            } else {
                None
            };
            *techs.entry(side).or_insert(0) += 1;
        }
        assert_eq!(di.len(), 9);
        assert!(di.values().all(|n| (60..150).contains(n)), "{di:?}");
        assert_eq!(techs.len(), 4);
        assert!(techs.values().all(|n| (160..300).contains(n)), "{techs:?}");

        // From the same save state, with another press of a button on the way.
        let tries: std::collections::HashSet<_> = (0..32)
            .map(|press| {
                let mut g = Match::new(Reaction::default());
                g.m.store32(PADS, press);
                g.frame(STAND, false, false);
                g.m.store32(PADS, 0);
                g.hit().map(f32::to_bits)
            })
            .collect();
        assert!(tries.len() > 4, "{}", tries.len());
    }

    #[test]
    fn techs_as_chosen() {
        for (tech, want) in [(Tech::Always, true), (Tech::Never, false)] {
            let mut g = Match::new(Reaction {
                tech,
                ..Reaction::default()
            });
            for _ in 0..20 {
                g.set(0x18c4, 0);
                g.frame(HIT, true, false);
                assert_eq!(g.techs(), want, "it can land right after the hitlag");
                g.hit();
                assert_eq!(g.techs(), want);
            }
            // Still tumbling after the hitstun, with nothing to press meanwhile.
            for action in [HIT, 38] {
                g.m.mem.insert(FIGHTER + 0x680, 30);
                g.frame(action, false, false);
                assert_eq!(g.techs(), want);
            }
            // Missed: up from the floor, or to a side.
            g.set(0xe0, 0);
            g.frame(184, false, false);
            let [x, y] = g.stick();
            assert_eq!(x.abs() + y, 1.0);
        }
    }

    #[test]
    fn the_games_cpu_brings_it_back() {
        let mut g = Match::new(Reaction::default());
        g.hit();
        g.set(0xb0, (-90.0f32).to_bits());
        g.frame(HIT, false, true);
        assert!(!g.cpu_plays(), "not in hitstun");
        g.frame(FALL, false, false);
        assert!(g.cpu_plays());
        assert_eq!(g.m.calls.last(), Some(&(0x800a_101c, 4)));
        let calls = g.m.calls.len();
        // Its inputs are left alone, also over the stage, until it lands.
        g.set(0xb0, (-80.0f32).to_bits());
        g.set(0x620, 0.5f32.to_bits());
        g.frame(FALL, false, false);
        assert!(g.cpu_plays());
        assert_eq!(g.stick()[0], 0.5);
        assert_eq!(g.m.calls.len(), calls, "started once");
        g.set(0xe0, 0);
        g.frame(STAND, false, false);
        assert!(!g.cpu_plays());
        // Hit again on the way back.
        g.set(0xb0, 95.0f32.to_bits());
        g.set(0xe0, 1);
        g.frame(FALL, false, false);
        assert!(g.cpu_plays());
        g.hit();
        assert!(!g.cpu_plays());

        let mut g = Match::new(Reaction {
            recover: false,
            ..Reaction::default()
        });
        g.hit();
        g.set(0xb0, 95.0f32.to_bits());
        g.frame(FALL, false, false);
        assert!(!g.cpu_plays());
    }

    #[test]
    fn what_it_does_once_it_can_act() {
        let buttons = |g: &Match| g.m.load32(FIGHTER + 0x65c);
        let mut g = Match::new(Reaction::default());
        g.hit();
        // In the air: jump, as a press; on the ground: shield, for a while.
        let presses: Vec<u32> = (0..4)
            .map(|_| {
                g.frame(FALL, false, false);
                buttons(&g)
            })
            .collect();
        assert!(presses == [0x400, 0, 0x400, 0] || presses == [0, 0x400, 0, 0x400]);
        g.set(0xe0, 0);
        g.frame(STAND, false, false);
        assert_eq!(buttons(&g), 0x8000_0040);
        assert_eq!(g.m.load32(FIGHTER + 0x650), 1.0f32.to_bits());
        for _ in 0..40 {
            g.frame(STAND, false, false);
        }
        assert_eq!(buttons(&g), 0);

        let mut g = Match::new(Reaction {
            after: After::Nothing,
            ..Reaction::default()
        });
        g.hit();
        g.set(0xe0, 0);
        g.frame(STAND, false, false);
        assert_eq!((buttons(&g), g.stick()), (0, [0.0, 0.0]));

        let mut g = Match::new(Reaction {
            after: After::Fights,
            ..Reaction::default()
        });
        g.hit();
        assert!(!g.cpu_plays());
        g.frame(STAND, false, false);
        assert!(g.cpu_plays());
    }

    #[test]
    fn nana_waits_for_popo() {
        let mut g = Match::new(Reaction::default());
        g.set(0x18c4, 0);
        let nana = |g: &mut Match| {
            g.m.mem.insert(FIGHTER + 0x221f, 8);
            let replayed = g.frame(HIT, true, false);
            g.m.mem.insert(FIGHTER + 0x221f, 0);
            replayed
        };
        assert!(nana(&mut g));
        assert!(g.m.calls.is_empty());
        g.hit();
        let calls = g.m.calls.len();
        assert!(!nana(&mut g));
        assert_eq!(g.m.calls.len(), calls);
    }
}
