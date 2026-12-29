# Lua scripts

**Language:** English · [Português](lua.pt-BR.md) · [Español](lua.es.md)

**Tools › Lua scripts…** runs Lua 5.4 scripts over the game: they read and change every memory, hear when the
game reads, writes or runs an address, draw over the picture and press buttons. They are meant for studying and
translating games. The functions have the names of [BizHawk](https://github.com/TASEmulators/BizHawk)'s Lua console;
only the ones useful here exist. In the app only, also
[from the command line](tools.md): the libretro core does not run scripts.

Put the `.lua` files in the scripts folder (**Emulation › Folders…**), or open one from anywhere. Examples to copy:

- [rom-readers.lua](lua/rom-readers.lua): lists which instructions read which blocks of the ROM: finds the code that
  loads the text, the font and the pictures;
- [dump-memory.lua](lua/dump-memory.lua): saves the VRAM, the palette, the video registers and the RAM to files;
- [sprites.lua](lua/sprites.lua): draws the number of each sprite over it.

```lua
-- which code writes to the palette?
event.on_bus_write_range(function(addr, val, flags)
  print(string.format("%06X = %04X by %06X", addr, val, emu.getregister("M68K PC")))
end, 0xF00200, 0xF003FF)
```

## How a script runs

- It runs up to `emu.frameadvance()` and goes on after the next frame. What it drew is erased at that moment, so a
  script that draws needs a loop. `emu.yield()` waits without needing a frame: it also goes on with the game paused.
- When its main part ends, it stays alive while it has events.
- An error stops the script and shows the line. So does running for more than 5 seconds in one frame.
- Opening another game stops all of them.
- For safety there is no access to programs, to the network or to your files: `io.open` takes only a file name, and
  the file is in the `output` folder, inside the scripts folder.

## Memories

`Main RAM` (the default), `VRAM`, `Palette`, `Video Registers`, `ROM`, `Sound RAM`, `SRAM` and `System Bus` (the
68000's addresses, read-only; ports read as 0). Writing to `ROM` changes only the copy in memory, until the game is
opened again: a quick way to try a translated text.

## Memory events

The function gets `(addr, val, flags)`. Differences from BizHawk:

- A read or a write is told when the instruction ends, and an execution right before it. In all of them
  `emu.getregister("M68K PC")` is the instruction responsible; the other registers are already the ones after a read
  or a write.
- What the function returns is ignored: to change a value, write it.
- `addr` is the first byte of the access: in a longword it may be up to 3 bytes before the address asked for.
- A DMA is told too: `flags & 0x100` is 0 (by the CPU, `0x100`). Size: `flags >> 16` is 1, 2 or 3 (byte, word,
  longword). The sound CPU's accesses are not told.
- The work RAM is always given as `$FC0000-$FCFFFF`, also when the game uses its other copies.
- Not in BizHawk: `event.on_bus_read_range(f, first, last, name)`, and the same with `write` and `exec`.

Registers: `M68K PC`, `M68K SR`, `M68K D0`-`D7`, `M68K A0`-`A7`; only D and A can be changed.

## Who wrote it

Not in BizHawk: `debugger.record()` starts the debugger's record, and `debugger.item(view, n)` gives what a click in
the debugger shows. In `"Screen"`, `n` is `y * 320 + x`; in `"Tiles 4bpp"`, the tile.

## Functions

| | |
|---|---|
| `memory.` | `read_u8`, `read_s8`, `read_u16_be`, `read_s16_le`… (8 to 32 bits, `_be`/`_le`) and `write_…`, `readbyte`, `writebyte`, `readfloat`, `writefloat`, `readbyterange`, `writebyterange`, `read_bytes_as_array`, `read_bytes_as_dict`, `read_bytes_as_binary_string` and `write_bytes_as_…`, `usememorydomain`, `getcurrentmemorydomain`, `getcurrentmemorydomainsize`, `getmemorydomainlist`, `getmemorydomainsize` |
| `mainmemory.` | the same reads and writes, always in the main RAM |
| `event.` | `on_bus_read`, `on_bus_write`, `on_bus_exec`, `on_bus_exec_any` (also as `onmemoryread`, `onmemorywrite`, `onmemoryexecute`, `onmemoryexecuteany`), `onframestart`, `onframeend`, `onloadstate`, `onsavestate`, `onexit`, `unregisterbyid`, `unregisterbyname`, `availableScopes` |
| `emu.` | `frameadvance`, `yield`, `framecount`, `getregister`, `getregisters`, `setregister`, `disassemble`, `getsystemid` |
| `gui.` | `text`, `drawText`, `drawString`, `pixelText`, `drawBox`, `drawRectangle`, `drawLine`, `drawPixel`, `clearGraphics`, `cleartext`, `addmessage` |
| `joypad.` | `get`, `getimmediate`, `set` |
| `savestate.` | `saveslot`, `loadslot` (1 to 9) |
| `memorysavestate.` | `savecorestate`, `loadcorestate`, `removestate`, `clearstatesfrommemory` |
| `client.` | `pause`, `unpause`, `togglepause`, `ispaused`, `screenshot`, `reboot_core`, `bufferwidth`, `bufferheight` |
| `console.` | `log`, `writeline`, `write`, `clear`; and `print` |
| `bit.` | `band`, `bor`, `bxor`, `bnot`, `lshift`, `rshift`, `arshift`, `rol`, `ror`, `check`, `set`, `clear`, `byteswap_16`, `byteswap_32` |
| `gameinfo.` | `getromname` |
| `io.` | `open` (modes `r`, `w`, `a`), `lines` |

Names and event flags checked in BizHawk's source ([EventsLuaLibrary.cs, IMemoryCallbackSystem.cs](https://github.com/TASEmulators/BizHawk/tree/b477505714cbfb0656f2022e3c904c007dbe2ab1/src), 2026-12-28).
