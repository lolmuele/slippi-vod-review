//! An opponent that keeps replaying until the person taking over hits it, and then plays by
//! itself: DI, techs, recovery (instructions added in front of Slippi's *restore* code, see
//! `code.rs`).
//!
//! From the first hit on we write the fighter's inputs each frame, or let the game's own CPU
//! player do it: the game has one for every fighter, switched on by the player slot's type and off
//! again, frame by frame, by the CPU's behaviour type "manual".
//!
//! What it remembers sits between the instructions, so a save state brings that back too. The
//! dice must not come back with it (every try would go the same way): they are thrown with
//! everything the controllers did.

use crate::ppc::{
    Asm, When, add, addi, andi, call, cmplwi, cmpw, cmpwi, fcmpu, lbz, lfs, li, li32, lwz, mflr, mulli,
    mullw, slwi, srwi, stb, stw,
};
use svr_core::types::{After, Di, Reaction, Tech};

/// In a fighter (offsets known from Slippi's own codes, or checked in the running game).
const ACTION: i32 = 0x10;
const PLAYER: i32 = 0x0c;
const X: i32 = 0xb0;
const AIRBORNE: i32 = 0xe0;
const STICK_X: i32 = 0x620;
const STICK_Y: i32 = 0x624;
const LAST_STICK_X: i32 = 0x628;
const LAST_STICK_Y: i32 = 0x62c;
const C_STICK_X: i32 = 0x638;
const C_STICK_Y: i32 = 0x63c;
const TRIGGER: i32 = 0x650;
const BUTTONS: i32 = 0x65c;
/// Frames since L or R was pressed, and the same for the press before: a tech needs less than 20
/// and at least 40.
const SINCE_L: i32 = 0x680;
const SINCE_L_BEFORE: i32 = 0x684;
/// Falling helplessly once the hitstun is over.
const TUMBLE: i32 = 38;
/// Lying on the floor, getting up from it, and the techs.
const FLOOR: i32 = 183;
const FLOOR_COUNT: i32 = 22;
const LAST_HIT_BY: i32 = 0x18c4;
const CPU_BEHAVIOUR: i32 = 0x1a94;
const FLAGS_HITLAG: i32 = 0x221a;
const FLAGS_HITSTUN: i32 = 0x221c;
const FLAGS_FOLLOWER: i32 = 0x221f;

/// CPU behaviour types: plays as in a versus game; reads the controller.
const FIGHTS: i32 = 4;
const MANUAL: i32 = 5;
const LEVEL: i32 = 9;
/// `(fighter, behaviour, level, 0)`: reset the CPU player.
const CPU_START: u32 = 0x800a_101c;
/// A player slot's type (0 = human, 1 = CPU).
const SLOT_TYPE: u32 = 0x8045_3088;
const SLOT_SIZE: i32 = 0xe90;

/// The controllers, as in `code.rs`: the words of an entry that change with what is pressed.
const PADS: u32 = 0x804c_21cc;
const PAD_SIZE: i32 = 0x44;
const PAD_WORDS: [i32; 5] = [0x00, 0x20, 0x24, 0x28, 0x2c];

/// Our memory, from r10.
const SEED: i32 = 0x00;
const YOUR_X: i32 = 0x04;
const STATES: i32 = 0x08;
/// One per port, 32 bytes, from r11.
const REACTING: i32 = 0x00;
const HOLD: i32 = 0x04;
const DI_X: i32 = 0x08;
const DI_Y: i32 = 0x0c;
const TECH_X: i32 = 0x10;
const TECHS: i32 = 0x14;
const SINCE: i32 = 0x18;
const CPU: i32 = 0x1c;
const STATE_SHIFT: u32 = 5;
const SIDES: i32 = STATES + 4 * 32;
const DIRECTIONS: i32 = SIDES + 3 * 4;

/// How long the DI is held past the last frame of hitlag, so the frame it counts on is in it.
const HOLD_FRAMES: i32 = 3;
/// How long it shields or jumps once it can act: then the combo is over.
const ESCAPE_FRAMES: i32 = 40;

const SHIELD: u32 = 0x8000_0040; // L, and "some trigger"
const JUMP: i32 = 0x0400; // X

pub struct Reacts {
    pub reaction: Reaction,
    pub you: i32,
    pub ports: Vec<i32>,
    /// |x| of the stage's ledges, if known.
    pub edge: Option<f32>,
    pub last: i32,
}

fn memory() -> Vec<u32> {
    let d = std::f32::consts::FRAC_1_SQRT_2 - 0.007;
    // The seed, your x, and the states start at 0.
    let mut out = vec![0; (SIDES / 4) as usize];
    out.extend([0.0f32, -1.0, 1.0].map(f32::to_bits));
    let directions = [
        [0.0, 0.0],
        [1.0, 0.0],
        [d, d],
        [0.0, 1.0],
        [-d, d],
        [-1.0, 0.0],
        [-d, -d],
        [0.0, -1.0],
        [d, -d],
    ];
    out.extend(directions.as_flattened().iter().map(|v: &f32| v.to_bits()));
    out
}

/// r0 = 0 .. `n` - 1, by chance. Uses r6, r7.
fn dice(a: &mut Asm, n: i32) {
    a.put([lwz(6, SEED, 10)])
        .put(li32(7, 0x41c6_4e6d))
        .put([mullw(6, 6, 7), addi(6, 6, 0x3039), stw(6, SEED, 10)])
        .put([srwi(6, 6, 16), mulli(6, 6, n), srwi(0, 6, 16)]);
}

impl Reacts {
    /// Goes first, on every frame: r10 = our memory; the controllers go into the seed.
    pub fn start(&self, a: &mut Asm) {
        a.label("start")
            .branch(When::Call, "after memory")
            .put(memory())
            .label("after memory")
            .put([mflr(10), lbz(5, PLAYER, 31), cmpwi(5, self.you)])
            .branch(When::NotEqual, "seeded")
            .put([lwz(6, SEED, 10)])
            .put(li32(7, 0x41c6_4e6d))
            .put(li32(8, PADS))
            .put([li(9, 4)])
            .label("pad");
        for at in PAD_WORDS {
            a.put([mullw(6, 6, 7), lwz(0, at, 8), add(6, 6, 0), addi(6, 6, 0x3039)]);
        }
        a.put([addi(8, 8, PAD_SIZE), addi(9, 9, -1), cmpwi(9, 0)])
            .branch(When::Greater, "pad")
            .put([stw(6, SEED, 10), lwz(0, X, 31), stw(0, YOUR_X, 10)])
            .label("seeded");
    }

    /// From the take-over on, with r3 = the frame, r5 = the player and r10 = our memory. Leaves
    /// the players that don't react to what comes after.
    pub fn play(&self, a: &mut Asm) {
        for port in &self.ports {
            a.put([cmpwi(5, *port)]).branch(When::Equal, "reacts");
        }
        a.branch(When::Always, "no reaction").label("reacts");
        a.put([slwi(11, 5, STATE_SHIFT), add(11, 10, 11), addi(11, 11, STATES)])
            .put([lwz(9, REACTING, 11)])
            // Nana follows Popo by herself once he reacts.
            .put([lbz(0, FLAGS_FOLLOWER, 31), andi(0, 0, 8), cmpwi(0, 0)])
            .branch(When::Equal, "leader")
            .put([cmpwi(9, 0)])
            .branch(When::Equal, "replays")
            .branch(When::Always, "skip")
            .label("leader");
        self.is_hurt(a);
        self.first_hit(a);
        self.hurt(a);
        self.hold_di(a);
        self.free(a);
        self.write(a);
        a.label("replays")
            .put(li32(4, self.last as u32))
            .put([cmpw(3, 4)])
            .branch(When::Greater, "skip")
            .branch(When::Always, "installed")
            .label("no reaction");
    }

    /// r4 = the action; r8 = 1 in hitlag from a hit or while being thrown (when DI counts), 2 while
    /// grabbed, else 0.
    fn is_hurt(&self, a: &mut Asm) {
        a.put([lwz(4, ACTION, 31), li(8, 1)])
            .put([addi(0, 4, -239), cmplwi(0, 5)]) // thrown
            .branch(When::Less, "known")
            .put([li(8, 2), addi(0, 4, -223), cmplwi(0, 10)]) // grabbed
            .branch(When::Less, "known")
            .put([li(8, 0), addi(0, 4, -75), cmplwi(0, 17)]) // hit
            .branch(When::NotLess, "known")
            .put([lbz(0, FLAGS_HITLAG, 31), andi(0, 0, 0x20), cmpwi(0, 0)])
            .branch(When::Equal, "known")
            .put([li(8, 1)])
            .label("known");
    }

    fn first_hit(&self, a: &mut Asm) {
        a.put([cmpwi(9, 0)])
            .branch(When::NotEqual, "reacting")
            .put([cmpwi(8, 0)])
            .branch(When::Equal, "replays")
            .put([addi(0, 4, -75), cmplwi(0, 17)])
            .branch(When::NotLess, "first") // a grab
            .put([lwz(0, LAST_HIT_BY, 31), cmpwi(0, self.you)])
            .branch(When::NotEqual, "replays")
            .label("first")
            .put([li(0, 1), stw(0, REACTING, 11)])
            .put([mulli(6, 5, SLOT_SIZE)])
            .put(li32(7, SLOT_TYPE))
            .put([add(6, 6, 7), stw(0, 0, 6)]);
        cpu_start(a, MANUAL);
        // The call used up the registers.
        a.branch(When::Always, "start").label("reacting");
    }

    /// Choose how to take a new hit.
    fn hurt(&self, a: &mut Asm) {
        a.put([cmpwi(8, 1)])
            .branch(When::NotEqual, "not hurt")
            .put([li(0, 0), stw(0, SINCE, 11)]);
        if matches!(self.reaction.di, Di::Toward | Di::Away) {
            // Each frame anew: a throw can swing it round to the other side first.
            let toward = self.reaction.di == Di::Toward;
            let (left, right) = (SIDES + 4, SIDES + 8);
            let (you_left, you_right) = if toward { (left, right) } else { (right, left) };
            a.put([stw(0, DI_Y, 11)])
                .put([lfs(0, YOUR_X, 10), lfs(1, X, 31)])
                .put([lwz(6, you_right, 10), fcmpu(0, 1)])
                .branch(When::Greater, "side")
                .put([lwz(6, you_left, 10)])
                .label("side")
                .put([stw(6, DI_X, 11)]);
        }
        a.put([lwz(0, HOLD, 11), cmpwi(0, 0)])
            .branch(When::Greater, "chosen");
        if self.reaction.di == Di::Random {
            dice(a, 9);
            a.put([slwi(6, 0, 3), add(6, 10, 6)])
                .put([lwz(0, DIRECTIONS, 6), stw(0, DI_X, 11)])
                .put([lwz(0, DIRECTIONS + 4, 6), stw(0, DI_Y, 11)]);
        }
        dice(a, 3);
        a.put([slwi(6, 0, 2), add(6, 10, 6), lwz(0, SIDES, 6), stw(0, TECH_X, 11)]);
        match self.reaction.tech {
            Tech::Always => {
                a.put([li(0, 1)]);
            }
            Tech::Never => {
                a.put([li(0, 0)]);
            }
            // One in four is missed, like each of the three techs.
            Tech::Random => dice(a, 4),
        }
        a.put([stw(0, TECHS, 11)])
            .label("chosen")
            .put([li(0, HOLD_FRAMES), stw(0, HOLD, 11)])
            .branch(When::Always, "di");
    }

    fn hold_di(&self, a: &mut Asm) {
        a.label("not hurt")
            .put([lwz(6, HOLD, 11), cmpwi(6, 0)])
            .branch(When::NotGreater, "free")
            .put([addi(6, 6, -1), stw(6, HOLD, 11)])
            .label("di")
            .put([lwz(7, DI_X, 11), lwz(8, DI_Y, 11), li(6, 0), li(12, 0)])
            // As if held before: a new push would also be smash DI.
            .put([stw(7, LAST_STICK_X, 31), stw(8, LAST_STICK_Y, 31)]);
        // It can land at once.
        ready_to_tech(a, "write");
        a.branch(When::Always, "write");
    }

    /// Between hits. Goes to "write" with r7, r8 = the stick, r6 = the trigger, r12 = the buttons.
    fn free(&self, a: &mut Asm) {
        a.label("free").put([cmpwi(8, 2)]).branch(When::Equal, "wait");
        // Tumbling, in hitstun or not: ready to tech, or not at all.
        a.put([cmpwi(4, TUMBLE)])
            .branch(When::Equal, "tumbles")
            .put([addi(0, 4, -75), cmplwi(0, 17)])
            .branch(When::NotLess, "no tumble")
            .label("tumbles");
        ready_to_tech(a, "no tumble");
        a.label("no tumble");
        a.put([lbz(0, FLAGS_HITSTUN, 31), andi(0, 0, 2), cmpwi(0, 0)])
            .branch(When::NotEqual, "tumble");
        if self.reaction.after == After::Fights {
            a.branch(When::Always, "cpu");
        }
        if let Some(edge) = self.edge.filter(|_| self.reaction.recover) {
            // Off the stage and in the air (or on the ledge): until it lands.
            a.put([lwz(0, AIRBORNE, 31), cmpwi(0, 0)])
                .branch(When::Equal, "on stage")
                .put([lwz(0, CPU, 11), cmpwi(0, 0)])
                .branch(When::NotEqual, "cpu")
                // Positive floats compare like integers.
                .put([lwz(0, X, 31), slwi(0, 0, 1), srwi(0, 0, 1)])
                .put(li32(7, edge.to_bits()))
                .put([cmpw(0, 7)])
                .branch(When::Greater, "cpu")
                .label("on stage");
        }
        // Lying on the floor: get up, to the side the tech would have gone.
        a.put([cmpwi(4, 184)])
            .branch(When::Equal, "get up")
            .put([cmpwi(4, 192)])
            .branch(When::Equal, "get up");
        match self.reaction.after {
            After::Fights => {}
            After::Nothing => {
                a.put([cmpwi(4, TUMBLE)])
                    .branch(When::Equal, "tumble")
                    .put([addi(0, 4, -75), cmplwi(0, 17)])
                    .branch(When::Less, "tumble");
            }
            After::Escapes => {
                // Counted from when it can act.
                a.put([lwz(6, SINCE, 11), addi(0, 4, -FLOOR), cmplwi(0, FLOOR_COUNT)])
                    .branch(When::NotLess, "stands")
                    .put([li(6, 0)])
                    .label("stands")
                    .put([cmpwi(6, ESCAPE_FRAMES)])
                    .branch(When::NotLess, "wait")
                    .put([addi(6, 6, 1), stw(6, SINCE, 11)])
                    .put([li(7, 0), li(8, 0), lwz(0, AIRBORNE, 31), cmpwi(0, 0)])
                    .branch(When::NotEqual, "jump")
                    .put(li32(6, 1.0f32.to_bits()))
                    .put(li32(12, SHIELD))
                    .branch(When::Always, "write")
                    .label("jump")
                    // Every other frame: a jump is a new press.
                    .put([andi(12, 6, 1), mulli(12, 12, JUMP), li(6, 0)])
                    .branch(When::Always, "write");
            }
        }
        a.label("wait")
            .put([li(7, 0), li(8, 0), li(6, 0), li(12, 0)])
            .branch(When::Always, "write");

        a.label("get up")
            .put([lwz(7, TECH_X, 11), li(8, 0), li(6, 0), li(12, 0), cmpwi(7, 0)])
            .branch(When::NotEqual, "write")
            .put(li32(8, 1.0f32.to_bits()))
            .branch(When::Always, "write");

        a.label("tumble")
            // To the side the tech goes.
            .put([lwz(7, TECH_X, 11), li(8, 0), li(6, 0), li(12, 0)])
            .branch(When::Always, "write");

        a.label("cpu")
            .put([lwz(0, CPU, 11), cmpwi(0, 0)])
            .branch(When::NotEqual, "skip") // its inputs are there already
            .put([li(0, 1), stw(0, CPU, 11)]);
        cpu_start(a, FIGHTS);
        a.put([li(7, 0), li(8, 0), li(6, 0), li(12, 0)])
            .branch(When::Always, "inputs");
    }

    fn write(&self, a: &mut Asm) {
        a.label("write")
            .put([
                li(0, 0),
                stw(0, CPU, 11),
                li(0, MANUAL),
                stw(0, CPU_BEHAVIOUR, 31),
            ])
            .label("inputs")
            .put([stw(7, STICK_X, 31), stw(8, STICK_Y, 31)])
            .put([li(0, 0), stw(0, C_STICK_X, 31), stw(0, C_STICK_Y, 31)])
            .put([stw(6, TRIGGER, 31), stw(12, BUTTONS, 31)])
            .branch(When::Always, "skip");
    }
}

/// Press L in time for a tech, or don't; goes to `missed` in the second case.
fn ready_to_tech(a: &mut Asm, missed: &'static str) {
    a.put([li(0, 0xff), stb(0, SINCE_L_BEFORE, 31), stb(0, SINCE_L, 31)])
        .put([lwz(0, TECHS, 11), cmpwi(0, 0)])
        .branch(When::Equal, missed)
        .put([li(0, 0), stb(0, SINCE_L, 31)]);
}

fn cpu_start(a: &mut Asm, behaviour: i32) {
    a.put([addi(3, 31, 0), li(4, behaviour), li(5, LEVEL), li(6, 0)])
        .put(call(CPU_START));
}
