//! Watched addresses and the machine as scripts see it (`emu_api::Machine`): every memory and
//! the 68000's registers, also in the middle of a frame, without side effects.
//!
//! The accesses of an instruction are reported when it ends. Work RAM addresses are given in its
//! first copy ($FC0000-$FCFFFF): games also use the others.

use emu_api::{Access, Instruction, Machine, MemoryDomain, Watch, WatchEvent};
use m68k::CpuCore;

use crate::bus::Bus;

/// What the machine tells about watched accesses to.
pub type Handler<'a> = &'a mut dyn FnMut(&mut dyn Machine, &WatchEvent);

const PAGE: u32 = 12;
const RAM: u32 = 0xFC_0000;

fn bit(a: Access) -> u8 {
    match a {
        Access::Read => 1,
        Access::Write => 2,
        Access::Execute => 4,
    }
}

/// An address on the bus, with the copies of the work RAM as one.
fn canonical(addr: u32) -> u32 {
    let a = addr & 0xFF_FFFF;
    if a >= RAM { RAM | a & 0xFFFF } else { a }
}

#[derive(Clone)]
pub struct Watcher {
    watches: Vec<Watch>,
    /// Kinds of access watched in each 4 KiB page: most accesses stop here.
    pages: Vec<u8>,
    /// The instruction running now.
    pc: u32,
    queue: Vec<WatchEvent>,
    /// Address and stack of the last instruction announced, until it runs.
    announced: Option<(u32, u32)>,
    /// An interrupt came between the announcement and the instruction: it is not announced again
    /// when the interrupt returns to it.
    interrupted: Option<(u32, u32)>,
}

impl Watcher {
    fn new(cpu: &CpuCore) -> Self {
        Self { watches: Vec::new(), pages: vec![0; 1 << (24 - PAGE)], pc: cpu.pc & 0xFF_FFFF, queue: Vec::new(), announced: None, interrupted: None }
    }

    fn set(&mut self, watches: &[Watch]) {
        self.watches.clear();
        self.pages.fill(0);
        for w in watches {
            let (first, last) = (w.first.min(0xFF_FFFF), w.last.min(0xFF_FFFF));
            // a range over the end of the work RAM's first copy covers all of it
            let ranges = match (first >= RAM, last >= RAM) {
                (true, true) if last - first < 0xFFFF && canonical(first) <= canonical(last) => vec![(canonical(first), canonical(last))],
                (_, true) if first < RAM => vec![(first, RAM | 0xFFFF)],
                (true, true) => vec![(RAM, RAM | 0xFFFF)],
                _ => vec![(first, last)],
            };
            for (first, last) in ranges {
                // a longword that starts up to 3 bytes before reaches the first byte too
                for p in first.saturating_sub(3) >> PAGE..=last >> PAGE {
                    self.pages[p as usize] |= bit(w.access);
                }
                self.watches.push(Watch { access: w.access, first, last });
            }
        }
    }

    fn matches(&self, access: Access, addr: u32, bytes: u8) -> bool {
        self.pages[(addr >> PAGE) as usize] & bit(access) != 0
            && self.watches.iter().any(|w| w.access == access && w.first < addr + bytes as u32 && addr <= w.last)
    }

    pub fn access(&mut self, access: Access, addr: u32, value: u32, bytes: u8, dma: bool) {
        let address = canonical(addr);
        if self.matches(access, address, bytes) {
            self.queue.push(WatchEvent { access, address, value, bytes, dma, pc: self.pc });
        }
    }
}

/// What has just ended.
#[derive(Clone, Copy, PartialEq)]
pub enum Boundary {
    Instruction,
    /// An interrupt entered, before the instruction announced.
    Interrupt,
    /// An instruction that ended in an exception (TRAP…).
    Exception,
}

/// Between two instructions: tells what was watched in the last one, and that the next is about
/// to run.
pub fn boundary(cpu: &mut CpuCore, bus: &mut Bus, now: Boundary, handler: Handler) {
    let (pc, sp) = (cpu.pc & 0xFF_FFFF, cpu.sp());
    let Some(w) = &mut bus.watch else { return };
    // The CPU also reads the instruction itself and, ahead, the next two words: not data.
    let old = w.pc;
    let ahead = pc..pc + 4;
    let fetched = if (old..old + 11).contains(&pc) { old..pc + 4 } else { old..old + 12 };
    w.queue.retain(|e| e.access != Access::Read || e.dma || !(fetched.contains(&e.address) || ahead.contains(&e.address)));
    if now == Boundary::Interrupt {
        w.interrupted = w.announced.take().or(w.interrupted);
    }
    w.pc = pc;
    w.announced = Some((pc, sp));
    if w.interrupted == w.announced {
        w.interrupted = None;
    } else if w.matches(Access::Execute, canonical(pc), 2) {
        let value = u32::from(bus.peek(pc)) << 8 | u32::from(bus.peek(pc + 1));
        if let Some(w) = &mut bus.watch {
            w.queue.push(WatchEvent { access: Access::Execute, address: canonical(pc), value, bytes: 2, dma: false, pc });
        }
    }
    let Some(w) = &mut bus.watch else { return };
    if w.queue.is_empty() {
        return;
    }
    for e in std::mem::take(&mut w.queue) {
        handler(&mut View { cpu, bus, pc: e.pc }, &e);
    }
}

/// The machine while a script looks at it.
pub struct View<'a> {
    pub cpu: &'a mut CpuCore,
    pub bus: &'a mut Bus,
    /// The PC to show: the instruction an event is about, not the one after it.
    pub pc: u32,
}

const MAIN_RAM: usize = 0;
const VRAM: usize = 1;
const PALETTE: usize = 2;
const REGISTERS: usize = 3;
const ROM: usize = 4;
const SOUND_RAM: usize = 5;
const SRAM: usize = 6;
const SYSTEM_BUS: usize = 7;

const D: [&str; 8] = ["M68K D0", "M68K D1", "M68K D2", "M68K D3", "M68K D4", "M68K D5", "M68K D6", "M68K D7"];
const A: [&str; 8] = ["M68K A0", "M68K A1", "M68K A2", "M68K A3", "M68K A4", "M68K A5", "M68K A6", "M68K A7"];

impl Machine for View<'_> {
    fn domains(&self) -> Vec<MemoryDomain> {
        let d = |name, size, writable| MemoryDomain { name, size, writable };
        vec![
            d("Main RAM", self.bus.wram.len(), true),
            d("VRAM", self.bus.video.vram.len(), true),
            d("Palette", 512, true),
            d("Video Registers", 512, true),
            d("ROM", self.bus.cart.rom.len(), true),
            d("Sound RAM", self.bus.snd.bus_ref().ram.len(), true),
            d("SRAM", self.bus.sram.len(), true),
            d("System Bus", 1 << 24, false),
        ]
    }

    fn peek(&self, domain: usize, a: usize) -> u8 {
        let word = |i: usize| self.bus.video.regs.get(i).map_or(0, |w| w.to_be_bytes()[a & 1]);
        let byte = |m: &[u8]| m.get(a).copied().unwrap_or(0);
        match domain {
            MAIN_RAM => byte(&self.bus.wram),
            VRAM => byte(&self.bus.video.vram),
            PALETTE => word(256 + a / 2),
            REGISTERS => word(a / 2),
            ROM => byte(&self.bus.cart.rom),
            SOUND_RAM => byte(&self.bus.snd.bus_ref().ram),
            SRAM => byte(&self.bus.sram),
            SYSTEM_BUS => self.bus.peek(a as u32),
            _ => 0,
        }
    }

    fn poke(&mut self, domain: usize, a: usize, value: u8) {
        let memory = match domain {
            MAIN_RAM => &mut self.bus.wram,
            VRAM => &mut self.bus.video.vram,
            ROM => &mut self.bus.cart.rom,
            SOUND_RAM => &mut self.bus.snd.bus().ram,
            SRAM => {
                self.bus.sram_dirty = true;
                &mut self.bus.sram
            }
            PALETTE | REGISTERS => {
                let i = a / 2 + if domain == PALETTE { 256 } else { 0 };
                if let Some(w) = self.bus.video.regs.get_mut(i) {
                    let mut b = w.to_be_bytes();
                    b[a & 1] = value;
                    *w = u16::from_be_bytes(b);
                }
                return;
            }
            _ => return,
        };
        if let Some(b) = memory.get_mut(a) {
            *b = value;
        }
    }

    fn registers(&self) -> Vec<(&'static str, u32)> {
        let mut r = vec![("M68K PC", self.pc), ("M68K SR", self.cpu.get_sr() as u32)];
        r.extend(D.iter().enumerate().map(|(i, n)| (*n, self.cpu.d(i))));
        r.extend(A.iter().enumerate().map(|(i, n)| (*n, self.cpu.a(i))));
        r
    }

    /// Only the data and address registers: the CPU has already fetched the words at the PC.
    fn set_register(&mut self, name: &str, value: u32) -> bool {
        if let Some(i) = D.iter().position(|n| *n == name) {
            self.cpu.set_d(i, value);
        } else if let Some(i) = A.iter().position(|n| *n == name) {
            self.cpu.set_a(i, value);
        } else {
            return false;
        }
        true
    }

    fn disassemble(&self, address: u32) -> Option<Instruction> {
        let word = |a: u32| u16::from_be_bytes([self.bus.peek(a), self.bus.peek(a + 1)]);
        Some(crate::disasm::disassemble(address, &word))
    }

    fn program_counter(&self) -> u32 {
        self.pc & 0xFF_FFFF
    }

    fn set_watches(&mut self, watches: &[Watch]) {
        if watches.is_empty() {
            self.bus.watch = None;
            return;
        }
        let cpu = &*self.cpu;
        self.bus.watch.get_or_insert_with(|| Box::new(Watcher::new(cpu))).set(watches);
    }
}
