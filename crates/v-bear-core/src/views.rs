//! What the debugger shows of the UM6618: the VRAM as tiles, the palette and the video
//! registers, as they are between frames (a game may change them in the middle of one).

use emu_api::{DebugGroup, DebugValue, DebugView};

use crate::render::{Dot, map_size, probe, sext, tilemap_region};
use crate::trace::{By, Origin, Trace};
use crate::video::{HEIGHT, VRAM_SIZE, Video, WIDTH, xbgr555};

/// Tiles per row of the sheets.
const COLS: usize = 64;
/// VRAM as the 68000 sees it.
const VRAM_ADDRESS: u32 = 0xF4_0000;

/// Routines listed at most: those that write the most.
const ROUTINES_MAX: usize = 60;
const LAYERS: [&str; 6] = ["Layer 0", "Layer 1", "Layer 2", "Layer 3", "ROZ", "Sprite"];

pub fn all(v: &Video, trace: Option<&Trace>) -> Vec<DebugView> {
    let sheet = |title, bpp| {
        let (width, height, pixels) = tiles(v, bpp);
        DebugView::Image { title, width, height, pixels, cell: 8 }
    };
    let mut views = vec![
        DebugView::Image { title: "Screen", width: WIDTH, height: HEIGHT, pixels: v.frame.clone(), cell: 1 },
        sheet("Tiles 4bpp", 4),
        sheet("Tiles 8bpp", 8),
        sheet("Tiles 2bpp", 2),
        DebugView::Image { title: "Palette", width: 16, height: 16, pixels: palette(v).to_vec(), cell: 1 },
        DebugView::Table { title: "Video", groups: registers(v) },
    ];
    if let Some(t) = trace {
        views.push(DebugView::Table { title: "Routines", groups: routines(t) });
    }
    views
}

/// What the debugger shows of an item of an image view: a dot of the screen, a tile, a color.
pub fn item(v: &Video, trace: Option<&Trace>, view: &str, n: usize) -> Vec<DebugGroup> {
    let sheet = |bpp: usize| {
        let len = 8 * bpp;
        let info = DebugGroup { title: "Tile", rows: vec![("Number", text(format!("{n:X}"))), ("Address", address(n * len))] };
        vec![info, origin("Tile data", trace, latest(trace.map(|t| &t.vram[..]), n * len / 2, len / 2))]
    };
    match view {
        "Screen" if n < WIDTH * HEIGHT => screen_dot(v, trace, n % WIDTH, n / WIDTH),
        "Tiles 2bpp" if n < VRAM_SIZE / 16 => sheet(2),
        "Tiles 4bpp" if n < VRAM_SIZE / 32 => sheet(4),
        "Tiles 8bpp" if n < VRAM_SIZE / 64 => sheet(8),
        "Palette" if n < 256 => {
            let c = v.regs[256 + n];
            let info = DebugGroup {
                title: "Color",
                rows: vec![("Number", text(format!("{n:02X}"))), ("Address", text(format!("${:06X}", 0xF0_0200 + n * 2))), ("Value", DebugValue::Color(xbgr555(c), format!("{c:04X}")))],
            };
            vec![info, origin("Written", trace, latest(trace.map(|t| &t.regs[..]), 256 + n, 1))]
        }
        _ => Vec::new(),
    }
}

/// Everything at a dot of the screen, what is shown there first. The registers are the ones at the
/// end of the frame.
fn screen_dot(v: &Video, trace: Option<&Trace>, x: usize, y: usize) -> Vec<DebugGroup> {
    let width = if v.reg(0x08) & 0x0100 != 0 { 320 } else { 256 };
    let (mut dots, shown) = probe(v, x * width / WIDTH, y, width);
    dots.sort_by_key(|d| (d.index != shown, std::cmp::Reverse(d.layer)));
    dots.iter().flat_map(|d| dot(v, trace, d, d.index == shown)).collect()
}

fn dot(v: &Video, trace: Option<&Trace>, d: &Dot, shown: bool) -> Vec<DebugGroup> {
    let vram = trace.map(|t| &t.vram[..]);
    let sprite = d.layer == 5;
    let mut rows = vec![("Shown", DebugValue::Flag(shown))];
    if sprite {
        rows.push(("Number", text(d.sprite)));
    }
    rows.push(("Color", DebugValue::Color(xbgr555(v.regs[256 + d.index as usize]), format!("{:02X}", d.index))));
    rows.push(("Tile", address(d.tile)));
    if let Some(e) = d.entry {
        rows.push(("Map entry", address(e)));
    }
    let table = (v.reg(0x20) as usize & 0x7FFF) * 4 + d.sprite * 8;
    if sprite {
        rows.push(("Table", address(table)));
    }
    let mut groups = vec![
        DebugGroup { title: LAYERS[d.layer], rows },
        origin("Tile data", trace, latest(vram, d.tile / 2, d.len.div_ceil(2))),
    ];
    if sprite {
        groups.push(origin("Sprite table", trace, latest(vram, table / 2, 4)));
    } else if let Some(e) = d.entry {
        groups.push(origin("Map entry", trace, latest(vram, e / 2, 1)));
    }
    groups
}

/// The last write among `len` words from `first`.
fn latest(origins: Option<&[Origin]>, first: usize, len: usize) -> Origin {
    let words = origins.unwrap_or_default().iter().cycle().skip(first).take(len);
    words.filter(|o| o.by != By::Unknown).max_by_key(|o| o.frame).copied().unwrap_or_default()
}

fn address(vram: usize) -> DebugValue {
    text(format!("${:06X}", VRAM_ADDRESS as usize + (vram & (VRAM_SIZE - 1))))
}

fn origin(title: &'static str, trace: Option<&Trace>, o: Origin) -> DebugGroup {
    let data = |a: u32| text(format!("${a:06X}"));
    let how = match o.by {
        By::Unknown => return DebugGroup { title, rows: vec![("Written since the debugger was opened", DebugValue::Flag(false))] },
        By::Cpu => "CPU",
        By::HostDma => "DMA",
        By::SpriteDma => "Sprite DMA",
    };
    let mut rows = vec![("Written by", DebugValue::Code(o.pc))];
    rows.extend(o.routine.map(|a| ("Routine", DebugValue::Code(a))));
    rows.extend(o.read.map(|a| ("Read from", data(a))));
    rows.extend(o.ram_pc.map(|a| ("RAM written by", DebugValue::Code(a))));
    rows.extend(o.rom.map(|a| ("Last ROM read", data(a))));
    rows.push(("Using", text(how)));
    rows.push(("Frames ago", text(trace.map_or(0, |t| t.frame.saturating_sub(o.frame)))));
    DebugGroup { title, rows }
}

/// The routines that write to the video, the sound or the battery RAM, by address: what each does.
fn routines(t: &Trace) -> Vec<DebugGroup> {
    let mut list: Vec<_> = t.routines.iter().filter(|(_, r)| r.writes.total() > 0).collect();
    list.sort_by_key(|(a, r)| (std::cmp::Reverse(r.writes.total()), **a));
    list.truncate(ROUTINES_MAX);
    list.sort_by_key(|(a, _)| **a);
    let group = |(a, r): (&u32, &crate::trace::Routine)| {
        let mut rows = vec![("Address", DebugValue::Code(*a)), ("Calls", text(r.calls))];
        rows.push(("Called from", r.caller.map_or_else(|| text("IRQ"), DebugValue::Code)));
        let w = r.writes;
        for (name, n) in [("VRAM", w.vram), ("Sprites", w.sprites), ("Palette", w.palette), ("Registers", w.registers), ("Sound", w.sound), ("Battery RAM", w.sram)] {
            if n > 0 {
                rows.push((name, text(n)));
            }
        }
        DebugGroup { title: "Routine", rows }
    };
    list.into_iter().map(group).collect()
}

fn palette(v: &Video) -> [u32; 256] {
    std::array::from_fn(|i| xbgr555(v.regs[256 + i]))
}

/// The whole VRAM read as 8×8 tiles of `bpp` bits, `COLS` per row: (width, height, pixels). The
/// VRAM does not say which palette row a tile uses (the maps and sprites do), so 2 and 4bpp come
/// in shades of gray, the transparent pen 0 in black; 8bpp uses the whole palette, in color.
fn tiles(v: &Video, bpp: usize) -> (usize, usize, Vec<u32>) {
    let tile_bytes = 8 * bpp;
    let (width, height) = (COLS * 8, VRAM_SIZE / tile_bytes / COLS * 8);
    let pens = 1usize << bpp;
    let colors: [u32; 256] = if bpp == 8 { palette(v) } else { std::array::from_fn(|i| (i % pens * 255 / (pens - 1)) as u32 * 0x01_0101) };
    let per_byte = 8 / bpp;
    let mut pixels = vec![0; width * height];
    for (i, &byte) in v.vram.iter().enumerate() {
        let (tile, at) = (i / tile_bytes, i % tile_bytes);
        let x = tile % COLS * 8 + at % bpp * per_byte;
        let y = tile / COLS * 8 + at / bpp;
        for p in 0..per_byte {
            // the leftmost pixel is in the high bits
            let pen = byte as usize >> (8 - bpp * (p + 1)) & (pens - 1);
            pixels[y * width + x + p] = colors[pen];
        }
    }
    (width, height, pixels)
}

/// A table pointer register (in units of 4 bytes) as a 68000 address.
fn pointer(reg: u16) -> DebugValue {
    DebugValue::Text(format!("${:06X}", VRAM_ADDRESS + ((reg as u32 & 0x7FFF) << 2)))
}

fn text(t: impl ToString) -> DebugValue {
    DebugValue::Text(t.to_string())
}

fn registers(v: &Video) -> Vec<DebugGroup> {
    let flags = v.reg(0x08);
    let mut groups = vec![
        DebugGroup {
            title: "Screen",
            rows: vec![
                ("Width", text(if flags & 0x0100 != 0 { 320 } else { 256 })),
                ("Height", text(if flags & 0x0200 != 0 { 224 } else { 240 })),
                ("Window 0", DebugValue::Flag(flags & 0x02 != 0)),
                ("Window 1", DebugValue::Flag(flags & 0x01 != 0 && v.reg(0x1D8) != 0)),
            ],
        },
        DebugGroup {
            title: "Sprites",
            rows: vec![
                ("Enabled", DebugValue::Flag(flags & 0x08 != 0)),
                ("Count", text((v.reg(0x22) as u32 & 0x7FFF) + 1)),
                ("Table", pointer(v.reg(0x20))),
                ("Depth", text(if v.reg(0x26) & 1 != 0 { "8bpp" } else { "4bpp" })),
            ],
        },
    ];
    for (g, title) in ["Layer 0", "Layer 1", "Layer 2", "Layer 3"].into_iter().enumerate() {
        let r = |o: u32| v.reg(0x100 + 0x20 * g as u32 + o);
        groups.push(DebugGroup {
            title,
            rows: vec![
                ("Enabled", DebugValue::Flag(flags & (0x80 >> g) != 0)),
                ("Depth", text(["8bpp", "4bpp", "2bpp"][tilemap_region(v, g)])),
                ("Tiles from", {
                    // the bank is 16 KiB of VRAM, whatever the depth
                    text(format!("${:06X}", VRAM_ADDRESS + (r(0xA) as u32 >> 12 & 7) * 0x4000))
                }),
                ("Map", pointer(r(0x8))),
                ("Map size", text(size(r(0)))),
                ("Scroll", text(format!("{}, {}", sext(r(0x4) as u32, 11), sext(r(0x6) as u32, 12)))),
                ("Priority", text(r(0) >> 13)),
                ("Additive", DebugValue::Flag(r(0) & 0x40 != 0)),
                ("Wrap", DebugValue::Flag(r(0) & 0x20 != 0)),
            ],
        });
    }
    let r = |o: u32| v.reg(0x180 + o);
    let origin = |hi: u32, lo: u32| sext((r(hi) as u32 & 0xFF) << 16 | r(lo) as u32, 24) as f32 / 256.0;
    let coef = |o: u32| text(format!("{:.3}", r(o) as i16 as f32 / 256.0));
    groups.push(DebugGroup {
        title: "ROZ",
        rows: vec![
            ("Enabled", DebugValue::Flag(flags & 0x04 != 0)),
            ("Depth", text(["1bpp", "2bpp", "4bpp", "8bpp"][r(0) as usize & 3])),
            ("Map", pointer(r(0x14))),
            ("Map size", text(size(r(0)))),
            ("Scroll", text(format!("{:.1}, {:.1}", origin(0x4, 0x6), origin(0x8, 0xA)))),
            ("A", coef(0xC)),
            ("B", coef(0xE)),
            ("C", coef(0x10)),
            ("D", coef(0x12)),
            ("Priority", text(r(0) >> 13)),
            ("Additive", DebugValue::Flag(r(0) & 0x40 != 0)),
            ("Wrap", DebugValue::Flag(r(0) & 0x20 != 0)),
        ],
    });
    groups
}

/// "64 × 32": a map's size in tiles, from its flags register.
fn size(flags: u16) -> String {
    let (w, h) = map_size(flags >> 8);
    format!("{} × {}", 1 << w, 1 << h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixel at (x, y) of a tile in a sheet.
    fn at((width, _, pixels): &(usize, usize, Vec<u32>), tile: usize, x: usize, y: usize) -> u32 {
        pixels[(tile / COLS * 8 + y) * width + tile % COLS * 8 + x]
    }

    #[test]
    fn sheets_cover_the_vram_and_find_each_pixel() {
        for (bpp, size) in [(2, (512, 1024)), (4, (512, 512)), (8, (512, 256))] {
            let mut v = Video::new();
            // tile 65 (second row, second column), pixel (5, 3) with the last pen, alone
            let bit = 5 * bpp;
            v.vram[65 * 8 * bpp + 3 * bpp + bit / 8] = (0xFFu16 << (8 - bpp)) as u8 >> (bit % 8);
            v.regs[256 + 255] = 0x7FFF;
            let s = tiles(&v, bpp);
            assert_eq!((s.0, s.1), size, "{bpp}bpp");
            assert_eq!(at(&s, 65, 5, 3), 0xFF_FFFF, "{bpp}bpp");
            assert_eq!(s.2.iter().filter(|&&p| p != 0).count(), 1, "{bpp}bpp: only that pixel");
        }
    }

    /// The sheet against the renderer: a layer showing tiles 0-1023 in order draws the same
    /// pixels that the sheet has for them.
    #[test]
    fn sheet_matches_the_renderer() {
        let mut v = Video::new();
        for (i, b) in v.vram[..0x8000].iter_mut().enumerate() {
            *b = ((i * 37) >> 3) as u8;
        }
        for i in 0..1024u32 {
            v.write_vram(0x1_0000 + i * 2, i as u16); // map: tile i, palette row 0
        }
        for (reg, value) in [(0x08, 0x0080), (0x1F0, 1), (0x100, 0x0420), (0x108, 0x4000)] {
            v.write_reg(reg, value); // layer 0 on, 4bpp, 32 × 32 with wrap, map at $10000
        }
        for pen in 0..16u32 {
            // the sheet's shades, as close as 5 bits per channel get
            v.write_reg(0x200 + pen * 2, (pen * 31 / 15 * 0x421) as u16);
        }
        let sheet = tiles(&v, 4);
        for y in 0..240 {
            v.render_line(y);
            for x in 0..256 {
                let shown = v.frame[y * 320 + (x * 320usize).div_ceil(256)];
                let tile = y / 8 * 32 + x / 8;
                let gray = at(&sheet, tile, x % 8, y % 8) & 0xFF;
                assert!((shown & 0xFF).abs_diff(gray) <= 8, "({x}, {y}): {shown:06X} against {gray:02X}");
            }
        }
    }

    /// No game state makes the views panic: registers and VRAM full of noise.
    #[test]
    fn any_register_value_is_shown() {
        let mut v = Video::new();
        for n in 0..=16 {
            v.regs.fill(if n == 16 { 0xFFFF } else { 1 << n });
            v.vram.fill(n as u8 * 15);
            assert_eq!(all(&v, None).len(), 6);
            for view in ["Screen", "Tiles 2bpp", "Tiles 4bpp", "Tiles 8bpp", "Palette"] {
                for i in (0..100_000).step_by(997) {
                    item(&v, None, view, i);
                }
            }
        }
    }
}
