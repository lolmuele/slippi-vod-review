//! The few PowerPC instructions the take-over codes need, and labels to jump to.

/// General purpose register.
pub type Reg = u32;

fn d_form(op: u32, d: Reg, a: Reg, imm: i32) -> u32 {
    op << 26 | d << 21 | a << 16 | (imm as u32 & 0xffff)
}

fn x_form(s: Reg, a: Reg, b: Reg, xo: u32) -> u32 {
    31 << 26 | s << 21 | a << 16 | b << 11 | xo << 1
}

pub fn lwz(d: Reg, offset: i32, a: Reg) -> u32 {
    d_form(32, d, a, offset)
}

pub fn lbz(d: Reg, offset: i32, a: Reg) -> u32 {
    d_form(34, d, a, offset)
}

pub fn stb(s: Reg, offset: i32, a: Reg) -> u32 {
    d_form(38, s, a, offset)
}

pub fn li(d: Reg, value: i32) -> u32 {
    d_form(14, d, 0, value)
}

pub fn addi(d: Reg, a: Reg, value: i32) -> u32 {
    d_form(14, d, a, value)
}

pub fn mulli(d: Reg, a: Reg, value: i32) -> u32 {
    d_form(7, d, a, value)
}

/// `d = value`, any 32 bits.
pub fn li32(d: Reg, value: u32) -> [u32; 2] {
    [
        d_form(15, d, 0, (value >> 16) as i32),
        d_form(24, d, d, (value & 0xffff) as i32),
    ]
}

/// `a = s & value`. Also sets the condition register.
pub fn andi(a: Reg, s: Reg, value: i32) -> u32 {
    d_form(28, s, a, value)
}

pub fn add(d: Reg, a: Reg, b: Reg) -> u32 {
    x_form(d, a, b, 266)
}

/// `a = s >> b`, unsigned.
pub fn srw(a: Reg, s: Reg, b: Reg) -> u32 {
    x_form(s, a, b, 536)
}

/// `a = s << n`.
pub fn slwi(a: Reg, s: Reg, n: u32) -> u32 {
    21 << 26 | s << 21 | a << 16 | n << 11 | (31 - n) << 1
}

/// `a = s >> n`, unsigned.
pub fn srwi(a: Reg, s: Reg, n: u32) -> u32 {
    21 << 26 | s << 21 | a << 16 | (32 - n) << 11 | n << 6 | 31 << 1
}

pub fn stw(s: Reg, offset: i32, a: Reg) -> u32 {
    d_form(36, s, a, offset)
}

/// Load a float (into a float register).
pub fn lfs(d: Reg, offset: i32, a: Reg) -> u32 {
    d_form(48, d, a, offset)
}

/// The lower half of `a * b`.
pub fn mullw(d: Reg, a: Reg, b: Reg) -> u32 {
    x_form(d, a, b, 235)
}

/// `d` = where the last call returns to.
pub fn mflr(d: Reg) -> u32 {
    x_form(d, 8, 0, 339)
}

/// Call a function of the game. Uses r12.
pub fn call(address: u32) -> [u32; 4] {
    let [high, low] = li32(12, address);
    [high, low, x_form(12, 9, 0, 467), 0x4e80_0421]
}

/// Compare floats.
pub fn fcmpu(a: Reg, b: Reg) -> u32 {
    63 << 26 | a << 16 | b << 11
}

/// Compare unsigned.
pub fn cmplwi(a: Reg, value: i32) -> u32 {
    d_form(10, 0, a, value)
}

/// Compare signed.
pub fn cmpw(a: Reg, b: Reg) -> u32 {
    x_form(0, a, b, 0)
}

pub fn cmpwi(a: Reg, value: i32) -> u32 {
    d_form(11, 0, a, value)
}

/// When a branch is taken, going by the last compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    /// Always, and remember where from (`mflr`).
    Call,
    Less,
    NotLess,
    Greater,
    NotGreater,
    Equal,
    NotEqual,
}

/// Code being written, with branches to named places.
#[derive(Default)]
pub struct Asm {
    words: Vec<u32>,
    labels: Vec<(&'static str, usize)>,
    branches: Vec<(usize, When, &'static str)>,
}

impl Asm {
    pub fn put(&mut self, words: impl IntoIterator<Item = u32>) -> &mut Self {
        self.words.extend(words);
        self
    }

    pub fn branch(&mut self, when: When, to: &'static str) -> &mut Self {
        self.branches.push((self.words.len(), when, to));
        self.words.push(0);
        self
    }

    /// Name the place the next instruction goes to.
    pub fn label(&mut self, name: &'static str) -> &mut Self {
        self.labels.push((name, self.words.len()));
        self
    }

    /// Fill in the branches. `None` if one goes to a label that isn't there or is too far away.
    pub fn finish(&mut self) -> Option<Vec<u32>> {
        for (at, when, to) in &self.branches {
            let target = self.labels.iter().find(|(l, _)| l == to)?.1;
            let bytes = (target as i32 - *at as i32) * 4;
            if bytes.abs() >= 0x8000 {
                return None;
            }
            let (bo, bi) = match when {
                When::Always | When::Call => {
                    let link = u32::from(*when == When::Call);
                    self.words[*at] = 18 << 26 | (bytes as u32 & 0x03ff_fffc) | link;
                    continue;
                }
                When::Less => (12, 0),
                When::NotLess => (4, 0),
                When::Greater => (12, 1),
                When::NotGreater => (4, 1),
                When::Equal => (12, 2),
                When::NotEqual => (4, 2),
            };
            self.words[*at] = 16 << 26 | bo << 21 | bi << 16 | (bytes as u32 & 0xfffc);
        }
        Some(std::mem::take(&mut self.words))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checked against a disassembler (capstone).
    #[test]
    fn encodings() {
        assert_eq!(lwz(3, -0x49ac, 13), 0x806D_B654);
        assert_eq!(lbz(5, 0xc, 31), 0x88BF_000C);
        assert_eq!(stb(12, 0x618, 31), 0x999F_0618);
        assert_eq!(li(0, 1), 0x3800_0001);
        assert_eq!(addi(6, 6, -1), 0x38C6_FFFF);
        assert_eq!(li32(4, 0x8007_6ccc), [0x3C80_8007, 0x6084_6CCC]);
        assert_eq!(mulli(4, 4, 0x30), 0x1C84_0030);
        assert_eq!(add(3, 3, 4), 0x7C63_2214);
        assert_eq!(srwi(0, 0, 5), 0x5400_D97E);
        assert_eq!(slwi(0, 5, 2), 0x54A0_103A);
        assert_eq!(srw(6, 6, 0), 0x7CC6_0430);
        assert_eq!(andi(6, 6, 0xf), 0x70C6_000F);
        assert_eq!(cmpw(3, 4), 0x7C03_2000);
        assert_eq!(cmpwi(3, -1), 0x2C03_FFFF);
    }

    #[test]
    fn branches() {
        let mut a = Asm::default();
        a.label("top").put([li(0, 0)]);
        a.branch(When::NotEqual, "end").branch(When::Always, "top");
        a.label("end").put([li(0, 1)]);
        assert_eq!(
            a.finish().unwrap(),
            [0x3800_0000, 0x4082_0008, 0x4BFF_FFF8, 0x3800_0001]
        );
        let mut a = Asm::default();
        a.branch(When::Equal, "nowhere");
        assert_eq!(a.finish(), None);
    }
}
