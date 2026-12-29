# Tools on the command line

**Language:** English · [Português](tools.pt-BR.md) · [Español](tools.es.md)

The [debugger](manual.md), the disassembler and the [Lua scripts](lua.md) without a window, for other programs and for
work that is repeated. `v-bear GAME OPTIONS…` runs the game for `--frames` frames as fast as it can, and then shows what
was asked for, in the order asked.

| Option | |
|---|---|
| `--frames N` | frames to run first; without it, none, or as long as there are scripts |
| `--input 600:start,900:a` | presses buttons: frame, button, for 8 frames |
| `--state FILE` | starts from a save state of the interface |
| `--bios PATH` | the BIOS; without it, `bios/` or `supracan.zip` next to the game, here or next to the program |
| `--lua SCRIPT` | runs a script; may be repeated |
| `--output FOLDER` | where scripts and views write; without it, `output` in the current folder |
| `--disasm SPAN` | 68000 code: `4000` (32 lines), `4000-40FF`, `4000:20` (20 lines) or `pc` |
| `--dump MEMORY[:SPAN][=FILE]` | a memory, in hexadecimal or to a file |
| `--view NAME[=FILE.png]` | a tab of the debugger: images go to a `.png`, tables to the terminal; `all` for every one |
| `--item VIEW:X,Y` | what is at a dot, tile or color, and who wrote it; also `VIEW:NUMBER`, in hexadecimal |
| `--regs` | the registers of the 68000 |
| `--shot FILE.png` | the last picture |

```bash
# the decompressor of Super Dragon Force
v-bear sdf.bin --disasm 1650-17C2
# what is at a dot of the screen after 1340 frames, and who wrote it
v-bear sdf.bin --frames 1340 --item screen:140,30 \
  --input 540:start,630:a,720:a,810:start,900:a,990:a,1080:start,1170:a
# the VRAM to a file, 64 bytes of the work RAM in hexadecimal, every view of the debugger
v-bear sdf.bin --frames 1340 --dump vram=vram.bin --dump "main ram:8000:64" --view all
# a script, until it ends
v-bear sdf.bin --lua docs/lua/dump-memory.lua
```

Addresses are in hexadecimal; the number after `:` is in decimal. The memories are the ones of the
[scripts](lua.md#memories). In the names of memories and views, case and spaces do not matter, and a part is enough if
only one has it: `main-ram`, `bus`, `4bpp`.

What was asked for goes to the standard output, and the rest to the error output. The exit code is 0, 1 for an error
(also in a script) or 2 for a wrong option. Save state slots start empty and are not kept; the battery save is not read or
written. On Windows the program has no console of its own: send the output to a file (`> out.txt`).
