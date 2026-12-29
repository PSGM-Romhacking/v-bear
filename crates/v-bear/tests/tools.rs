//! The command-line tools, run as a program on a game made here: needs no ROM or BIOS.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A copy from ROM to VRAM in a routine at $1100, called forever.
fn game(name: &str) -> (PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tools").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let mut rom = vec![0u8; 0x1_0000];
    let mut put = |at: usize, words: &[u16]| {
        for (i, w) in words.iter().enumerate() {
            rom[at + i * 2..at + i * 2 + 2].copy_from_slice(&w.to_be_bytes());
        }
    };
    put(0, &[0x00FF, 0xFFFE, 0x0000, 0x1000]);
    put(0x1000, &[0x4EB9, 0x0000, 0x1100, 0x60F8]); // JSR $1100; BRA $1000
    put(0x1100, &[0x33F9, 0x0000, 0x2000, 0x00F4, 0x0060, 0x4E75]); // MOVE.W $2000,$F40060; RTS
    put(0x2000, &[0x4142]);
    let path = dir.join("game.bin");
    std::fs::write(&path, rom).unwrap();
    (dir, path)
}

/// (standard output, error output, success). `bios` points to nothing the machine may have.
fn run(dir: &Path, game: &Path, args: &[&str]) -> (String, String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_v-bear")).current_dir(dir).arg(game).args(args).output().unwrap();
    (String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap(), out.status.success())
}

#[test]
fn disassembles_spans() {
    let (dir, game) = game("disasm");
    let (out, err, ok) = run(&dir, &game, &["--disasm", "1000-1007", "--disasm", "$1100:2"]);
    assert!(ok, "{err}");
    let lines: Vec<Vec<&str>> = out.lines().map(|l| l.split("  ").filter(|p| !p.trim().is_empty()).map(str::trim).collect()).collect();
    assert_eq!(
        lines,
        [
            ["001000", "4EB9 0000 1100", "jsr $001100"],
            ["001006", "60F8", "bra.s $001000"],
            ["001100", "33F9 0000 2000 00F4 0060", "move.w $002000,$F40060"],
            ["00110A", "4E75", "rts"],
        ]
    );
}

#[test]
fn dumps_memories_and_tells_who_wrote() {
    let (dir, game) = game("dump");
    let (out, err, ok) = run(&dir, &game, &["--frames", "3", "--dump", "vram:60:4", "--dump", "rom:2000-2001=x.bin", "--item", "tiles 4bpp:3"]);
    assert!(ok, "{err}");
    assert!(out.starts_with("000060  4142 0000"), "{out}");
    assert_eq!(std::fs::read(dir.join("x.bin")).unwrap(), b"AB");
    for line in ["Written by: $001100", "Routine: $001100", "Read from: $002000"] {
        assert!(out.contains(line), "{line} in {out}");
    }
}

#[test]
fn exports_the_views() {
    let (dir, game) = game("views");
    let (out, err, ok) = run(&dir, &game, &["--frames", "2", "--view", "all", "--output", "v", "--shot", "s.png"]);
    assert!(ok, "{err}");
    assert!(out.contains("[Routine]\n  Address: $001100"), "{out}");
    for f in ["v/screen.png", "v/tiles-4bpp.png", "v/palette.png", "s.png"] {
        assert!(image::open(dir.join(f)).is_ok(), "{f}");
    }
}

#[test]
fn runs_scripts() {
    let (dir, game) = game("lua");
    std::fs::write(
        dir.join("a.lua"),
        r#"
        local i = emu.disassemble(0x1100)
        print(i.disasm, i.length)
        emu.frameadvance()
        event.on_bus_write_range(function(a, v) print(string.format("%X=%X", a, v)); event.unregisterbyname("w") end, 0xF40060, 0xF40061, "w")
        for _ = 1, 3 do emu.frameadvance() end
        savestate.saveslot(1) emu.frameadvance() savestate.loadslot(1)
        local f = io.open("n.txt", "w") f:write(emu.framecount()) f:close()
        client.screenshot()
    "#,
    )
    .unwrap();
    let (out, err, ok) = run(&dir, &game, &["--lua", "a.lua"]);
    assert!(ok, "{out}{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines, ["a.lua started", "move.w $002000,$F40060\t10", "F40060=4142", "a.lua ended"]);
    assert!(dir.join("output/n.txt").exists());
    assert!(std::fs::read_dir(dir.join("output")).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("screenshot-")));
}

#[test]
fn errors_are_told() {
    let (dir, game) = game("errors");
    std::fs::write(dir.join("bad.lua"), "local x = nil + 1").unwrap();
    for (args, message) in [
        (&["--lua", "bad.lua"][..], "bad.lua:1:"),
        (&["--lua", "none.lua"], "none.lua"),
        (&["--dump", "ram"], "choose one of Main RAM"),
        (&["--dump", "vram:1FFFF:2"], "has 20000 bytes"),
        (&["--disasm", "xyz"], "not an address"),
        (&["--item", "screen:999,0"], "320 × 240"),
        (&["--disasm"], "missing value"),
        (&["--regs", "--input", "5:jump"], "not a button press"),
    ] {
        let (out, err, ok) = run(&dir, &game, args);
        assert!(!ok && (out + &err).contains(message), "{args:?}: {err}");
    }
}
