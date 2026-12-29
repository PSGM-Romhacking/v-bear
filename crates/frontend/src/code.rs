//! The debugger's Code tab: the main CPU's program disassembled, following the program counter or
//! from a chosen address. A click on a jump goes to where it leads.

use egui::{FontId, Key, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use emu_api::{Instruction, Machine};

use crate::i18n::tr;
use crate::widgets::Look;

/// Longest instruction, in bytes, and words shown of it.
const LONGEST: u32 = 10;
const WORDS: usize = 5;

#[derive(Default)]
pub struct Code {
    /// First line; `None` = follows the program counter.
    top: Option<u32>,
    /// Where the last jumps were followed from.
    back: Vec<u32>,
    /// The line the user asked for.
    mark: Option<u32>,
    entry: String,
    /// Part of a line left over from the mouse wheel.
    wheel: f32,
}

fn at(m: &dyn Machine, address: u32) -> Instruction {
    let i = m.disassemble(address).unwrap_or(Instruction { text: String::new(), length: 2, target: None });
    Instruction { length: i.length.max(1), ..i }
}

/// The address `lines` instructions before: instructions have several sizes, so it looks for a
/// start further back from which decoding reaches `address` exactly.
fn before(m: &dyn Machine, address: u32, lines: usize) -> u32 {
    let mut a = address;
    for _ in 0..lines {
        let previous = (1..=LONGEST * 4 / 2).rev().map(|k| k * 2).filter(|&k| k <= a).find_map(|k| {
            let mut p = a - k;
            loop {
                let next = p + at(m, p).length;
                if next >= a {
                    return (next == a).then_some(p);
                }
                p = next;
            }
        });
        a = previous.unwrap_or(a.saturating_sub(2));
    }
    a
}

fn after(m: &dyn Machine, address: u32, lines: usize) -> u32 {
    (0..lines).fold(address, |a, _| a + at(m, a).length)
}

impl Code {
    /// Shows an address, a few lines from the top.
    pub fn go(&mut self, address: u32) {
        self.back.extend(self.mark);
        self.jump(address);
    }

    fn jump(&mut self, address: u32) {
        self.top = Some(address);
        self.mark = Some(address);
        self.entry = format!("{address:06X}");
    }

    pub fn show(&mut self, ui: &mut egui::Ui, look: &Look, m: &dyn Machine) {
        let p = look.p;
        let pc = m.program_counter();
        let mut copy = false;
        ui.horizontal(|ui| {
            look.hint(ui, &tr("Address"));
            let edit = ui.add(egui::TextEdit::singleline(&mut self.entry).desired_width(70.0).char_limit(8).font(egui::TextStyle::Monospace));
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (ui.button(tr("Go")).clicked() || enter)
                && let Ok(a) = u32::from_str_radix(self.entry.trim().trim_start_matches('$'), 16)
            {
                self.go(a & !1);
            }
            if ui.add_enabled(!self.back.is_empty(), egui::Button::new(tr("Back"))).clicked()
                && let Some(a) = self.back.pop()
            {
                self.jump(a);
            }
            if ui.add_enabled(self.top.is_some(), egui::Button::new(tr("Follow the program"))).clicked() {
                self.top = None;
                self.mark = None;
            }
            copy = ui.button(tr("Copy")).clicked();
        });

        let mono = FontId::monospace(look.f.base);
        let cw = ui.painter().layout_no_wrap("0".into(), mono.clone(), p.text_main).size().x;
        let row_h = (ui.fonts_mut(|f| f.row_height(&mono)) + 6.0).round();
        let registers = m.registers();
        let width = ui.available_width() - 2.0;
        // "D0 00000000", 8 to a row if they fit
        let gap = 8.0;
        let per_row = if width - 24.0 >= 8.0 * 11.0 * cw + 7.0 * gap { 8 } else { 4 };
        let registers_h = registers.len().div_ceil(per_row) as f32 * row_h + 24.0;
        let rows = ((ui.available_height() - registers_h - 16.0) / row_h).floor().max(4.0) as usize;

        let (area, resp) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * row_h), Sense::click());
        if resp.hovered() {
            self.wheel -= ui.input(|i| i.smooth_scroll_delta().y) / row_h;
        }
        let mut move_by = self.wheel.trunc();
        self.wheel -= move_by;
        if ui.memory(|mem| mem.focused().is_none()) {
            let page = rows as f32 - 1.0;
            for (key, n) in [(Key::ArrowUp, -1.0), (Key::ArrowDown, 1.0), (Key::PageUp, -page), (Key::PageDown, page)] {
                if ui.input(|i| i.key_pressed(key)) {
                    move_by += n;
                }
            }
        }
        // following: a few lines before the program counter
        let mut top = self.top.unwrap_or_else(|| before(m, pc, rows / 4));
        if move_by != 0.0 {
            let n = move_by.abs() as usize;
            top = if move_by < 0.0 { before(m, top, n) } else { after(m, top, n) };
            self.top = Some(top);
        }

        let painter = ui.painter().with_clip_rect(area);
        painter.rect(area, 0.0, p.bg_sidebar, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let system_bus = m.domains().iter().position(|d| d.name == "System Bus");
        let mut listing = String::new();
        let mut clicked = None;
        let mut a = top;
        for row in 0..rows {
            let i = at(m, a);
            let line = Rect::from_min_size(area.min + Vec2::new(0.0, row as f32 * row_h), Vec2::new(width, row_h));
            let over = resp.hover_pos().is_some_and(|pos| line.contains(pos));
            if a == pc {
                painter.rect_filled(line, 0.0, p.border_focus);
            } else if over && i.target.is_some() {
                painter.rect_filled(line, 0.0, p.hover_bg);
            } else if self.mark == Some(a) {
                painter.rect_filled(line, 0.0, p.card_bg);
            }
            let words: Vec<String> = (0..i.length as usize / 2)
                .take(WORDS)
                .filter_map(|n| system_bus.map(|d| format!("{:02X}{:02X}", m.peek(d, a as usize + n * 2), m.peek(d, a as usize + n * 2 + 1))))
                .collect();
            let words = words.join(" ");
            let y = line.center().y;
            let put = |column: f32, text: &str, color| {
                painter.text(Pos2::new(line.left() + 12.0 + cw * column, y), egui::Align2::LEFT_CENTER, text, mono.clone(), color);
            };
            put(0.0, if a == pc { ">" } else { "" }, p.text_accent);
            put(2.0, &format!("{a:06X}"), if a == pc { p.text_main } else { p.text_muted });
            put(10.0, &words, if a == pc { p.text_main } else { p.text_muted });
            put(36.0, &i.text, if i.target.is_some() { p.text_accent } else { p.text_main });
            if copy {
                listing += &format!("{a:06X}  {words:24}  {}\n", i.text);
            }
            if over && let Some(t) = i.target {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    clicked = Some((a, t));
                }
            }
            a += i.length;
        }
        if copy {
            ui.ctx().copy_text(listing);
        }
        if let Some((from, to)) = clicked {
            self.mark = Some(from);
            self.go(to);
        }

        egui::Frame::new().fill(p.bg_sidebar).stroke(Stroke::new(1.0, p.border)).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.set_width(width - 24.0);
            egui::Grid::new("code_registers").num_columns(per_row).spacing([gap, 4.0]).min_col_width(0.0).show(ui, |ui| {
                // D and A side by side in two rows, the rest below
                for (n, (name, value)) in registers.iter().skip(2).chain(registers.iter().take(2)).enumerate() {
                    let name = name.rsplit(' ').next().unwrap_or(name);
                    ui.label(RichText::new(format!("{name} {value:08X}")).font(mono.clone()).color(p.text_main));
                    if n % per_row == per_row - 1 {
                        ui.end_row();
                    }
                }
            });
        });
    }
}
