//! Save states through `emu_api::Core`, with a program made here: needs no ROM or BIOS.

use emu_api::Core;
use v_bear_core::VBearCore;

/// A cartridge that counts in the first word of the work RAM, forever.
fn core() -> VBearCore {
    let mut rom = vec![0u8; 0x1_0000];
    rom[0..4].copy_from_slice(&0x00FF_FFFEu32.to_be_bytes()); // stack
    rom[4..8].copy_from_slice(&0x0000_1000u32.to_be_bytes()); // start
    // ADDQ.W #1,$FC0000 / BRA back to it
    for (i, w) in [0x5279u16, 0x00FC, 0x0000, 0x60F8].into_iter().enumerate() {
        rom[0x1000 + i * 2..0x1002 + i * 2].copy_from_slice(&w.to_be_bytes());
    }
    let mut c = VBearCore::new(48_000);
    c.load(&rom).unwrap();
    c.run_frame(&[0, 0]);
    c
}

/// libretro frontends keep the addresses (RetroArch's cheats write to the RAM every frame), so
/// they must not change while the game is loaded.
#[test]
fn ram_and_sram_stay_at_the_same_address() {
    let mut c = core();
    let addresses = |c: &mut VBearCore| (c.system_ram_mut().as_mut_ptr(), c.battery_ram_mut().unwrap().as_mut_ptr());
    let before = addresses(&mut c);
    let state = c.save_state();
    let ram = c.system_ram().to_vec();
    assert_ne!(ram[..2], [0, 0], "the program is running");

    c.run_frame(&[0, 0]);
    assert_ne!(c.system_ram(), ram);
    c.load_state(&state).unwrap();
    assert_eq!(addresses(&mut c), before, "after loading a state");
    assert_eq!(c.system_ram(), ram, "the contents are the state's");

    c.reset();
    assert_eq!(addresses(&mut c), before, "after a reset");
    assert!(c.system_ram().iter().all(|&b| b == 0), "a reset clears the RAM");
}

/// A state whose memories have the wrong size is refused, and the game goes on as it was.
#[test]
fn states_with_the_wrong_sizes_are_refused() {
    type Damage = fn(&mut VBearCore);
    let cases: [(&str, Damage); 5] = [
        ("short work RAM", |c| c.console().unwrap().bus.wram.truncate(16)),
        ("long work RAM", |c| c.console().unwrap().bus.wram.push(0)),
        ("short video RAM", |c| c.console().unwrap().bus.video.vram.truncate(16)),
        ("short video registers", |c| c.console().unwrap().bus.video.regs.truncate(4)),
        ("short sound RAM", |c| c.console().unwrap().bus.snd.cpu.memory.ram.truncate(16)),
    ];
    for (name, damage) in cases {
        let mut bad = core();
        damage(&mut bad);
        let bad = bad.save_state();
        let mut c = core();
        let before = c.save_state();
        assert!(c.load_state(&bad).is_err(), "{name}");
        assert_eq!(c.save_state(), before, "{name}: the machine changed");
        c.run_frame(&[0, 0]);
    }
}

/// Truncated states, and states with bytes changed at random, never panic.
#[test]
fn damaged_states_do_not_panic() {
    let good = core().save_state();
    let mut c = core();
    for len in (0..good.len()).step_by(4099) {
        assert!(c.load_state(&good[..len]).is_err(), "cut at {len}");
    }
    let mut seed = 0x1234_5678u64; // xorshift, fixed so a failure repeats
    for n in 0..200 {
        let mut bad = good.clone();
        for _ in 0..4 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let at = seed as usize % bad.len();
            bad[at] = (seed >> 32) as u8;
        }
        println!("case {n}");
        let _ = c.load_state(&bad); // refused or not: it must only not panic
    }
}
