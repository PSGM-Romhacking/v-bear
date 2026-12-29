# Scripts Lua

**Idioma:** [English](lua.md) · [Português](lua.pt-BR.md) · Español

**Herramientas › Scripts Lua…** ejecuta scripts en Lua 5.4 sobre el juego: leen y cambian todas las memorias, reciben un
aviso cuando el juego lee, escribe o ejecuta una dirección, dibujan sobre la imagen y pulsan botones. Sirven para
estudiar y traducir juegos. Las funciones tienen los nombres de la consola Lua de
[BizHawk](https://github.com/TASEmulators/BizHawk); solo existen las útiles aquí. Solo en la aplicación, también
[por la línea de comandos](tools.es.md): el core libretro no ejecuta scripts.

Pon los archivos `.lua` en la carpeta de scripts (**Emulación › Carpetas…**) o abre uno de cualquier lugar. Ejemplos para
copiar:

- [rom-readers.lua](lua/rom-readers.lua): lista qué instrucciones leen qué bloques de la ROM: encuentra el código que
  carga el texto, la fuente y las imágenes;
- [dump-memory.lua](lua/dump-memory.lua): guarda la VRAM, la paleta, los registros de video y la RAM en archivos;
- [sprites.lua](lua/sprites.lua): dibuja el número de cada sprite sobre él.

```lua
-- ¿qué código escribe en la paleta?
event.on_bus_write_range(function(addr, val, flags)
  print(string.format("%06X = %04X por %06X", addr, val, emu.getregister("M68K PC")))
end, 0xF00200, 0xF003FF)
```

## Cómo se ejecuta un script

- Se ejecuta hasta `emu.frameadvance()` y sigue después del próximo cuadro. Lo que dibujó se borra en ese momento, así
  que un script que dibuja necesita un bucle. `emu.yield()` espera sin necesitar un cuadro: también sigue con el juego en
  pausa.
- Cuando su parte principal termina, sigue activo mientras tenga eventos.
- Un error detiene el script y muestra la línea. También ejecutarse más de 5 segundos en un cuadro.
- Abrir otro juego los detiene todos.
- Por seguridad, no hay acceso a programas, a la red ni a tus archivos: `io.open` acepta solo un nombre de archivo, que
  queda en la carpeta `output`, dentro de la carpeta de scripts.

## Memorias

`Main RAM` (la predeterminada), `VRAM`, `Palette`, `Video Registers`, `ROM`, `Sound RAM`, `SRAM` y `System Bus` (las
direcciones del 68000, solo lectura; los puertos dan 0). Escribir en `ROM` cambia solo la copia en memoria, hasta abrir
de nuevo el juego: una forma rápida de probar un texto traducido.

## Eventos de memoria

La función recibe `(addr, val, flags)`. Diferencias con BizHawk:

- Una lectura o escritura se avisa cuando la instrucción termina, y una ejecución justo antes. En todas,
  `emu.getregister("M68K PC")` es la instrucción responsable; en una lectura o escritura, los demás registros ya son
  los de después.
- Lo que devuelve la función se ignora: para cambiar un valor, escríbelo.
- `addr` es el primer byte del acceso: en un longword puede estar hasta 3 bytes antes de la dirección pedida.
- Un DMA también se avisa: `flags & 0x100` es 0 (por la CPU, `0x100`). Tamaño: `flags >> 16` es 1, 2 o 3 (byte, word,
  longword). Los accesos de la CPU de sonido no se avisan.
- La RAM de trabajo viene siempre como `$FC0000-$FCFFFF`, aunque el juego use las otras copias.
- No existe en BizHawk: `event.on_bus_read_range(f, primera, última, nombre)`, y lo mismo con `write` y `exec`.

Registros: `M68K PC`, `M68K SR`, `M68K D0`-`D7`, `M68K A0`-`A7`; solo se pueden cambiar D y A.

## Quién lo escribió

No existe en BizHawk: `debugger.record()` inicia el registro del depurador, y `debugger.item(pestaña, n)` da lo que
muestra un clic en el depurador. En `"Screen"`, `n` es `y * 320 + x`; en `"Tiles 4bpp"`, el tile.

## Funciones

| | |
|---|---|
| `memory.` | `read_u8`, `read_s8`, `read_u16_be`, `read_s16_le`… (8 a 32 bits, `_be`/`_le`) y `write_…`, `readbyte`, `writebyte`, `readfloat`, `writefloat`, `readbyterange`, `writebyterange`, `read_bytes_as_array`, `read_bytes_as_dict`, `read_bytes_as_binary_string` y `write_bytes_as_…`, `usememorydomain`, `getcurrentmemorydomain`, `getcurrentmemorydomainsize`, `getmemorydomainlist`, `getmemorydomainsize` |
| `mainmemory.` | las mismas lecturas y escrituras, siempre en la RAM principal |
| `event.` | `on_bus_read`, `on_bus_write`, `on_bus_exec`, `on_bus_exec_any` (también como `onmemoryread`, `onmemorywrite`, `onmemoryexecute`, `onmemoryexecuteany`), `onframestart`, `onframeend`, `onloadstate`, `onsavestate`, `onexit`, `unregisterbyid`, `unregisterbyname`, `availableScopes` |
| `emu.` | `frameadvance`, `yield`, `framecount`, `getregister`, `getregisters`, `setregister`, `disassemble`, `getsystemid` |
| `gui.` | `text`, `drawText`, `drawString`, `pixelText`, `drawBox`, `drawRectangle`, `drawLine`, `drawPixel`, `clearGraphics`, `cleartext`, `addmessage` |
| `joypad.` | `get`, `getimmediate`, `set` |
| `savestate.` | `saveslot`, `loadslot` (1 a 9) |
| `memorysavestate.` | `savecorestate`, `loadcorestate`, `removestate`, `clearstatesfrommemory` |
| `client.` | `pause`, `unpause`, `togglepause`, `ispaused`, `screenshot`, `reboot_core`, `bufferwidth`, `bufferheight` |
| `console.` | `log`, `writeline`, `write`, `clear`; y `print` |
| `bit.` | `band`, `bor`, `bxor`, `bnot`, `lshift`, `rshift`, `arshift`, `rol`, `ror`, `check`, `set`, `clear`, `byteswap_16`, `byteswap_32` |
| `gameinfo.` | `getromname` |
| `io.` | `open` (modos `r`, `w`, `a`), `lines` |

Nombres y flags de los eventos comprobados en el código de BizHawk ([EventsLuaLibrary.cs, IMemoryCallbackSystem.cs](https://github.com/TASEmulators/BizHawk/tree/b477505714cbfb0656f2022e3c904c007dbe2ab1/src), 28/12/2026).
