//! Lua scripts (Tools › Lua scripts…): read and change the memories, hear about accesses to
//! them, draw over the picture, press buttons. The functions have the names of BizHawk's Lua
//! console; the list is in docs/lua.md. `lua/prelude.lua` has the part written in Lua.
//!
//! Each script has its own Lua state, without the libraries that reach the computer (files,
//! programs, network): it can only write to the `output` folder of the scripts folder. It runs
//! as a coroutine: after each frame it goes on until `emu.frameadvance()`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, RichText, Stroke, Vec2};
use emu_api::{Access, Core, DebugValue, Machine, SystemInfo, Watch, WatchEvent};
use mlua::{Function, HookTriggers, IntoLuaMulti, Lua, LuaOptions, LuaString, MultiValue, StdLib, Table, Thread, Value, VmState};

use crate::config::Folder;
use crate::i18n::{tr, trf};
use crate::theme::bold;
use crate::widgets::Look;

/// A script may take this long in one frame; past it, it is stopped (an endless loop).
const TIME_LIMIT: Duration = Duration::from_secs(5);
const MEMORY_LIMIT: usize = 256 << 20;
const LOG_MAX: usize = 2000;
const DRAWINGS_MAX: usize = 20_000;

/// What scripts can wait for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bus(Access),
    FrameStart,
    FrameEnd,
    LoadState,
    SaveState,
    Exit,
}

impl Kind {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "read" => Kind::Bus(Access::Read),
            "write" => Kind::Bus(Access::Write),
            "execute" => Kind::Bus(Access::Execute),
            "framestart" => Kind::FrameStart,
            "frameend" => Kind::FrameEnd,
            "loadstate" => Kind::LoadState,
            "savestate" => Kind::SaveState,
            "exit" => Kind::Exit,
            _ => return None,
        })
    }
}

type LoadSlot = dyn Fn(u32) -> Result<Vec<u8>, String>;

/// What the app lends to the scripts for a call.
pub struct Env {
    pub system: &'static SystemInfo,
    pub game: String,
    pub frame: u64,
    pub paused: bool,
    /// The core's bytes in a save state slot.
    pub load_slot: Box<LoadSlot>,
}

/// What the scripts asked of the app.
#[derive(Default)]
pub struct Wishes {
    pub pause: Option<bool>,
    pub screenshot: bool,
    pub reset: bool,
    /// A script loaded a state into the core.
    pub state_loaded: bool,
    pub save_slots: Vec<(u32, Vec<u8>)>,
    pub message: Option<String>,
}

/// What the window asked of the app, which has the core.
pub enum Request {
    Run(PathBuf),
    Stop(PathBuf),
}

struct Hook {
    id: String,
    name: Option<String>,
    kind: Kind,
    first: u32,
    last: u32,
    call: Function,
}

#[derive(Clone)]
enum Drawing {
    /// Both corners included, in game pixels.
    Box { from: Pos2, to: Pos2, line: Color32, back: Color32 },
    Line { from: Pos2, to: Pos2, color: Color32 },
    Text { at: Pos2, size: f32, color: Color32, back: Color32, text: String, align: egui::Align2 },
    /// At a corner of the picture, in the window's own size.
    Window { at: Vec2, color: Color32, text: String, corner: egui::Align2 },
}

/// What a script's functions change.
#[derive(Default)]
struct Shared {
    hooks: Vec<Hook>,
    next_id: u64,
    drawings: Vec<Drawing>,
    log: Vec<String>,
    clear_log: bool,
    /// Buttons for the next frame: (player from 0, bit, pressed).
    pads: Vec<(usize, u16, bool)>,
    input: Vec<u16>,
    files: HashMap<u64, BufWriter<File>>,
    wishes: Wishes,
    record: bool,
    frame: u64,
    paused: bool,
    deadline: Option<Instant>,
    expired: bool,
    output: Option<PathBuf>,
}

/// The game, whole between frames; in the middle of one, only the machine.
enum Reach<'a> {
    Core(&'a mut (dyn Core + 'a), &'a Env),
    Machine(&'a mut (dyn Machine + 'a)),
}

#[derive(Clone, Copy, PartialEq)]
enum Waiting {
    Frame,
    Tick,
    /// The main part ended; events may still call it.
    Ended,
}

struct Script {
    path: PathBuf,
    // dropped in this order: the functions in `shared` belong to `lua`
    shared: Rc<RefCell<Shared>>,
    now: Table,
    main: Thread,
    lua: Lua,
    waiting: Waiting,
}

/// The scripts and their window.
#[derive(Default)]
pub struct Scripts {
    pub open: bool,
    running: Vec<Script>,
    /// Opened from outside the scripts folder in this session.
    opened: Vec<PathBuf>,
    /// The ones that stopped with an error.
    failed: BTreeMap<PathBuf, ()>,
    folder: Vec<PathBuf>,
    folder_read: Option<Instant>,
    log: VecDeque<String>,
    pending: Wishes,
    /// The core has watches of ours.
    watching: bool,
    /// Where scripts write, when it is not `output` in the scripts folder.
    pub output: Option<PathBuf>,
}

fn lua_error(message: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(message)
}

/// The message without the interpreter's call stack.
fn short(e: &mlua::Error) -> String {
    let text = match e {
        mlua::Error::CallbackError { cause, .. } => return short(cause),
        e => e.to_string(),
    };
    let text = text.split("\nstack traceback:").next().unwrap_or_default();
    text.trim_start_matches("runtime error: ").trim_start_matches("syntax error: ").to_owned()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Where a script writes.
fn output_dir(shared: &RefCell<Shared>) -> Result<PathBuf, String> {
    if let Some(dir) = &shared.borrow().output {
        return Ok(dir.clone());
    }
    Ok(Folder::Lua.dir().ok_or("no folder for the scripts")?.join("output"))
}

/// A plain file name in the output folder: scripts reach nothing outside it.
fn output_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':', '\0']) {
        return Err(format!("{name}: only a file name, without folders (it goes to the output folder)"));
    }
    let path = dir.join(name);
    if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return Err(format!("{name}: not a regular file"));
    }
    Ok(path)
}

/// A color as BizHawk takes it: 0xAARRGGBB, "#RRGGBB", "#AARRGGBB" or a name.
fn color(v: &Value, default: Color32) -> mlua::Result<Color32> {
    let argb = |n: u32| {
        let [a, r, g, b] = n.to_be_bytes();
        Color32::from_rgba_unmultiplied(r, g, b, a)
    };
    match v {
        Value::Nil => Ok(default),
        Value::Integer(n) => Ok(argb(*n as u32)),
        Value::Number(n) => Ok(argb(*n as i64 as u32)),
        Value::String(s) => {
            let s = s.to_str()?.to_lowercase();
            if let Some(hex) = s.strip_prefix('#') {
                let n = u32::from_str_radix(hex, 16).map_err(|_| lua_error(format!("not a color: {s}")))?;
                return Ok(argb(if hex.len() <= 6 { n | 0xFF00_0000 } else { n }));
            }
            Ok(argb(match s.as_str() {
                "transparent" => 0,
                "black" => 0xFF00_0000,
                "white" => 0xFFFF_FFFF,
                "gray" | "grey" => 0xFF80_8080,
                "red" => 0xFFFF_0000,
                "green" => 0xFF00_8000,
                "lime" => 0xFF00_FF00,
                "blue" => 0xFF00_00FF,
                "yellow" => 0xFFFF_FF00,
                "orange" => 0xFFFF_A500,
                "pink" => 0xFFFF_C0CB,
                "purple" => 0xFF80_0080,
                "magenta" => 0xFFFF_00FF,
                "cyan" => 0xFF00_FFFF,
                _ => return Err(lua_error(format!("not a color: {s}"))),
            }))
        }
        _ => Err(lua_error("a color is a number (0xAARRGGBB) or a text")),
    }
}

/// `n` bytes at `address`, checked against the size of the domain (numbered from 1).
fn span(m: &dyn Machine, domain: usize, address: i64, n: i64) -> mlua::Result<(usize, std::ops::Range<usize>, bool)> {
    let domains = m.domains();
    let d = domain.checked_sub(1).and_then(|i| domains.get(i)).ok_or_else(|| lua_error("no such memory domain"))?;
    let range = usize::try_from(address).ok().zip(usize::try_from(n).ok()).and_then(|(a, n)| Some(a..a.checked_add(n)?));
    match range {
        Some(r) if r.end <= d.size => Ok((domain - 1, r, d.writable)),
        _ => Err(lua_error(format!("{n} bytes at {address:#X} are outside {} ({:#X} bytes)", d.name, d.size))),
    }
}

/// The functions that need the game: `now.core(op, …)`.
fn core_op(lua: &Lua, shared: &RefCell<Shared>, reach: &mut Reach, op: &str, args: MultiValue) -> mlua::Result<MultiValue> {
    let machine_op = |m: &mut dyn Machine, args: MultiValue| match op {
        "peek" => {
            let (domain, address, n): (usize, i64, i64) = lua.unpack_multi(args)?;
            let (d, range, _) = span(m, domain, address, n)?;
            let bytes: Vec<u8> = range.map(|a| m.peek(d, a)).collect();
            lua.create_string(bytes)?.into_lua_multi(lua)
        }
        "poke" => {
            let (domain, address, bytes): (usize, i64, LuaString) = lua.unpack_multi(args)?;
            let bytes = bytes.as_bytes();
            let (d, range, writable) = span(m, domain, address, bytes.len() as i64)?;
            if !writable {
                return Err(lua_error("this memory domain is read-only"));
            }
            for (a, &b) in range.zip(bytes.iter()) {
                m.poke(d, a, b);
            }
            Ok(MultiValue::new())
        }
        "registers" => lua.create_table_from(m.registers())?.into_lua_multi(lua),
        "disassemble" => {
            let address: u32 = lua.unpack_multi(args)?;
            match m.disassemble(address) {
                Some(i) => (i.text, i.length).into_lua_multi(lua),
                None => Err(lua_error("this system has no disassembler")),
            }
        }
        "setregister" => {
            let (name, value): (String, u32) = lua.unpack_multi(args)?;
            if !m.set_register(&name, value) {
                return Err(lua_error(format!("{name}: no such register, or it cannot be changed")));
            }
            Ok(MultiValue::new())
        }
        _ => Err(lua_error("not available inside a memory event")),
    };
    if matches!(op, "peek" | "poke" | "registers" | "setregister" | "disassemble") {
        return match reach {
            Reach::Machine(m) => machine_op(*m, args),
            Reach::Core(c, _) => machine_op(c.machine().ok_or_else(|| lua_error("this system has no support for scripts"))?.as_mut(), args),
        };
    }
    let Reach::Core(core, env) = reach else { return Err(lua_error("not available inside a memory event")) };
    let load = |core: &mut dyn Core, state: &[u8]| {
        core.load_state(state).map_err(lua_error)?;
        shared.borrow_mut().wishes.state_loaded = true;
        Ok::<_, mlua::Error>(())
    };
    match op {
        "savestate" => lua.create_string(core.save_state())?.into_lua_multi(lua),
        "loadstate" => {
            let state: LuaString = lua.unpack_multi(args)?;
            load(*core, &state.as_bytes())?;
            Ok(MultiValue::new())
        }
        "saveslot" => {
            let slot: u32 = lua.unpack_multi(args)?;
            if !(1..=9).contains(&slot) {
                return Err(lua_error("slots go from 1 to 9"));
            }
            shared.borrow_mut().wishes.save_slots.push((slot, core.save_state()));
            Ok(MultiValue::new())
        }
        "loadslot" => {
            let slot: u32 = lua.unpack_multi(args)?;
            // one saved by this script and not written to its file yet
            let fresh = shared.borrow().wishes.save_slots.iter().rev().find(|s| s.0 == slot).map(|s| s.1.clone());
            match fresh.map_or_else(|| (env.load_slot)(slot), Ok) {
                Ok(state) => load(*core, &state)?,
                Err(e) => {
                    shared.borrow_mut().log.push(e);
                    return false.into_lua_multi(lua);
                }
            }
            true.into_lua_multi(lua)
        }
        "item" => {
            let (view, n): (String, usize) = lua.unpack_multi(args)?;
            let list = lua.create_table()?;
            for g in core.debug_item(&view, n) {
                let t = lua.create_table()?;
                t.raw_set("title", g.title)?;
                for (name, value) in g.rows {
                    match value {
                        DebugValue::Text(s) | DebugValue::Color(_, s) => t.raw_set(name, s)?,
                        DebugValue::Flag(f) => t.raw_set(name, f)?,
                        DebugValue::Code(a) => t.raw_set(name, format!("${a:06X}"))?,
                    }
                }
                list.raw_push(t)?;
            }
            list.into_lua_multi(lua)
        }
        _ => Err(lua_error(format!("unknown operation {op}"))),
    }
}

/// The functions that need no game, given to the prelude as `api`.
fn api_table(lua: &Lua, shared: &Rc<RefCell<Shared>>, core: &mut dyn Core, env: &Env) -> mlua::Result<Table> {
    let api = lua.create_table()?;
    macro_rules! def {
        ($name:literal, |$s:ident, $lua:pat_param, ()| $body:expr) => {
            def!($name, |$s, $lua, _none: ()| $body)
        };
        ($name:literal, |$s:ident, $lua:pat_param, ($($arg:ident),+): $t:ty| $body:expr) => {{
            let shared = shared.clone();
            api.raw_set($name, lua.create_function(move |$lua, ($($arg),+): $t| { let $s = &shared; $body })?)?;
        }};
        ($name:literal, |$s:ident, $lua:pat_param, $arg:ident: $t:ty| $body:expr) => {{
            let shared = shared.clone();
            api.raw_set($name, lua.create_function(move |$lua, $arg: $t| { let $s = &shared; $body })?)?;
        }};
    }
    let sys = env.system;
    api.raw_set("system", sys.short_name)?;
    api.raw_set("game", env.game.as_str())?;
    api.raw_set("width", sys.width)?;
    api.raw_set("height", sys.height)?;
    api.raw_set("players", sys.players)?;
    api.raw_set("buttons", lua.create_table_from(sys.buttons.iter().map(|b| (b.label, b.id.bit())))?)?;
    let domains = lua.create_table()?;
    for d in core.machine().ok_or_else(|| lua_error("this system has no support for scripts"))?.domains() {
        let t = lua.create_table()?;
        t.raw_set("name", d.name)?;
        t.raw_set("size", d.size)?;
        domains.raw_push(t)?;
    }
    api.raw_set("domains", domains)?;

    let start = Instant::now();
    api.raw_set("clock", lua.create_function(move |_, ()| Ok(start.elapsed().as_secs_f64()))?)?;
    api.raw_set("time", lua.create_function(|_, ()| Ok(crate::usage::now()))?)?;
    def!("expired", |s, _, ()| Ok(s.borrow().expired));
    def!("framecount", |s, _, ()| Ok(s.borrow().frame));
    def!("paused", |s, _, ()| Ok(s.borrow().paused));
    def!("log", |s, _, text: LuaString| {
        let mut s = s.borrow_mut();
        // a script that logs without end keeps only what the window can show
        if s.log.len() >= 2 * LOG_MAX {
            s.log.drain(..LOG_MAX);
        }
        s.log.push(text.to_string_lossy());
        Ok(())
    });
    def!("clear", |s, _, ()| {
        let mut s = s.borrow_mut();
        s.log.clear();
        s.clear_log = true;
        Ok(())
    });
    def!("record", |s, _, on: bool| {
        s.borrow_mut().record = on;
        Ok(())
    });
    def!("wish", |s, _, (what, text): (String, Option<String>)| {
        let w = &mut s.borrow_mut();
        match what.as_str() {
            "pause" | "unpause" => {
                w.paused = what == "pause";
                w.wishes.pause = Some(w.paused);
            }
            "screenshot" => w.wishes.screenshot = true,
            "reset" => w.wishes.reset = true,
            "message" => w.wishes.message = text,
            _ => {}
        }
        Ok(())
    });
    def!("pad", |s, _, (player, bit, on): (usize, u16, bool)| {
        s.borrow_mut().pads.push((player.saturating_sub(1), bit, on));
        Ok(())
    });
    def!("input", |s, _, player: usize| Ok(s.borrow().input.get(player.saturating_sub(1)).copied().unwrap_or(0)));

    def!("on", |s, _, (kind, call, first, last, name): (String, Function, i64, i64, Option<String>)| {
        let kind = Kind::from_name(&kind).ok_or_else(|| lua_error("unknown event"))?;
        let address = |a: i64| u32::try_from(a).map_err(|_| lua_error(format!("not an address: {a}")));
        let (first, last) = (address(first)?, address(last)?);
        if last < first {
            return Err(lua_error("the last address comes before the first"));
        }
        let mut s = s.borrow_mut();
        s.next_id += 1;
        let id = format!("event{}", s.next_id);
        s.hooks.push(Hook { id: id.clone(), name, kind, first, last, call });
        Ok(id)
    });
    fn off(s: &RefCell<Shared>, gone: impl Fn(&Hook) -> bool) -> bool {
        let mut s = s.borrow_mut();
        let before = s.hooks.len();
        s.hooks.retain(|h| !gone(h));
        s.hooks.len() < before
    }
    def!("off", |s, _, id: String| Ok(off(s, |h| h.id == id)));
    def!("offname", |s, _, name: String| Ok(off(s, |h| h.name.as_ref() == Some(&name))));

    def!("cleardraw", |s, _, ()| {
        s.borrow_mut().drawings.clear();
        Ok(())
    });
    type DrawArgs = (String, f32, f32, f32, f32, Value, Value, Option<LuaString>, Option<String>);
    def!("draw", |s, _, (what, x, y, a, b, fore, back, text, place): DrawArgs| {
        let mut s = s.borrow_mut();
        if s.drawings.len() >= DRAWINGS_MAX {
            return Err(lua_error("too many drawings in one frame"));
        }
        let at = Pos2::new(x, y);
        let fore = color(&fore, Color32::WHITE)?;
        let back = color(&back, Color32::TRANSPARENT)?;
        let text = text.map(|t| t.to_string_lossy()).unwrap_or_default();
        let place = place.unwrap_or_default();
        let h = if place.contains("right") { egui::Align::Max } else if place.contains("center") { egui::Align::Center } else { egui::Align::Min };
        let v = if place.contains("bottom") { egui::Align::Max } else if place.contains("middle") { egui::Align::Center } else { egui::Align::Min };
        let align = egui::Align2([h, v]);
        s.drawings.push(match what.as_str() {
            "box" => Drawing::Box { from: Pos2::new(x.min(a), y.min(b)), to: Pos2::new(x.max(a), y.max(b)), line: fore, back },
            "line" => Drawing::Line { from: at, to: Pos2::new(a, b), color: fore },
            "text" => Drawing::Text { at, size: a.clamp(1.0, 200.0), color: fore, back, text, align },
            _ => Drawing::Window { at: at.to_vec2(), color: fore, text, corner: align },
        });
        Ok(())
    });

    // files, all in the output folder; an error comes back as (nil, message), as in Lua's io
    fn answer<T: mlua::IntoLua>(lua: &Lua, r: Result<T, String>) -> mlua::Result<MultiValue> {
        match r {
            Ok(v) => v.into_lua_multi(lua),
            Err(e) => (Value::Nil, e).into_lua_multi(lua),
        }
    }
    def!("openfile", |s, lua, (name, append): (String, bool)| {
        let open = || -> Result<u64, String> {
            let dir = output_dir(s)?;
            let path = output_file(&dir, &name)?;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let file = File::options().create(true).write(true).append(append).truncate(!append).open(path).map_err(|e| format!("{name}: {e}"))?;
            let mut s = s.borrow_mut();
            if s.files.len() >= 64 {
                return Err("too many files open".into());
            }
            s.next_id += 1;
            let id = s.next_id;
            s.files.insert(id, BufWriter::new(file));
            Ok(id)
        };
        answer(lua, open())
    });
    def!("writefile", |s, _, (id, bytes): (u64, LuaString)| {
        let mut s = s.borrow_mut();
        let f = s.files.get_mut(&id).ok_or_else(|| lua_error("the file is closed"))?;
        f.write_all(&bytes.as_bytes()).map_err(lua_error)
    });
    def!("closefile", |s, _, id: u64| {
        let f = s.borrow_mut().files.remove(&id);
        f.map_or(Ok(()), |mut f| f.flush().map_err(lua_error))
    });
    def!("readfile", |s, lua, name: String| {
        let read = || -> Result<Vec<u8>, String> {
            // what was written and is still in memory comes first
            for f in s.borrow_mut().files.values_mut() {
                f.flush().map_err(|e| e.to_string())?;
            }
            let path = output_file(&output_dir(s)?, &name)?;
            let size = std::fs::metadata(&path).map_err(|e| format!("{name}: {e}"))?.len();
            if size > MEMORY_LIMIT as u64 / 4 {
                return Err(format!("{name}: too large"));
            }
            std::fs::read(path).map_err(|e| format!("{name}: {e}"))
        };
        match read() {
            Ok(b) => lua.create_string(b)?.into_lua_multi(lua),
            Err(e) => (Value::Nil, e).into_lua_multi(lua),
        }
    });
    Ok(api)
}

impl Script {
    fn new(path: &Path, core: &mut dyn Core, env: &Env, output: Option<PathBuf>) -> mlua::Result<Self> {
        let source = std::fs::read(path).map_err(lua_error)?;
        let libs = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
        let lua = Lua::new_with(libs, LuaOptions::default())?;
        lua.set_memory_limit(MEMORY_LIMIT)?;
        let shared = Rc::new(RefCell::new(Shared { output, ..Default::default() }));
        let timer = shared.clone();
        lua.set_global_hook(HookTriggers::new().every_nth_instruction(10_000), move |_, _| {
            // (a drawing or a file being written holds `shared`, but never runs Lua)
            if let Ok(mut s) = timer.try_borrow_mut()
                && s.deadline.is_some_and(|d| Instant::now() > d)
            {
                s.expired = true;
            }
            if timer.try_borrow().is_ok_and(|s| s.expired) {
                return Err(lua_error(format!("stopped: more than {} seconds without emu.frameadvance()", TIME_LIMIT.as_secs())));
            }
            Ok(VmState::Continue)
        })?;
        let now = lua.create_table()?;
        let api = api_table(&lua, &shared, core, env)?;
        lua.load(include_str!("lua/prelude.lua")).set_name("=prelude").set_mode(mlua::chunk::ChunkMode::Text).call::<()>((api, now.clone()))?;
        // a script saved by an editor that puts a mark at the start
        let source = source.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&source);
        let chunk = lua.load(source).set_name(format!("@{}", name_of(path))).set_mode(mlua::chunk::ChunkMode::Text).into_function()?;
        let main = lua.create_thread(chunk)?;
        Ok(Self { path: path.to_owned(), shared, now, main, lua, waiting: Waiting::Frame })
    }

    /// Runs `f` with the game within reach of the script.
    fn with<R>(&self, reach: Reach, f: impl FnOnce() -> mlua::Result<R>) -> mlua::Result<R> {
        let reach = RefCell::new(reach);
        self.lua.scope(|scope| {
            let core = scope.create_function(|lua, (op, args): (LuaString, MultiValue)| {
                let mut reach = reach.try_borrow_mut().map_err(lua_error)?;
                core_op(lua, &self.shared, &mut reach, &op.to_str()?, args)
            })?;
            self.now.raw_set("core", core)?;
            f()
        })
    }

    /// The main part, up to where it waits again.
    fn resume(&mut self, core: &mut dyn Core, env: &Env) -> mlua::Result<()> {
        self.shared.borrow_mut().drawings.clear();
        let got = self.with(Reach::Core(core, env), || self.main.resume::<MultiValue>(()))?;
        let tick = matches!(got.front(), Some(Value::String(s)) if s.as_bytes() == b"tick");
        self.waiting = if !self.main.is_resumable() {
            Waiting::Ended
        } else if tick {
            Waiting::Tick
        } else {
            Waiting::Frame
        };
        Ok(())
    }

    fn calls(&self, kind: Kind) -> Vec<Function> {
        self.shared.borrow().hooks.iter().filter(|h| h.kind == kind).map(|h| h.call.clone()).collect()
    }

    fn event(&self, kind: Kind, core: &mut dyn Core, env: &Env) -> mlua::Result<()> {
        for f in self.calls(kind) {
            self.with(Reach::Core(&mut *core, env), || f.call::<()>(()))?;
        }
        Ok(())
    }

    fn access(&self, machine: &mut dyn Machine, e: &WatchEvent) -> mlua::Result<()> {
        let end = e.address.saturating_add(u32::from(e.bytes));
        let hit = |h: &&Hook| h.kind == Kind::Bus(e.access) && h.first < end && e.address <= h.last;
        let calls: Vec<Function> = self.shared.borrow().hooks.iter().filter(hit).map(|h| h.call.clone()).collect();
        // BizHawk's MemoryCallbackFlags: size, access, CPU 0 (here: not a DMA)
        let size = match e.bytes {
            1 => 1,
            2 => 2,
            _ => 3,
        };
        let access = match e.access {
            Access::Read => 1,
            Access::Write => 2,
            Access::Execute => 4,
        };
        let flags = size << 16 | access << 12 | u32::from(!e.dma) << 8;
        for f in calls {
            self.with(Reach::Machine(&mut *machine), || f.call::<()>((e.address, e.value, flags)))?;
            // many short calls add up without the interpreter's own check
            if self.shared.borrow().deadline.is_some_and(|d| Instant::now() > d) {
                return Err(lua_error(format!("stopped: its memory events took more than {} seconds in one frame", TIME_LIMIT.as_secs())));
            }
        }
        Ok(())
    }

    fn begin(&self, env: &Env) {
        let mut s = self.shared.borrow_mut();
        s.frame = env.frame;
        s.paused = env.paused;
        s.expired = false;
        s.deadline = Some(Instant::now() + TIME_LIMIT);
    }
}

impl Scripts {
    pub fn running(&self) -> bool {
        !self.running.is_empty()
    }

    /// The messages, oldest first.
    pub fn messages(&self) -> impl Iterator<Item = &str> {
        self.log.iter().map(String::as_str)
    }

    /// The messages since the last call, for whoever has no window to show them.
    pub fn take_messages(&mut self) -> Vec<String> {
        self.log.drain(..).collect()
    }

    /// Some script stopped with an error.
    pub fn failed(&self) -> bool {
        !self.failed.is_empty()
    }

    /// A script wants what the core records for the debugger.
    pub fn recording(&self) -> bool {
        self.running.iter().any(|s| s.shared.borrow().record)
    }

    pub fn wants_ticks(&self) -> bool {
        self.running.iter().any(|s| s.waiting == Waiting::Tick)
    }

    pub fn wishes(&mut self) -> Wishes {
        std::mem::take(&mut self.pending)
    }

    fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        for line in text.split('\n') {
            if self.log.len() >= LOG_MAX {
                self.log.pop_front();
            }
            self.log.push_back(line.to_owned());
        }
    }

    /// Takes what the scripts left (log, wishes) and drops the ones that failed or have nothing
    /// more to do.
    fn settle(&mut self, results: Vec<mlua::Result<()>>) {
        let mut results = results.into_iter();
        let mut lines = Vec::new();
        let mut keep = Vec::new();
        for script in std::mem::take(&mut self.running) {
            let result = results.next().unwrap_or(Ok(()));
            let name = name_of(&script.path);
            let idle = {
                let mut s = script.shared.borrow_mut();
                if std::mem::take(&mut s.clear_log) {
                    self.log.clear();
                }
                lines.append(&mut s.log);
                let w = std::mem::take(&mut s.wishes);
                self.pending.pause = w.pause.or(self.pending.pause);
                self.pending.screenshot |= w.screenshot;
                self.pending.reset |= w.reset;
                self.pending.state_loaded |= w.state_loaded;
                self.pending.save_slots.extend(w.save_slots);
                self.pending.message = w.message.or(self.pending.message.take());
                s.hooks.is_empty()
            };
            match result {
                Err(e) => {
                    script.finish();
                    lines.push(short(&e));
                    lines.push(trf("{name} stopped", &[("name", &name)]));
                    self.failed.insert(script.path.clone(), ());
                }
                Ok(()) if script.waiting == Waiting::Ended && idle => {
                    script.finish();
                    lines.push(trf("{name} ended", &[("name", &name)]));
                }
                Ok(()) => keep.push(script),
            }
        }
        self.running = keep;
        for l in lines {
            self.say(l);
        }
    }

    /// Runs one frame of the game with the scripts around it: `onframestart`, the frame with its
    /// memory events, `onframeend`, and the main part of each script.
    pub fn frame(&mut self, core: &mut dyn Core, input: &mut [u16], env: &Env) {
        let mut results: Vec<mlua::Result<()>> = Vec::new();
        for s in &self.running {
            s.begin(env);
            results.push(s.event(Kind::FrameStart, core, env));
            for (player, bit, on) in std::mem::take(&mut s.shared.borrow_mut().pads) {
                if let Some(p) = input.get_mut(player) {
                    *p = if on { *p | bit } else { *p & !bit };
                }
            }
        }
        for s in &self.running {
            s.shared.borrow_mut().input = input.to_vec();
        }
        let watches: Vec<Watch> = self
            .running
            .iter()
            .flat_map(|s| {
                let s = s.shared.borrow();
                let watch = |h: &Hook| match h.kind {
                    Kind::Bus(access) => Some(Watch { access, first: h.first, last: h.last }),
                    _ => None,
                };
                s.hooks.iter().filter_map(watch).collect::<Vec<_>>()
            })
            .collect();
        if self.watching || !watches.is_empty() {
            self.watching = !watches.is_empty();
            if let Some(mut m) = core.machine() {
                m.set_watches(&watches);
            }
        }
        let scripts = &self.running;
        core.run_frame_watched(input, &mut |machine, e| {
            for (s, result) in scripts.iter().zip(&mut results) {
                if result.is_ok() {
                    *result = s.access(machine, e);
                }
            }
        });
        for (s, result) in self.running.iter_mut().zip(&mut results) {
            if result.is_ok() {
                *result = s.event(Kind::FrameEnd, core, env);
            }
            if result.is_ok() && s.waiting == Waiting::Frame {
                *result = s.resume(core, env);
            }
        }
        self.settle(results);
        self.unwatch(core);
    }

    /// Without scripts the core goes back to its normal speed.
    fn unwatch(&mut self, core: &mut dyn Core) {
        if self.watching && self.running.is_empty() {
            self.watching = false;
            if let Some(mut m) = core.machine() {
                m.set_watches(&[]);
            }
        }
    }

    /// The scripts waiting with `emu.yield`.
    pub fn tick(&mut self, core: &mut dyn Core, env: &Env) {
        let run = |s: &mut Script| {
            if s.waiting != Waiting::Tick {
                return Ok(());
            }
            s.begin(env);
            s.resume(core, env)
        };
        let results = self.running.iter_mut().map(run).collect();
        self.settle(results);
        self.unwatch(core);
    }

    pub fn event(&mut self, kind: Kind, core: &mut dyn Core, env: &Env) {
        let run = |s: &Script| {
            s.begin(env);
            s.event(kind, core, env)
        };
        let results = self.running.iter().map(run).collect();
        self.settle(results);
        self.unwatch(core);
    }

    /// Starts a script; one already running starts over.
    pub fn run(&mut self, path: &Path, core: &mut dyn Core, env: &Env) {
        self.stop(path, core, env);
        self.failed.remove(path);
        self.say(trf("{name} started", &[("name", &name_of(path))]));
        match Script::new(path, core, env, self.output.clone()) {
            Ok(mut s) => {
                s.begin(env);
                let result = s.resume(core, env);
                let mut results: Vec<_> = self.running.iter().map(|_| Ok(())).collect();
                results.push(result);
                self.running.push(s);
                self.settle(results);
            }
            Err(e) => {
                self.say(short(&e));
                self.failed.insert(path.to_owned(), ());
            }
        }
    }

    pub fn stop(&mut self, path: &Path, core: &mut dyn Core, env: &Env) {
        let Some(i) = self.running.iter().position(|s| s.path == path) else { return };
        let s = &mut self.running[i];
        s.waiting = Waiting::Frame; // or `settle` would say that it ended by itself
        s.begin(env);
        let result = s.event(Kind::Exit, core, env);
        s.finish();
        // `settle` takes its last messages and drops it
        let stopped = trf("{name} stopped", &[("name", &name_of(path))]);
        self.settle(Vec::new());
        self.running.retain(|s| s.path != path);
        if let Err(e) = result {
            self.say(short(&e));
        }
        self.say(stopped);
        self.unwatch(core);
    }

    pub fn stop_all(&mut self, core: &mut dyn Core, env: &Env) {
        while let Some(s) = self.running.first() {
            let path = s.path.clone();
            self.stop(&path, core, env);
        }
    }

    /// Draws what the scripts drew over the picture, which has `size` game pixels.
    pub fn paint(&self, painter: &egui::Painter, picture: Rect, size: [usize; 2]) {
        if self.running.is_empty() {
            return;
        }
        let painter = painter.with_clip_rect(picture.intersect(painter.clip_rect()));
        let k = Vec2::new(picture.width() / size[0] as f32, picture.height() / size[1] as f32);
        let at = |p: Pos2| picture.min + p.to_vec2() * k;
        let text = |pos: Pos2, align: egui::Align2, text: &str, font: egui::FontId, color: Color32, back: Color32| {
            let g = painter.layout_no_wrap(text.to_owned(), font, color);
            let r = align.anchor_size(pos, g.size());
            painter.rect_filled(r, 0.0, back);
            painter.galley(r.min, g, color);
        };
        for s in &self.running {
            for d in &s.shared.borrow().drawings {
                match d {
                    Drawing::Box { from, to, line, back } => {
                        let r = Rect::from_min_max(at(*from), at(*to + Vec2::splat(1.0)));
                        painter.rect_filled(r, 0.0, *back);
                        // the outline is one game pixel thick, inside the box
                        let (x, y) = (k.x.min(r.width()), k.y.min(r.height()));
                        for side in [
                            Rect::from_min_size(r.min, Vec2::new(r.width(), y)),
                            Rect::from_min_max(Pos2::new(r.left(), r.bottom() - y), r.max),
                            Rect::from_min_size(r.min, Vec2::new(x, r.height())),
                            Rect::from_min_max(Pos2::new(r.right() - x, r.top()), r.max),
                        ] {
                            painter.rect_filled(side, 0.0, *line);
                        }
                    }
                    Drawing::Line { from, to, color } => {
                        let half = Vec2::splat(0.5);
                        painter.line_segment([at(*from + half), at(*to + half)], Stroke::new(k.y, *color));
                    }
                    Drawing::Text { at: p, size, color, back, text: t, align } => {
                        text(at(*p), *align, t, egui::FontId::monospace(size * k.y), *color, *back);
                    }
                    Drawing::Window { at: p, color, text: t, corner } => {
                        let from = corner.pos_in_rect(&picture);
                        let sign = |a: egui::Align| if a == egui::Align::Max { -1.0 } else { 1.0 };
                        let pos = from + Vec2::new(p.x * sign(corner.x()), p.y * sign(corner.y()));
                        text(pos, *corner, t, egui::FontId::monospace(14.0), *color, Color32::from_black_alpha(160));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ window

    /// Shows the window (if open).
    pub fn show(&mut self, ctx: &egui::Context, look: &Look, game: bool) -> Vec<Request> {
        let mut requests = Vec::new();
        if !self.open {
            return requests;
        }
        let id = egui::ViewportId::from_hash_of("lua");
        let builder = egui::ViewportBuilder::default().with_title(tr("Lua scripts")).with_inner_size([720.0, 560.0]).with_min_inner_size([480.0, 360.0]);
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                self.open = false;
            }
            self.body(ui, look, game, &mut requests);
        });
        ctx.request_repaint_of(id);
        requests
    }

    pub(crate) fn body(&mut self, ui: &mut egui::Ui, look: &Look, game: bool, requests: &mut Vec<Request>) {
        // the folder may change at any time (a new script, saved by the editor)
        if self.folder_read.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.folder_read = Some(Instant::now());
            let files = Folder::Lua.dir().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path());
            self.folder = files.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lua"))).collect();
            self.folder.sort();
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(look.p.bg_main)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            look.strip(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(tr("Open script…")).clicked() {
                        let mut dialog = rfd::FileDialog::new().set_title(tr("Open script…")).add_filter("Lua", &["lua"]);
                        if let Some(d) = Folder::Lua.dir().filter(|d| d.is_dir()) {
                            dialog = dialog.set_directory(d);
                        }
                        if let Some(p) = dialog.pick_file() {
                            if !self.opened.contains(&p) && !self.folder.contains(&p) {
                                self.opened.push(p.clone());
                            }
                            if game {
                                requests.push(Request::Run(p));
                            }
                        }
                    }
                    if ui.button(tr("Open folder")).clicked()
                        && let Some(d) = Folder::Lua.dir()
                        && std::fs::create_dir_all(&d).is_ok()
                    {
                        crate::app::open_folder(Some(d));
                    }
                    if ui.button(tr("Clear messages")).clicked() {
                        self.log.clear();
                    }
                });
                ui.add_space(8.0);
            });
            egui::Frame::new().inner_margin(14).show(ui, |ui| {
                if !game {
                    look.hint(ui, &tr("Open a game to run scripts"));
                }
                let list: Vec<PathBuf> = self.opened.iter().chain(&self.folder).cloned().collect();
                if list.is_empty() {
                    look.hint(ui, &tr("Put .lua files in the scripts folder, or open one from anywhere"));
                }
                egui::ScrollArea::vertical().id_salt("scripts").max_height(ui.available_height() * 0.4).show(ui, |ui| {
                    for path in list {
                        ui.push_id(&path, |ui| self.row(ui, look, game, &path, requests));
                    }
                });
                look.section(ui, &tr("Messages"));
                let font = egui::FontId::monospace(look.f.base);
                let line = ui.fonts_mut(|f| f.row_height(&font));
                egui::Frame::new().fill(look.p.bg_sidebar).stroke(Stroke::new(1.0, look.p.border)).inner_margin(10).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    egui::ScrollArea::both().id_salt("log").auto_shrink([false, false]).stick_to_bottom(true).show_rows(ui, line, self.log.len(), |ui, rows| {
                        for l in self.log.range(rows) {
                            ui.add(egui::Label::new(RichText::new(l).font(font.clone()).color(look.p.text_main)).extend());
                        }
                    });
                });
            });
        });
    }

    fn row(&self, ui: &mut egui::Ui, look: &Look, game: bool, path: &Path, requests: &mut Vec<Request>) {
        let running = self.running.iter().any(|s| s.path == path);
        let color = if running {
            look.p.success
        } else if self.failed.contains_key(path) {
            look.p.danger_text
        } else {
            look.p.text_muted
        };
        ui.horizontal(|ui| {
            look.swatch(ui, color, look.p.border);
            ui.label(RichText::new(name_of(path)).font(bold(look.f.base)).color(look.p.text_main)).on_hover_text(path.display().to_string());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(running, egui::Button::new(tr("Stop"))).clicked() {
                    requests.push(Request::Stop(path.to_owned()));
                }
                if ui.add_enabled(game, egui::Button::new(tr(if running { "Restart" } else { "Run" }))).clicked() {
                    requests.push(Request::Run(path.to_owned()));
                }
            });
        });
    }
}

impl Script {
    /// Writes what is left of its files and lets go of its functions.
    fn finish(&self) {
        let mut s = self.shared.borrow_mut();
        let files = std::mem::take(&mut s.files);
        for (_, mut f) in files {
            if let Err(e) = f.flush() {
                s.log.push(e.to_string());
            }
        }
        s.hooks.clear();
    }
}
