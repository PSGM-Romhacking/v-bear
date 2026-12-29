//! The debugger, the disassembler and the Lua scripts from the command line, without a window
//! (`docs/tools.md`): runs a game for some frames and shows what was asked for, in this order.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use emu_api::{Core, DebugGroup, DebugValue, DebugView, Machine};
use emu_frontend::lua::{Env, Scripts};
use v_bear_core::{INFO, VBearCore, bios::Bios};

use crate::headless;

/// Lines of `--disasm` without an end.
const LINES: usize = 32;

/// The options only this mode has: any of them selects it.
const SELECT: [&str; 7] = ["--lua", "--disasm", "--dump", "--view", "--item", "--regs", "--shot"];

#[derive(Debug, PartialEq)]
enum Ask {
    Regs,
    Disasm(String),
    Dump(String),
    View(String),
    Item(String),
    Shot(PathBuf),
}

#[derive(Default)]
struct Options {
    rom: PathBuf,
    bios: Option<PathBuf>,
    state: Option<PathBuf>,
    frames: Option<u64>,
    input: String,
    scripts: Vec<PathBuf>,
    output: Option<PathBuf>,
    asks: Vec<Ask>,
}

pub fn wanted(args: &[String]) -> bool {
    args.iter().any(|a| SELECT.contains(&a.as_str()))
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut rom = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("missing value for {arg}"));
        match arg.as_str() {
            "--regs" => o.asks.push(Ask::Regs),
            "--disasm" => o.asks.push(Ask::Disasm(value()?)),
            "--dump" => o.asks.push(Ask::Dump(value()?)),
            "--view" => o.asks.push(Ask::View(value()?)),
            "--item" => o.asks.push(Ask::Item(value()?)),
            "--shot" => o.asks.push(Ask::Shot(value()?.into())),
            "--lua" => o.scripts.push(value()?.into()),
            "--output" => o.output = Some(value()?.into()),
            "--state" => o.state = Some(value()?.into()),
            "--input" => o.input = value()?,
            "-b" | "--bios" => o.bios = Some(value()?.into()),
            "--frames" => {
                let v = value()?;
                o.frames = Some(v.parse().map_err(|_| format!("invalid frame count: {v}"))?);
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option: {arg}")),
            _ if rom.is_none() => rom = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument: {arg}")),
        }
    }
    o.rom = rom.ok_or("no game given")?;
    Ok(o)
}

/// To the terminal; whoever reads may close it early (`| head`).
fn say(text: &str) {
    if writeln!(std::io::stdout(), "{text}").is_err() {
        std::process::exit(0);
    }
}

fn hex(s: &str) -> Result<u32, String> {
    let digits = s.trim().trim_start_matches('$').trim_start_matches("0x");
    u32::from_str_radix(digits, 16).map_err(|_| format!("not an address: {s}"))
}

/// `A-B`, both included, or `A:N`, in hexadecimal (N in decimal).
enum Span {
    From(u32),
    To(u32, u32),
    Count(u32, usize),
}

fn span(s: &str, pc: u32) -> Result<Span, String> {
    let start = |s: &str| if s.eq_ignore_ascii_case("pc") { Ok(pc) } else { hex(s) };
    if let Some((a, n)) = s.split_once(':') {
        return Ok(Span::Count(start(a)?, n.parse().map_err(|_| format!("not a number: {n}"))?));
    }
    match s.split_once('-') {
        Some((a, b)) => {
            let (a, b) = (start(a)?, hex(b)?);
            if b < a { Err(format!("{s}: the end comes before the start")) } else { Ok(Span::To(a, b)) }
        }
        None => Ok(Span::From(start(s)?)),
    }
}

/// A name as typed in a terminal: `main-ram` is `Main RAM`.
fn plain(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

/// The entry with that name or, if only one has it, with that part of a name.
fn find(names: &[&str], wanted: &str) -> Result<usize, String> {
    let w = plain(wanted);
    if let Some(i) = names.iter().position(|n| plain(n) == w) {
        return Ok(i);
    }
    let mut some = names.iter().enumerate().filter(|(_, n)| !w.is_empty() && plain(n).contains(&w));
    match (some.next(), some.next()) {
        (Some((i, _)), None) => Ok(i),
        _ => Err(format!("{wanted}: choose one of {}", names.join(", "))),
    }
}

fn write_png(path: &Path, width: usize, height: usize, pixels: impl Iterator<Item = u32>) -> Result<(), String> {
    let rgb: Vec<u8> = pixels.flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    image::RgbImage::from_raw(width as u32, height as u32, rgb).ok_or("picture size")?.save(path).map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!("{}: {width} × {height}", path.display());
    Ok(())
}

fn shot(core: &VBearCore, path: &Path) -> Result<(), String> {
    let f = core.video();
    write_png(path, f.width, f.height, (0..f.height).flat_map(|y| f.pixels[y * f.pitch..y * f.pitch + f.width].iter().copied()))
}

fn disasm(m: &dyn Machine, what: &str) -> Result<(), String> {
    let (mut a, end, count) = match span(what, m.program_counter())? {
        Span::From(a) => (a, u32::MAX, LINES),
        Span::To(a, b) => (a, b, usize::MAX),
        Span::Count(a, n) => (a, u32::MAX, n),
    };
    a &= 0xFF_FFFE;
    let bus = m.domains().iter().position(|d| d.name == "System Bus").ok_or("no system bus")?;
    for _ in 0..count {
        if a > end.min(0xFF_FFFF) {
            break;
        }
        let i = m.disassemble(a).ok_or("this system has no disassembler")?;
        let words: Vec<String> = (a..a + i.length).step_by(2).map(|w| format!("{:02X}{:02X}", m.peek(bus, w as usize), m.peek(bus, w as usize + 1))).collect();
        say(&format!("{a:06X}  {:24}  {}", words.join(" "), i.text));
        a += i.length;
    }
    Ok(())
}

/// `MEMORY[:SPAN][=FILE]`: to a file, or in hexadecimal.
fn dump(m: &dyn Machine, what: &str) -> Result<(), String> {
    let (what, file) = what.split_once('=').map_or((what, None), |(w, f)| (w, Some(f)));
    let (name, range) = what.split_once(':').map_or((what, None), |(n, r)| (n, Some(r)));
    let domains = m.domains();
    let d = find(&domains.iter().map(|d| d.name).collect::<Vec<_>>(), name)?;
    let size = domains[d].size;
    let (first, end) = match range.map(|r| span(r, 0)).transpose()? {
        None => (0, size),
        Some(Span::From(a)) => (a as usize, size),
        Some(Span::To(a, b)) => (a as usize, b as usize + 1),
        Some(Span::Count(a, n)) => (a as usize, (a as usize).saturating_add(n)),
    };
    if first > end || end > size {
        return Err(format!("{what}: {} has {size:X} bytes", domains[d].name));
    }
    let bytes: Vec<u8> = (first..end).map(|a| m.peek(d, a)).collect();
    if let Some(f) = file {
        std::fs::write(f, &bytes).map_err(|e| format!("{f}: {e}"))?;
        eprintln!("{f}: {} bytes", bytes.len());
        return Ok(());
    }
    for (i, row) in bytes.chunks(16).enumerate() {
        let words: Vec<String> = row.chunks(2).map(|w| w.iter().map(|b| format!("{b:02X}")).collect()).collect();
        let text: String = row.iter().map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '.' }).collect();
        say(&format!("{:06X}  {:39}  {text}", first + i * 16, words.join(" ")));
    }
    Ok(())
}

fn table(groups: &[DebugGroup]) {
    for g in groups {
        say(&format!("[{}]", g.title));
        for (name, value) in &g.rows {
            let value = match value {
                DebugValue::Text(t) | DebugValue::Color(_, t) => t.clone(),
                DebugValue::Flag(f) => if *f { "on" } else { "off" }.into(),
                DebugValue::Code(a) => format!("${a:06X}"),
            };
            say(&format!("  {name}: {value}"));
        }
    }
}

fn title(v: &DebugView) -> &'static str {
    match v {
        DebugView::Image { title, .. } | DebugView::Table { title, .. } => title,
    }
}

/// `VIEW[=FILE.png]`, or `all`.
fn view(core: &VBearCore, what: &str, output: &Path) -> Result<(), String> {
    let (name, file) = what.split_once('=').map_or((what, None), |(w, f)| (w, Some(PathBuf::from(f))));
    let views = core.debug_views();
    let titles: Vec<&str> = views.iter().map(title).collect();
    let chosen = if name == "all" { 0..views.len() } else { find(&titles, name).map(|i| i..i + 1)? };
    for v in &views[chosen] {
        match v {
            DebugView::Image { title, width, height, pixels, .. } => {
                let path = file.clone().unwrap_or_else(|| output.join(format!("{}.png", title.to_lowercase().replace(' ', "-"))));
                write_png(&path, *width, *height, pixels.iter().copied())?;
            }
            DebugView::Table { groups, .. } => table(groups),
        }
    }
    Ok(())
}

/// `VIEW:X,Y` (in items: dots, tiles or colors) or `VIEW:N`, the number in hexadecimal.
fn item(core: &VBearCore, what: &str) -> Result<(), String> {
    let (name, place) = what.split_once(':').ok_or(format!("{what}: write it as VIEW:X,Y or VIEW:NUMBER"))?;
    let views = core.debug_views();
    let images: Vec<(&str, usize, usize)> = views
        .iter()
        .filter_map(|v| match v {
            DebugView::Image { title, width, height, cell, .. } if *cell > 0 => Some((*title, width / cell, height / cell)),
            _ => None,
        })
        .collect();
    let (title, columns, rows) = images[find(&images.iter().map(|i| i.0).collect::<Vec<_>>(), name)?];
    let n = match place.split_once(',') {
        Some((x, y)) => {
            let number = |s: &str| s.trim().parse::<usize>().map_err(|_| format!("not a number: {s}"));
            let (x, y) = (number(x)?, number(y)?);
            if x >= columns || y >= rows {
                return Err(format!("{title} has {columns} × {rows} items"));
            }
            y * columns + x
        }
        None => hex(place)? as usize,
    };
    if n >= columns * rows {
        return Err(format!("{title} has {:X} items", columns * rows));
    }
    let found = core.debug_item(title, n);
    if found.is_empty() {
        eprintln!("{what}: nothing is drawn there");
    }
    table(&found);
    Ok(())
}

/// What scripts keep and ask for between frames.
struct Session {
    core: VBearCore,
    scripts: Scripts,
    game: String,
    output: PathBuf,
    /// Save state slots live only as long as the program.
    slots: Rc<RefCell<HashMap<u32, Vec<u8>>>>,
    frame: u64,
}

impl Session {
    fn env(&self) -> Env {
        let slots = self.slots.clone();
        let load = move |n| slots.borrow().get(&n).cloned().ok_or_else(|| format!("slot {n}: empty (on the command line, slots start empty)"));
        Env { system: &INFO, game: self.game.clone(), frame: self.frame, paused: false, load_slot: Box::new(load) }
    }

    fn settle(&mut self) -> Result<(), String> {
        for m in self.scripts.take_messages() {
            say(&m);
        }
        let w = self.scripts.wishes();
        self.slots.borrow_mut().extend(w.save_slots);
        if w.reset {
            self.core.reset();
        }
        if let Some(m) = w.message {
            say(&m);
        }
        if w.screenshot {
            shot(&self.core, &self.output.join(format!("screenshot-{:06}.png", self.frame)))?;
        }
        Ok(())
    }
}

fn run_with(o: Options) -> Result<bool, String> {
    let rom = emu_frontend::rom::read(&o.rom, true)?;
    let bios = match o.bios.clone().or_else(|| headless::default_bios(&o.rom)) {
        Some(p) => Some(Bios::load(&p).map_err(|e| format!("BIOS {}: {e}", p.display()))?),
        None => {
            eprintln!("BIOS: none, booting the cartridge directly");
            None
        }
    };
    let mut core = VBearCore::with_bios(48_000, bios);
    let record = o.asks.iter().any(|a| matches!(a, Ask::View(_) | Ask::Item(_)));
    core.set_debugging(record);
    core.load(&rom)?;
    if let Some(p) = &o.state {
        let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        core.load_state(headless::state_payload(&b)).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let presses = headless::presses(&o.input)?;
    let output = o.output.clone().unwrap_or_else(|| PathBuf::from("output"));
    let game = o.rom.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut scripts = Scripts::default();
    scripts.output = Some(output.clone());
    let mut s = Session { core, scripts, game, output, slots: Rc::default(), frame: 0 };
    for p in &o.scripts {
        let env = s.env();
        s.scripts.run(p, &mut s.core, &env);
        s.settle()?;
    }
    let mut sound = Vec::new();
    // without a number of frames, as long as there are scripts
    while o.frames.map_or(s.scripts.running(), |n| s.frame < n) {
        let mut pads = [0u16; 2];
        for &(f, b) in &presses {
            if (f..f + headless::PRESS).contains(&s.frame) {
                pads[0] |= v_bear_core::core::pad_bit(b);
            }
        }
        s.core.set_debugging(record || s.scripts.recording());
        let env = s.env();
        if s.scripts.wants_ticks() {
            s.scripts.tick(&mut s.core, &env);
        }
        if s.scripts.running() {
            s.scripts.frame(&mut s.core, &mut pads, &env);
        } else {
            s.core.run_frame(&pads);
        }
        s.core.take_audio(&mut sound);
        sound.clear();
        s.frame += 1;
        s.settle()?;
    }
    let env = s.env();
    s.scripts.stop_all(&mut s.core, &env);
    s.settle()?;
    for ask in &o.asks {
        let core = &mut s.core;
        match ask {
            Ask::View(v) => view(core, v, &s.output)?,
            Ask::Item(i) => item(core, i)?,
            Ask::Shot(p) => shot(core, p)?,
            ask => {
                let m = core.machine().ok_or("no game")?;
                match ask {
                    Ask::Disasm(d) => disasm(m.as_ref(), d)?,
                    Ask::Dump(d) => dump(m.as_ref(), d)?,
                    _ => m.registers().iter().for_each(|(name, v)| say(&format!("{name} {v:08X}"))),
                }
            }
        }
    }
    Ok(!s.scripts.failed())
}

pub fn run(args: &[String]) -> ExitCode {
    let options = match parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("v-bear: {e}\n\n{}", headless::USAGE);
            return ExitCode::from(2);
        }
    };
    match run_with(options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE, // the script's message says why
        Err(e) => {
            eprintln!("v-bear: {e}");
            ExitCode::FAILURE
        }
    }
}
