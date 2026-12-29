//! The debugger's "who wrote this?", with programs made here: needs no ROM or BIOS.

use emu_api::{Core, DebugValue};
use v_bear_core::VBearCore;

/// Runs a program: a call at $1000 to a routine at $1100, which ends with the words given.
fn run(routine: &[u16]) -> VBearCore {
    let mut rom = vec![0u8; 0x1_0000];
    let mut put = |at: usize, words: &[u16]| {
        for (i, w) in words.iter().enumerate() {
            rom[at + i * 2..at + i * 2 + 2].copy_from_slice(&w.to_be_bytes());
        }
    };
    put(0, &[0x00FF, 0xFFFE, 0x0000, 0x1000]);
    put(0x1000, &[0x4EB9, 0x0000, 0x1100, 0x60FE]); // JSR $1100 / BRA to itself
    put(0x1100, routine);
    put(0x2000, &[0x1234, 0x5678]);
    let mut c = VBearCore::new(48_000);
    c.set_debugging(true);
    c.load(&rom).unwrap();
    c.run_frame(&[0, 0]);
    c
}

/// A row of the "Tile data" of 4bpp tile `n`.
fn row(c: &VBearCore, n: usize, name: &str) -> Option<String> {
    let groups = c.debug_item("Tiles 4bpp", n);
    let g = groups.iter().find(|g| g.title == "Tile data").unwrap();
    g.rows.iter().find(|r| r.0 == name).map(|r| match &r.1 {
        DebugValue::Text(t) => t.clone(),
        DebugValue::Flag(f) => f.to_string(),
        DebugValue::Color(_, t) => t.clone(),
        DebugValue::Code(a) => format!("${a:06X}"),
    })
}

fn check(c: &VBearCore, tile: usize, expected: &[(&str, &str)]) {
    for (name, value) in expected {
        assert_eq!(row(c, tile, name).as_deref(), Some(*value), "tile {tile}: {name}");
    }
}

#[test]
fn copies_from_rom_directly_and_through_ram() {
    let c = run(&[
        0x41F9, 0x0000, 0x2000, // $1100 LEA $2000,A0
        0x43F9, 0x00F4, 0x0040, // $1106 LEA $F40040,A1
        0x32D8, //                 $110C MOVE.W (A0)+,(A1)+       ROM to VRAM: tile 2
        0x33D8, 0x00FC, 0x0100, // $110E MOVE.W (A0)+,$FC0100     ROM to RAM
        0x33F9, 0x00FC, 0x0100, 0x00F4, 0x0060, // $1114 MOVE.W $FC0100,$F40060   to VRAM: tile 3
        0x4E75, //                 $111E RTS
    ]);
    check(&c, 2, &[("Written by", "$00110C"), ("Routine", "$001100"), ("Read from", "$002000"), ("Last ROM read", "$002000"), ("Using", "CPU")]);
    assert_eq!(row(&c, 2, "RAM written by"), None);
    check(&c, 3, &[("Written by", "$001114"), ("Read from", "$FC0100"), ("RAM written by", "$00110E"), ("Last ROM read", "$002002")]);
    assert_eq!(row(&c, 4, "Written since the debugger was opened").as_deref(), Some("false"));
}

#[test]
fn dma_gives_its_exact_source() {
    let c = run(&[
        0x23FC, 0x0000, 0x2000, 0x00E9, 0x0020, // $1100 MOVE.L #$2000,$E90020     source
        0x23FC, 0x00F4, 0x0040, 0x00E9, 0x0024, // $110A MOVE.L #$F40040,$E90024   destination
        0x33FC, 0x0001, 0x00E9, 0x0028, //         $1114 MOVE.W #1,$E90028         two words
        0x33FC, 0x9800, 0x00E9, 0x002A, //         $111C MOVE.W #$9800,$E9002A     go
        0x4E75,
    ]);
    check(&c, 2, &[("Written by", "$00111C"), ("Routine", "$001100"), ("Last ROM read", "$002002"), ("Using", "DMA")]);
}

/// The routine a write belongs to is the innermost one still running.
#[test]
fn returning_goes_back_to_the_calling_routine() {
    let c = run(&[
        0x6108, //                                 $1100 BSR $110A
        0x33FC, 0x1111, 0x00F4, 0x0040, //         $1102 MOVE.W #$1111,$F40040     tile 2
        0x33FC, 0x2222, 0x00F4, 0x0060, //         $110A MOVE.W #$2222,$F40060     tile 3
        0x4E75,
    ]);
    // $110A runs twice: called, and then by falling into it from $1102
    check(&c, 2, &[("Written by", "$001102"), ("Routine", "$001100")]);
    check(&c, 3, &[("Written by", "$00110A"), ("Routine", "$001100")]);
}

#[test]
fn a_loaded_state_forgets_only_what_it_changes() {
    let mut c = run(&[0x33FC, 0x1111, 0x00F4, 0x0040, 0x4E75]);
    let state = c.save_state();
    c.load_state(&state).unwrap();
    check(&c, 2, &[("Written by", "$001100")]);
    let console = c.console().unwrap();
    console.bus.write16(0xF4_0040, 0x3333, 0xFFFF);
    c.load_state(&state).unwrap();
    assert_eq!(row(&c, 2, "Written by"), None);
}
