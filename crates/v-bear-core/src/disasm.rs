//! 68000 disassembler, in Motorola's syntax: `move.w ($4,a0),d1` is written `move.w $4(a0),d1`.
//! Checked against GNU objdump for every first word (docs/references.md). What is not an
//! instruction of the 68000 comes out as `dc.w`.

use emu_api::Instruction;

// Addressing modes an instruction accepts, a bit for each: Dn, An, (An), (An)+, -(An), d(An),
// d(An,Xi), abs.w, abs.l, d(PC), d(PC,Xi), immediate.
const ALL: u16 = 0xFFF;
const DATA: u16 = ALL & !2;
const ALTERABLE: u16 = 0x1FF;
const DATA_ALTERABLE: u16 = 0x1FD;
const MEMORY_ALTERABLE: u16 = 0x1FC;
const CONTROL: u16 = 0x7E4;

const CONDITIONS: [&str; 16] = ["t", "f", "hi", "ls", "cc", "cs", "ne", "eq", "vc", "vs", "pl", "mi", "ge", "lt", "gt", "le"];

#[derive(Clone, Copy, PartialEq)]
enum Size {
    B,
    W,
    L,
}
use Size::{B, L, W};

impl Size {
    /// The usual two bits.
    fn from_bits(n: u16) -> Option<Self> {
        [B, W, L].get(usize::from(n & 3)).copied()
    }

    fn suffix(self) -> &'static str {
        match self {
            B => ".b",
            W => ".w",
            L => ".l",
        }
    }
}

struct Decoder<'a> {
    read: &'a dyn Fn(u32) -> u16,
    /// Where the next word is.
    at: u32,
    target: Option<u32>,
}

/// A displacement: `$12`, `-$12`.
fn signed(n: i32) -> String {
    if n < 0 { format!("-${:X}", n.unsigned_abs()) } else { format!("${n:X}") }
}

fn reg(kind: char, n: u16) -> String {
    format!("{kind}{}", n & 7)
}

/// The registers of a MOVEM: `d0-d3/a6`. Bit 0 is D0, or A7 with -(An).
fn register_list(mask: u16, reversed: bool) -> String {
    let mask = if reversed { mask.reverse_bits() } else { mask };
    let mut parts = Vec::new();
    for (kind, bits) in [('d', mask & 0xFF), ('a', mask >> 8)] {
        let mut n = 0;
        while n < 8 {
            let first = n;
            while n < 8 && bits & 1 << n != 0 {
                n += 1;
            }
            match n - first {
                0 => n += 1,
                1 => parts.push(format!("{kind}{first}")),
                _ => parts.push(format!("{kind}{first}-{kind}{}", n - 1)),
            }
        }
    }
    if parts.is_empty() { "#0".into() } else { parts.join("/") }
}

impl Decoder<'_> {
    fn word(&mut self) -> u16 {
        let w = (self.read)(self.at);
        self.at = self.at.wrapping_add(2) & 0xFF_FFFF;
        w
    }

    fn long(&mut self) -> u32 {
        u32::from(self.word()) << 16 | u32::from(self.word())
    }

    fn immediate(&mut self, size: Size) -> String {
        match size {
            B => format!("#${:X}", self.word() & 0xFF),
            W => format!("#${:X}", self.word()),
            L => format!("#${:X}", self.long()),
        }
    }

    /// `base` plus the index and the 8-bit displacement of an extension word.
    fn index(&mut self) -> (i32, String) {
        let w = self.word();
        let size = if w & 0x800 != 0 { ".l" } else { ".w" };
        (i32::from(w as i8), format!("{}{size}", reg(if w & 0x8000 != 0 { 'a' } else { 'd' }, w >> 12)))
    }

    /// The operand of a mode and register, if the instruction accepts that mode.
    fn operand(&mut self, mode: u16, n: u16, size: Size, accepts: u16) -> Option<String> {
        let kind = if mode < 7 { mode } else { 7 + n };
        if kind > 11 || accepts & 1 << kind == 0 || (kind == 1 && size == B) {
            return None;
        }
        let a = reg('a', n);
        let here = self.at;
        let near = |d: i32| here.wrapping_add_signed(d) & 0xFF_FFFF;
        Some(match kind {
            0 => reg('d', n),
            1 => a,
            2 => format!("({a})"),
            3 => format!("({a})+"),
            4 => format!("-({a})"),
            5 => format!("{}({a})", signed(i32::from(self.word() as i16))),
            6 => {
                let (d, x) = self.index();
                format!("{}({a},{x})", signed(d))
            }
            7 => {
                let t = self.word() as i16 as u32 & 0xFF_FFFF;
                self.target = Some(t);
                format!("${t:06X}.w")
            }
            8 => {
                let t = self.long();
                self.target = Some(t & 0xFF_FFFF);
                format!("${t:06X}")
            }
            9 => {
                let t = near(i32::from(self.word() as i16));
                self.target = Some(t);
                format!("${t:06X}(pc)")
            }
            10 => {
                let (d, x) = self.index();
                format!("${:06X}(pc,{x})", near(d))
            }
            _ => self.immediate(size),
        })
    }

    /// The operand in the low six bits of the first word.
    fn ea(&mut self, op: u16, size: Size, accepts: u16) -> Option<String> {
        self.operand(op >> 3 & 7, op & 7, size, accepts)
    }

    fn branch(&mut self, base: u32, d: i32) -> String {
        let t = base.wrapping_add_signed(d) & 0xFF_FFFF;
        self.target = Some(t);
        format!("${t:06X}")
    }

    /// The text, or `None` if it is not an instruction. A `target` is left only by what jumps.
    fn decode(&mut self, op: u16) -> Option<String> {
        let (mode, low, high) = (op >> 3 & 7, op & 7, op >> 9 & 7);
        let text = match op >> 12 {
            0x0 => self.bits_and_immediates(op)?,
            0x1..=0x3 => {
                let size = [B, L, W][usize::from(op >> 12) - 1];
                let from = self.ea(op, size, ALL)?;
                let to_mode = op >> 6 & 7;
                if to_mode == 1 && size != B {
                    format!("movea{} {from},{}", size.suffix(), reg('a', high))
                } else {
                    let to = self.operand(to_mode, high, size, DATA_ALTERABLE)?;
                    format!("move{} {from},{to}", size.suffix())
                }
            }
            0x4 => return self.miscellaneous(op),
            0x5 => match Size::from_bits(op >> 6) {
                None if mode == 1 => {
                    let cond = match op >> 8 & 15 {
                        1 => "ra",
                        c => CONDITIONS[usize::from(c)],
                    };
                    let base = self.at;
                    let d = i32::from(self.word() as i16);
                    return Some(format!("db{cond} d{low},{}", self.branch(base, d)));
                }
                None => format!("s{} {}", CONDITIONS[usize::from(op >> 8 & 15)], self.ea(op, B, DATA_ALTERABLE)?),
                Some(size) => {
                    let name = if op & 0x100 != 0 { "subq" } else { "addq" };
                    format!("{name}{} #{},{}", size.suffix(), (high + 7) % 8 + 1, self.ea(op, size, ALTERABLE)?)
                }
            },
            0x6 => {
                let name = match op >> 8 & 15 {
                    0 => "bra".into(),
                    1 => "bsr".into(),
                    c => format!("b{}", CONDITIONS[usize::from(c)]),
                };
                let base = self.at;
                let (size, d) = if op & 0xFF == 0 { ("w", i32::from(self.word() as i16)) } else { ("s", i32::from(op as i8)) };
                return Some(format!("{name}.{size} {}", self.branch(base, d)));
            }
            0x7 if op & 0x100 == 0 => format!("moveq #{},{}", signed(i32::from(op as i8)), reg('d', high)),
            0x8 | 0xC => {
                let and = op >> 12 == 0xC;
                match op >> 6 & 7 {
                    n @ (3 | 7) => {
                        let name = match (and, n) {
                            (false, 3) => "divu",
                            (false, _) => "divs",
                            (true, 3) => "mulu",
                            (true, _) => "muls",
                        };
                        format!("{name}.w {},d{high}", self.ea(op, W, DATA)?)
                    }
                    4 if mode < 2 => format!("{} {}", if and { "abcd" } else { "sbcd" }, pair(op)),
                    5 if and && mode < 2 => {
                        let kind = if mode == 0 { 'd' } else { 'a' };
                        format!("exg {kind}{high},{kind}{low}")
                    }
                    6 if and && mode == 1 => format!("exg d{high},a{low}"),
                    _ => self.arithmetic(op, if and { "and" } else { "or" }, DATA)?,
                }
            }
            0x9 | 0xD => {
                let name = if op >> 12 == 9 { "sub" } else { "add" };
                match op >> 6 & 7 {
                    n @ (3 | 7) => self.with_address_register(op, name, n)?,
                    4..=6 if mode < 2 => format!("{name}x{} {}", Size::from_bits(op >> 6)?.suffix(), pair(op)),
                    _ => self.arithmetic(op, name, ALL)?,
                }
            }
            0xB => match op >> 6 & 7 {
                n @ (3 | 7) => self.with_address_register(op, "cmp", n)?,
                n if n < 3 => self.arithmetic(op, "cmp", ALL)?,
                _ => {
                    let size = Size::from_bits(op >> 6)?;
                    if mode == 1 {
                        format!("cmpm{} (a{low})+,(a{high})+", size.suffix())
                    } else {
                        format!("eor{} d{high},{}", size.suffix(), self.ea(op, size, DATA_ALTERABLE)?)
                    }
                }
            },
            0xE => {
                let name = |n: u16| format!("{}{}", ["as", "ls", "rox", "ro"][usize::from(n & 3)], if op & 0x100 != 0 { "l" } else { "r" });
                match Size::from_bits(op >> 6) {
                    None if op & 0x800 == 0 => format!("{}.w {}", name(op >> 9), self.ea(op, W, MEMORY_ALTERABLE)?),
                    None => return None,
                    Some(size) => {
                        let count = if op & 0x20 != 0 { reg('d', high) } else { format!("#{}", (high + 7) % 8 + 1) };
                        format!("{}{} {count},d{low}", name(op >> 3), size.suffix())
                    }
                }
            }
            _ => return None,
        };
        self.target = None; // an address of data
        Some(text)
    }

    /// `op ea,Dn` and `op Dn,ea`.
    fn arithmetic(&mut self, op: u16, name: &str, from: u16) -> Option<String> {
        let size = Size::from_bits(op >> 6)?;
        let d = reg('d', op >> 9);
        Some(if op & 0x100 == 0 {
            format!("{name}{} {},{d}", size.suffix(), self.ea(op, size, from)?)
        } else {
            format!("{name}{} {d},{}", size.suffix(), self.ea(op, size, MEMORY_ALTERABLE)?)
        })
    }

    /// ADDA, SUBA, CMPA.
    fn with_address_register(&mut self, op: u16, name: &str, n: u16) -> Option<String> {
        let size = if n == 3 { W } else { L };
        Some(format!("{name}a{} {},{}", size.suffix(), self.ea(op, size, ALL)?, reg('a', op >> 9)))
    }

    fn bits_and_immediates(&mut self, op: u16) -> Option<String> {
        const BIT: [&str; 4] = ["btst", "bchg", "bclr", "bset"];
        let (mode, low, high) = (op >> 3 & 7, op & 7, op >> 9 & 7);
        let bit = usize::from(op >> 6 & 3);
        if op & 0x100 != 0 {
            if mode == 1 {
                let size = if op & 0x40 != 0 { L } else { W };
                let memory = self.operand(5, low, W, ALL)?;
                let (from, to) = if op & 0x80 == 0 { (memory, reg('d', high)) } else { (reg('d', high), memory) };
                return Some(format!("movep{} {from},{to}", size.suffix()));
            }
            return Some(format!("{} d{high},{}", BIT[bit], self.ea(op, B, if bit == 0 { DATA } else { DATA_ALTERABLE })?));
        }
        if high == 4 {
            let n = self.word() & 0xFF;
            return Some(format!("{} #{n},{}", BIT[bit], self.ea(op, B, if bit == 0 { DATA & 0x7FF } else { DATA_ALTERABLE })?));
        }
        let name = ["ori", "andi", "subi", "addi", "", "eori", "cmpi", ""][usize::from(high)];
        let size = Size::from_bits(op >> 6)?;
        if name.is_empty() {
            return None;
        }
        let value = self.immediate(size);
        if matches!(high, 0 | 1 | 5) && op & 0x3F == 0x3C && size != L {
            return Some(format!("{name}{} {value},{}", size.suffix(), if size == B { "ccr" } else { "sr" }));
        }
        Some(format!("{name}{} {value},{}", size.suffix(), self.ea(op, size, DATA_ALTERABLE)?))
    }

    /// The 4xxx group. Keeps `target` only for JMP and JSR.
    fn miscellaneous(&mut self, op: u16) -> Option<String> {
        let (mode, low, high) = (op >> 3 & 7, op & 7, op >> 9 & 7);
        let text = match op {
            0x4AFC => "illegal".into(),
            0x4E70 => "reset".into(),
            0x4E71 => "nop".into(),
            0x4E72 => format!("stop {}", self.immediate(W)),
            0x4E73 => "rte".into(),
            0x4E75 => "rts".into(),
            0x4E76 => "trapv".into(),
            0x4E77 => "rtr".into(),
            0x4E40..=0x4E4F => format!("trap #{}", op & 15),
            0x4E50..=0x4E57 => format!("link a{low},#{}", signed(i32::from(self.word() as i16))),
            0x4E58..=0x4E5F => format!("unlk a{low}"),
            0x4E60..=0x4E67 => format!("move a{low},usp"),
            0x4E68..=0x4E6F => format!("move usp,a{low}"),
            0x4E80..=0x4EFF => {
                let name = if op & 0x40 != 0 { "jmp" } else { "jsr" };
                return Some(format!("{name} {}", self.ea(op, L, CONTROL)?));
            }
            _ => match op >> 6 & 7 {
                7 => format!("lea {},a{high}", self.ea(op, L, CONTROL)?),
                6 => format!("chk.w {},d{high}", self.ea(op, W, DATA)?),
                4 | 5 => return None,
                n => match (op >> 8 & 15, n) {
                    (0, 3) => format!("move sr,{}", self.ea(op, W, DATA_ALTERABLE)?),
                    (4, 3) => format!("move {},ccr", self.ea(op, W, DATA)?),
                    (6, 3) => format!("move {},sr", self.ea(op, W, DATA)?),
                    (10, 3) => format!("tas {}", self.ea(op, B, DATA_ALTERABLE)?),
                    (8, 0) => format!("nbcd {}", self.ea(op, B, DATA_ALTERABLE)?),
                    (8, 1) if mode == 0 => format!("swap d{low}"),
                    (8, 1) => format!("pea {}", self.ea(op, L, CONTROL)?),
                    (8, _) if mode == 0 => format!("ext{} d{low}", if n == 2 { ".w" } else { ".l" }),
                    (8, _) | (12, 2 | 3) => {
                        let size = if n == 2 { W } else { L };
                        let list = register_list(self.word(), mode == 4);
                        if op & 0x400 == 0 {
                            format!("movem{} {list},{}", size.suffix(), self.ea(op, size, CONTROL & MEMORY_ALTERABLE | 1 << 4)?)
                        } else {
                            format!("movem{} {},{list}", size.suffix(), self.ea(op, size, CONTROL | 1 << 3)?)
                        }
                    }
                    (group @ (0 | 2 | 4 | 6 | 10), 0..=2) => {
                        let name = ["negx", "clr", "neg", "not", "", "tst"][usize::from(group / 2)];
                        let size = Size::from_bits(n)?;
                        format!("{name}{} {}", size.suffix(), self.ea(op, size, DATA_ALTERABLE)?)
                    }
                    _ => return None,
                },
            },
        };
        self.target = None;
        Some(text)
    }
}

/// The operands of ABCD, SBCD, ADDX and SUBX.
fn pair(op: u16) -> String {
    let (from, to) = (op & 7, op >> 9 & 7);
    if op & 8 != 0 { format!("-(a{from}),-(a{to})") } else { format!("d{from},d{to}") }
}

/// The instruction at `address`; `read` gives the word at an address.
pub fn disassemble(address: u32, read: &dyn Fn(u32) -> u16) -> Instruction {
    let address = address & 0xFF_FFFE;
    let mut d = Decoder { read, at: address, target: None };
    let op = d.word();
    match d.decode(op) {
        Some(text) => Instruction { text, length: d.at.wrapping_sub(address) & 0xFF_FFFF, target: d.target },
        None => Instruction { text: format!("dc.w ${op:04X}"), length: 2, target: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(words: &[u16]) -> (String, u32, Option<u32>) {
        let i = disassemble(0x1000, &|a| words.get((a as usize - 0x1000) / 2).copied().unwrap_or(0));
        (i.text, i.length, i.target)
    }

    /// Texts from Motorola's manual (M68000PRM), encoded by hand.
    #[test]
    fn known_instructions() {
        let cases: [(&[u16], &str, Option<u32>); 22] = [
            (&[0x4E75], "rts", None),
            (&[0x3039, 0x0000, 0x2000], "move.w $002000,d0", None),
            (&[0x33C0, 0x00FF, 0x0100], "move.w d0,$FF0100", None),
            (&[0x4EB9, 0x0000, 0x1100], "jsr $001100", Some(0x1100)),
            (&[0x4EF8, 0x8000], "jmp $FF8000.w", Some(0xFF_8000)),
            (&[0x4EBA, 0x0010], "jsr $001012(pc)", Some(0x1012)),
            (&[0x60FE], "bra.s $001000", Some(0x1000)),
            (&[0x6700, 0x0100], "beq.w $001102", Some(0x1102)),
            (&[0x51CB, 0xFFFC], "dbra d3,$000FFE", Some(0xFFE)),
            (&[0x48E7, 0xF0C0], "movem.l d0-d3/a0-a1,-(a7)", None),
            (&[0x4CDF, 0x0301], "movem.l (a7)+,d0/a0-a1", None),
            (&[0x205E], "movea.l (a6)+,a0", None),
            (&[0x70FF], "moveq #-$1,d0", None),
            (&[0xE351], "roxl.w #1,d1", None),
            (&[0xE05D], "ror.w #8,d5", None),
            (&[0x1030, 0x90FE], "move.b -$2(a0,a1.w),d0", None),
            (&[0x43FA, 0x0002], "lea $001004(pc),a1", None),
            (&[0x0C01, 0x0002], "cmpi.b #$2,d1", None),
            (&[0x46FC, 0x2700], "move #$2700,sr", None),
            (&[0x5588], "subq.l #2,a0", None),
            (&[0xC34D], "exg a1,a5", None),
            (&[0xA000], "dc.w $A000", None),
        ];
        for (words, text, target) in cases {
            assert_eq!(one(words), (text.to_string(), words.len() as u32 * 2, target));
        }
    }

    /// Any word is something, of 2 to 10 bytes, also at the end of the address space.
    #[test]
    fn every_word_is_shown() {
        for op in 0..=0xFFFF {
            let i = disassemble(0xFF_FFFE, &|a| if a == 0xFF_FFFE { op } else { 0xFFFF });
            assert!(!i.text.is_empty() && (2..=10).contains(&i.length) && i.length.is_multiple_of(2), "{op:04X}: {}", i.text);
        }
    }
}
