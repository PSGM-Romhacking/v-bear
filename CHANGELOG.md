# Changelog

All notable changes to V-Bear.

## [Unreleased]

- **libretro: a game chosen inside a .zip or .7z did not load in RetroArch.** The core told RetroArch it took
  only `.can`/`.bin`, while `v_bear_libretro.info` lists `.zip`/`.7z` too; so RetroArch opened the archive and
  passed `game.zip#member.bin`, a path the core could not read. The core now lists `zip|7z` (a test keeps it
  equal to the info file) and reads the whole archive when given such a path. Checked in RetroArch 1.22.2:
  .zip, .7z, a member of each, Super Dragon Force's two-file .zip and a loose .bin all load.
- **libretro: `display_version = "Git"` in `v_bear_libretro.info`**, as in libretro-super, where it said 0.5.1.
  The Buildbot builds `main`, and the core already reports its version (from `Cargo.toml`) to RetroArch, so the
  info file no longer goes stale at each release.

## [0.5.3] - 2026-12-12

- **The window did not open, and memory went past 1.5 GB, when started from Downloads (Windows, issue #1).** With no
  ROM folder chosen yet, the library listed the folder the program was started from and, to identify each
  `.zip`/`.7z`/`.bin`, unpacked every file of it on the interface's thread before the first frame. Now:
  - the library lists only a folder the user chose (in the library, Emulation › Folders, as an argument, or the
    folder of a game opened); until then it asks for one;
  - the files are read in the background (`crates/frontend/src/idents.rs`); a game shows its file name until it
    is identified;
  - files over 64 MiB (by the archive's directory, before unpacking) are not read to be identified.
  Measured with an 800 MB `.zip` in the folder: peak memory went from 1.73 GB to 140 MB, and the window opens at once.
- **"No cover" for every game.** thumbnails.libretro.com answers 404 for every image (seen on 2026-12-12, for every
  system), and each 404 left a permanent `.none` marker, so the covers would not come back even after the server
  did. Now the libretro-thumbnails repository on GitHub (where the server's files come from) is the second source,
  and a missing image is tried again after 7 days (`.missing` marker; the old `.none` ones are ignored).
- **Reference simulation (`reference/`):** the `Makefile` now downloads the MiSTer core by itself, at the recorded
  commit (`59ba275`), into `reference/mister/` (outside git), instead of expecting a local copy elsewhere.

## [0.5.2] - 2026-11-03

- **Magical Pool: the cue vanished in the shot-power menu.** A sprite's horizontal position wraps at 512 (MAME
  has the same rule, noting this game); V-Bear dropped the pixels past that edge, so a cue pulled back beyond
  -128 disappeared instead of showing its far end at the left of the screen. Checked against the 12 games with a
  4,000-frame random-input script: no other frame changed.
- **Journey to the Laugh: the hero vanished while hit (seen on Windows).** The game hides the hero every other
  frame to flicker it. When the window could not keep up and emulated two or three frames before showing one,
  only the last was shown, which could always be the hidden one. Those frames are now averaged, so the hero
  shows half-transparent instead of disappearing.
- **Sango Fighter: the horizon was cut and wobbled.** The game copies 4,096 words of graphics to VRAM at the start of
  every frame and programs a raster interrupt for line 42 to change the scroll of the layers. V-Bear held the CPU
  8 cycles per word on that copy (about 48 lines), so the interrupt ran 11 to 14 lines late and the top of the
  trees was drawn with the wrong scroll. A copy into the UM6618's own VRAM costs one four-clock bus cycle per
  word (the read; the chip writes on its own bus), as in the MiSTer's `um6619_dma.sv`, so the interrupt now runs
  at its line. Against the MiSTer simulation at frame 300 nothing got worse in the 12 games (Sango Fighter is now
  aligned and its RAM difference fell from 52 to 25 bytes). Debug switches: `V_BEAR_DEBUG=sdma` (sprite DMA with its
  line) and `sprscale` (scaled sprites).
- **Super Dragon Force: the menus showed every frame at once.** The frames are drawn by the ROZ layer, and the game
  hides the ones it does not use with a per-line source-row table. V-Bear read that table only when tile-mode
  bit 14 was set, but the game sets bit 15 alone (`0x8500`), so the table was ignored. Bit 15 now turns it on by
  itself; bit 14 still adds the X tables. The shop menu shows one clean bar; against the MiSTer simulation at frame
  300 no picture changed in the 12 games.
- Windowless mode: `V_BEAR_STATE=<file>` starts from a save state written by the interface, to reproduce a bug
  from the exact moment it was saved; `V_BEAR_VRAMN=<n>` makes `V_BEAR_VRAM` print n words.

## [0.5.1] - 2026-11-01

- **RetroArch core, save states of a fixed size.** libretro requires the size reported by `retro_serialize_size`
  to never grow while a game is loaded (RetroArch sizes its rewind buffer from the first answer). The state
  varied by about 150 bytes (the CPU is saved as text), so a state could be refused after the size was
  read. The core now always reports 272 KiB and pads the state with zeros (the largest state measured, over the 12
  games and 4,000 frames each, is 267,322 bytes).
- **RetroArch core, rewind.** The info file said `savestate_features = "basic"`, and RetroArch then refuses
  to rewind ("Rewind unavailable because this core lacks serialized save state support"). It now says
  `"serialized"`. Reproduced and checked with RetroArch 1.22.2: the rewind buffer is created.
- **RetroArch core info file:** license in libretro's format (`GPLv3`), `needs_fullpath`, a description,
  and the CRC32 of each BIOS file.
- **CI file for libretro's buildbot** (`.gitlab-ci.yml`): Linux x64 and Windows x64 builds of the core.

## [0.5.0] - 2026-10-31

First release.

- Emulates the 12 released games of the Funtech Super A'Can (68000, 65C02, UM6618/UM6619), with sound.
- Graphical interface: game library with box art and info sheets, controls, save states, rewind,
  GIF and MP4 recording, debugger, cheats; English, Portuguese and Spanish.
- Battery saves; games in several files (Super Dragon Force) can be joined into one `.can`
  (Tools › Join game parts…, or `v-bear --join`).
- RetroArch core, with the BIOS in `system/supracan/`, loose or inside a `.zip` or `.7z`.
- Packages for Linux (AppImage), Windows and FreeBSD.
- Picture identical to the simulated MiSTer core in 10 of 12 games, with no button pressed; not
  compared with a real console ([accuracy](docs/accuracy.md)).
