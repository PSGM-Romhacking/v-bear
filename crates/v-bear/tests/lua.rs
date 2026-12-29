//! Lua scripts on the real core, with a program made here: needs no ROM or BIOS.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use emu_api::Core;
use emu_frontend::lua::{Env, Kind, Scripts};
use v_bear_core::{INFO, VBearCore};

/// Each frame's worth of program, forever: a call to $1100, which copies a word from ROM ($2000)
/// to RAM, and from there to VRAM; and a DMA of two words from $2000 to VRAM.
fn rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x1_0000];
    let mut put = |at: usize, words: &[u16]| {
        for (i, w) in words.iter().enumerate() {
            rom[at + i * 2..at + i * 2 + 2].copy_from_slice(&w.to_be_bytes());
        }
    };
    put(0, &[0x00FF, 0xFFFE, 0x0000, 0x1000]);
    put(0x1000, &[
        0x4EB9, 0x0000, 0x1100, //                 $1000 JSR $1100
        0x23FC, 0x0000, 0x2000, 0x00E9, 0x0020, // $1006 MOVE.L #$2000,$E90020     DMA source
        0x23FC, 0x00F4, 0x0040, 0x00E9, 0x0024, // $1010 MOVE.L #$F40040,$E90024   destination
        0x33FC, 0x0001, 0x00E9, 0x0028, //         $101A MOVE.W #1,$E90028         two words
        0x33FC, 0x9800, 0x00E9, 0x002A, //         $1022 MOVE.W #$9800,$E9002A     go
        0x60FE, //                                 $102A BRA to itself
    ]);
    put(0x1100, &[
        0x3039, 0x0000, 0x2000, // $1100 MOVE.W $2000,D0
        0x33C0, 0x00FF, 0x0100, // $1106 MOVE.W D0,$FF0100   (a copy of $FC0100)
        0x33F9, 0x00FC, 0x0100, 0x00F4, 0x0060, // $110C MOVE.W $FC0100,$F40060
        0x4E75, //                 $1116 RTS
    ]);
    put(0x2000, &[0x1234, 0x5678]);
    rom
}

/// A folder for this run, as the scripts folder.
fn folder() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lua");
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = emu_frontend::config::Config::default();
        c.dirs.insert("lua".into(), dir.clone());
        c.apply_dirs();
        dir
    })
}

struct Run {
    core: VBearCore,
    scripts: Scripts,
    path: PathBuf,
}

fn env() -> Env {
    Env { system: &INFO, game: "Test".into(), frame: 7, paused: false, load_slot: Box::new(|_| Err("empty".into())) }
}

impl Run {
    fn new(name: &str, script: &str) -> Self {
        let path = folder().join(format!("{name}.lua"));
        std::fs::write(&path, script).unwrap();
        let mut core = VBearCore::new(48_000);
        core.load(&rom()).unwrap();
        let mut scripts = Scripts::default();
        scripts.run(&path, &mut core, &env());
        Self { core, scripts, path }
    }

    fn frames(&mut self, n: usize) -> &mut Self {
        for _ in 0..n {
            self.scripts.frame(&mut self.core, &mut [0, 0], &env());
        }
        self
    }

    fn stop(&mut self) -> &mut Self {
        self.scripts.stop(&self.path, &mut self.core, &env());
        self
    }

    /// The script's own messages.
    fn log(&self) -> Vec<&str> {
        self.scripts.messages().filter(|m| !m.starts_with('{') && !m.ends_with(" started") && !m.ends_with(" ended") && !m.ends_with(" stopped")).collect()
    }
}

#[test]
fn memory_events_say_who_touched_what() {
    let mut r = Run::new("events", r#"
        local function show(what)
          return function(addr, val, flags)
            print(string.format("%s %06X %X %X pc=%06X", what, addr, val, flags, emu.getregister("M68K PC")))
          end
        end
        event.on_bus_read_range(show("R"), 0x2000, 0x2003)
        event.on_bus_write(show("W"), 0xFC0100)
        event.onmemorywrite(show("V"), 0xF40060)
        event.on_bus_write_range(show("D"), 0xF40040, 0xF40043)
        event.on_bus_exec(show("X"), 0x1100, "routine", "System Bus")
    "#);
    r.frames(2);
    assert_eq!(r.log(), [
        "X\t001100\t3039".replace('\t', " ") + " 24100 pc=001100", // before it runs
        "R 002000 1234 21100 pc=001100".into(),
        "W FC0100 1234 22100 pc=001106".into(), // through another copy of the RAM
        "V F40060 1234 22100 pc=00110C".into(),
        "R 002000 1234 21000 pc=001022".into(), // no CPU flag: DMA
        "D F40040 1234 22000 pc=001022".into(),
        "R 002002 5678 21000 pc=001022".into(),
        "D F40042 5678 22000 pc=001022".into(),
    ]);
    assert!(r.scripts.running(), "events keep it alive after its main part ends");
}

/// The CPU reads its own instructions: those are not data.
#[test]
fn instruction_fetches_are_not_reads() {
    let mut r = Run::new("fetch", "event.on_bus_read_range(function(a) print(a) end, 0x1000, 0x11FF)");
    assert_eq!(r.frames(1).log(), Vec::<&str>::new());
}

#[test]
fn memories_have_the_right_bytes_and_order() {
    let mut r = Run::new("memory", r#"
        emu.frameadvance()
        assert(memory.getcurrentmemorydomain() == "Main RAM")
        assert(memory.read_u16_be(0x100) == 0x1234)
        assert(memory.read_u16_le(0x100) == 0x3412)
        assert(memory.read_u16_be(0x2000, "ROM") == 0x1234)
        assert(memory.read_u32_be(0xF40040, "System Bus") == 0x12345678)
        assert(memory.usememorydomain("VRAM") and not memory.usememorydomain("none"))
        assert(memory.read_u16_be(0x60) == 0x1234 and mainmemory.read_u8(0x101) == 0x34)
        memory.write_s16_be(0x200, -2)
        assert(memory.read_s16_be(0x200) == -2 and memory.read_u16_be(0x200) == 0xFFFE)
        memory.write_u16_be(0, 0x7FFF, "Palette")
        assert(memory.read_u16_be(0xF00200, "System Bus") == 0x7FFF)
        assert(memory.read_bytes_as_array(0x2000, 4, "ROM")[4] == 0x78)
        assert(memory.readbyterange(0x2000, 4, "ROM")[0] == 0x12)
        assert(memory.getmemorydomainsize("VRAM") == 0x20000)
        assert(not pcall(memory.read_u8, 0x20000, "VRAM"), "outside")
        assert(not pcall(memory.read_u8, -1), "negative")
        assert(not pcall(memory.write_u8, 0, 0, "System Bus"), "read-only")
        assert(bit.band(0xFF00, 0x0FF0) == 0x0F00 and bit.rol(0x80000001, 1) == 3)
        emu.setregister("M68K D3", 0x1234)
        assert(emu.getregister("M68K D3") == 0x1234)
        assert(not pcall(emu.setregister, "M68K PC", 0))
        print("done", emu.framecount(), gameinfo.getromname())
    "#);
    assert_eq!(r.frames(1).log(), ["done\t7\tTest"]);
}

#[test]
fn buttons_and_states() {
    let mut r = Run::new("states", r#"
        emu.frameadvance()
        local id = memorysavestate.savecorestate()
        mainmemory.write_u8(0x500, 9)
        memorysavestate.loadcorestate(id)
        assert(mainmemory.read_u8(0x500) == 0)
        joypad.set({ A = true, ["P2 Start"] = true })
        emu.frameadvance()
        local b = joypad.get()
        assert(b["P1 A"] and b["P2 Start"] and not b["P1 B"])
        emu.frameadvance()
        assert(not joypad.get(1).A, "for one frame only")
        assert(savestate.loadslot(3) == false)
        savestate.saveslot(3)
        client.pause()
        print("done")
    "#);
    assert_eq!(r.frames(3).log(), ["empty", "done"]);
    let w = r.scripts.wishes();
    assert!(w.state_loaded && w.pause == Some(true) && w.save_slots.len() == 1 && w.save_slots[0].0 == 3);
}

#[test]
fn what_would_reach_the_computer_is_not_there() {
    let mut r = Run::new("sandbox", r#"
        assert(not (require or package or debug or dofile or loadfile or string.dump))
        assert(not (os.execute or os.remove or os.getenv or io.popen))
        for _, name in ipairs{ "../x", "a/b", "C:x", "\\x", "", ".x", "/etc/passwd" } do
          assert(not io.open(name, "w"), name)
          assert(not io.open(name), name)
        end
        assert(not load("\27Lua"))
        assert(not pcall(setmetatable, {}, { __gc = print }))
        local f = assert(io.open("out.txt", "w"))
        f:write("one\n", 2, "\n")
        local lines = {}
        for l in io.lines("out.txt") do lines[#lines + 1] = l end
        assert(#lines == 2 and lines[2] == "2")
        print("done")
    "#);
    assert_eq!(r.frames(1).log(), ["done"]);
    assert_eq!(std::fs::read_to_string(folder().join("output/out.txt")).unwrap(), "one\n2\n");
}

#[test]
fn an_error_stops_only_that_script() {
    let mut r = Run::new("good", "while true do emu.frameadvance() end");
    let bad = folder().join("bad.lua");
    std::fs::write(&bad, "emu.frameadvance()\nlocal x = nil + 1").unwrap();
    r.scripts.run(&bad, &mut r.core, &env());
    r.frames(2);
    assert!(r.scripts.running());
    let m: Vec<&str> = r.log();
    assert!(m[0].starts_with("bad.lua:2: attempt to perform arithmetic"), "{m:?}");
    r.stop();
    assert!(!r.scripts.running());
}

/// Endless loops, also hidden in pcall, in a coroutine and in an event, end with an error.
#[test]
fn an_endless_loop_is_stopped() {
    let loops = [
        "while true do end",
        "while true do pcall(function() while true do end end) end",
        "local c = coroutine.wrap(function() while true do end end) c()",
        "event.on_bus_exec(function() while true do end end, 0x1100)",
    ];
    std::thread::scope(|s| {
        for (i, code) in loops.iter().enumerate() {
            s.spawn(move || {
                let mut r = Run::new(&format!("loop{i}"), code);
                r.frames(1);
                assert!(!r.scripts.running(), "{code}");
                assert!(r.log()[0].contains("stopped: more than") || r.log()[0].contains("too long"), "{:?}", r.log());
            });
        }
    });
}

#[test]
fn exit_and_state_events() {
    let mut r = Run::new("exit", r#"
        event.onexit(function() print("bye") end)
        event.onloadstate(function() print("loaded") end)
        event.onframestart(function() print("start") end)
        event.onframeend(function() print("end") end, "e")
        emu.frameadvance()
        assert(event.unregisterbyname("e") and not event.unregisterbyname("e"))
        emu.frameadvance()
    "#);
    r.frames(2);
    r.scripts.event(Kind::LoadState, &mut r.core, &env());
    assert_eq!(r.stop().log(), ["start", "end", "start", "loaded", "bye"]);
}

/// Scripts that only look do not change the game.
#[test]
fn watching_changes_nothing() {
    let mut watched = Run::new("watch", "event.onmemoryread(function() end) event.onmemorywrite(function() end) event.onmemoryexecuteany(function() end)");
    watched.frames(3);
    assert!(watched.scripts.running());
    let mut alone = VBearCore::new(48_000);
    alone.load(&rom()).unwrap();
    for _ in 0..3 {
        alone.run_frame(&[0, 0]);
    }
    assert!(watched.core.save_state() == alone.save_state());
}
