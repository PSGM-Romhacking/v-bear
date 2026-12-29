//! "Who wrote this?" for the debugger: while it is open, every word of the VRAM, the video
//! registers (with the palette) and the work RAM remembers the instruction that wrote it, the
//! routine that instruction was in and where the data was read from.
//!
//! It only watches: the machine runs the same with it on or off.
//!
//! A CPU write does not say where its value came from. The address kept is the last one the
//! program read before it, which is the source in a copy loop and only a hint elsewhere; a DMA's
//! source is exact.

use std::collections::HashMap;

use m68k::CpuCore;

const ROM_END: u32 = 0x40_0000;
/// The exception vectors, read by the CPU itself.
const VECTORS_END: u32 = 0x400;
const RAM_START: u32 = 0xFC_0000;
/// Nested calls remembered; a game that never returns from some must not grow this forever.
const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum By {
    /// Not written since the trace began.
    #[default]
    Unknown,
    Cpu,
    HostDma,
    SpriteDma,
}

/// Where a word came from.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Origin {
    pub by: By,
    /// The instruction that wrote the word, or started the DMA.
    pub pc: u32,
    /// Start of the routine it was in; `None` before the first call seen.
    pub routine: Option<u32>,
    /// Address the data was read from.
    pub read: Option<u32>,
    /// With `read` in the work RAM: the instruction that had written it there.
    pub ram_pc: Option<u32>,
    /// The last ROM address read before that (before the RAM was written, if it came from RAM).
    pub rom: Option<u32>,
    pub frame: u32,
}

/// What a routine writes, in words.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Writes {
    pub vram: u32,
    pub sprites: u32,
    pub palette: u32,
    pub registers: u32,
    pub sound: u32,
    pub sram: u32,
}

impl Writes {
    pub fn total(&self) -> u32 {
        [self.vram, self.sprites, self.palette, self.registers, self.sound, self.sram].iter().fold(0, |a, &b| a.saturating_add(b))
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Routine {
    pub calls: u32,
    /// The instruction that called it last; `None` for an interrupt.
    pub caller: Option<u32>,
    pub writes: Writes,
}

#[derive(Clone, Copy)]
struct Call {
    routine: u32,
    /// Stack pointer on entry: the routine is over when it goes above.
    sp: u32,
}

#[derive(Clone)]
pub struct Trace {
    /// The instruction running now.
    pc: u32,
    sp: u32,
    calls: Vec<Call>,
    last_read: Option<u32>,
    last_rom: Option<u32>,
    /// `last_read` and `last_rom` before this instruction.
    before: (Option<u32>, Option<u32>),
    /// Source of the word a DMA is moving.
    dma: Option<(By, Option<u32>)>,
    pub vram: Vec<Origin>,
    pub regs: Vec<Origin>,
    wram: Vec<Origin>,
    pub routines: HashMap<u32, Routine>,
    pub frame: u32,
}

impl Trace {
    pub fn new(cpu: &CpuCore) -> Self {
        Self {
            pc: cpu.pc,
            sp: cpu.sp(),
            calls: Vec::new(),
            last_read: None,
            last_rom: None,
            before: (None, None),
            dma: None,
            vram: vec![Origin::default(); crate::video::VRAM_SIZE / 2],
            regs: vec![Origin::default(); crate::video::REG_WORDS],
            wram: vec![Origin::default(); 0x8000],
            routines: HashMap::new(),
            frame: 0,
        }
    }

    /// A state was loaded: what it changed was written by nobody seen here.
    pub fn state_loaded(&mut self, cpu: &CpuCore, old: &crate::bus::Bus, new: &crate::bus::Bus) {
        fn forget<T: PartialEq>(origins: &mut [Origin], old: &[T], new: &[T]) {
            let per = old.len() / origins.len();
            for (o, (a, b)) in origins.iter_mut().zip(old.chunks(per).zip(new.chunks(per))) {
                if a != b {
                    *o = Origin::default();
                }
            }
        }
        forget(&mut self.vram, &old.video.vram, &new.video.vram);
        forget(&mut self.regs, &old.video.regs, &new.video.regs);
        forget(&mut self.wram, &old.wram, &new.wram);
        self.calls.clear();
        (self.pc, self.sp) = (cpu.pc, cpu.sp());
        (self.last_read, self.last_rom, self.before) = (None, None, (None, None));
    }

    fn routine(&self) -> Option<u32> {
        self.calls.last().map(|c| c.routine)
    }

    /// The CPU read a word at `addr`.
    pub fn read(&mut self, addr: u32) {
        let addr = addr & 0xFF_FFFF;
        // the instruction itself (at most 10 bytes, and a word of prefetch), the vectors, and the
        // top of the stack (return addresses, saved registers) are not data
        if (self.pc..self.pc + 12).contains(&addr) || addr < VECTORS_END || (self.sp.wrapping_sub(8)..self.sp.wrapping_add(64)).contains(&addr) {
            return;
        }
        self.last_read = Some(addr);
        if addr < ROM_END {
            self.last_rom = Some(addr);
        }
    }

    /// The next writes are words moved by a DMA, read from `src` (`None`: a fill with zeros).
    pub fn dma(&mut self, by: By, src: Option<u32>) {
        self.dma = Some((by, src.map(|s| s & 0xFF_FFFF)));
    }

    pub fn dma_end(&mut self) {
        self.dma = None;
    }

    /// The word at `addr` was written; `sprites` is the sprite table's address range.
    pub fn write(&mut self, addr: u32, sprites: std::ops::Range<u32>) {
        let (by, read) = self.dma.unwrap_or((By::Cpu, self.last_read));
        let mut o = Origin { by, pc: self.pc, routine: self.routine(), read, ram_pc: None, rom: self.last_rom, frame: self.frame };
        match read {
            Some(r) if r < ROM_END => o.rom = Some(r),
            // from a buffer: follow it one step back
            Some(r) if r >= RAM_START => {
                let w = self.wram[(r as usize & 0xFFFF) >> 1];
                if w.by != By::Unknown {
                    (o.ram_pc, o.rom) = (Some(w.pc), w.rom);
                }
            }
            None if by != By::Cpu => o.rom = None,
            _ => {}
        }
        let mut w = Writes::default();
        match addr >> 16 {
            0xE8 => w.sound = 1,
            0xEC => w.sram = 1,
            0xF0 if addr & 0xFC00 == 0 => {
                self.regs[(addr as usize & 0x3FF) >> 1] = o;
                if addr & 0x200 != 0 { w.palette = 1 } else { w.registers = 1 }
            }
            0xF4 | 0xF5 => {
                self.vram[(addr as usize & 0x1_FFFF) >> 1] = o;
                if sprites.contains(&(addr & 0x1_FFFF)) { w.sprites = 1 } else { w.vram = 1 }
            }
            0xFC..=0xFF => {
                self.wram[(addr as usize & 0xFFFF) >> 1] = o;
                return;
            }
            _ => return,
        }
        if let Some(r) = o.routine {
            let t = &mut self.routines.entry(r).or_default().writes;
            for (a, b) in [
                (&mut t.vram, w.vram),
                (&mut t.sprites, w.sprites),
                (&mut t.palette, w.palette),
                (&mut t.registers, w.registers),
                (&mut t.sound, w.sound),
                (&mut t.sram, w.sram),
            ] {
                *a = a.saturating_add(b);
            }
        }
    }

    /// An instruction ended.
    pub fn instruction(&mut self, cpu: &CpuCore) {
        let call = matches!(cpu.ir as u16, 0x4E80..=0x4EBF | 0x6100..=0x61FF);
        self.step(cpu, call.then_some(Some(self.pc)));
    }

    /// The CPU entered an interrupt or another exception.
    pub fn exception(&mut self, cpu: &CpuCore) {
        self.step(cpu, Some(None));
    }

    fn step(&mut self, cpu: &CpuCore, called_from: Option<Option<u32>>) {
        let (pc, sp) = (cpu.pc & 0xFF_FFFF, cpu.sp() & 0xFF_FFFF);
        // after a jump the CPU has already fetched the first words there: they are not data
        if self.last_rom.is_some_and(|r| (pc..pc + 4).contains(&r)) {
            (self.last_read, self.last_rom) = self.before;
        }
        self.before = (self.last_read, self.last_rom);
        while self.calls.last().is_some_and(|c| sp > c.sp) {
            self.calls.pop();
        }
        if let Some(caller) = called_from {
            if self.calls.len() == MAX_DEPTH {
                self.calls.remove(0);
            }
            self.calls.push(Call { routine: pc, sp });
            let r = self.routines.entry(pc).or_default();
            r.calls = r.calls.saturating_add(1);
            r.caller = caller;
        }
        (self.pc, self.sp) = (pc, sp);
    }
}
