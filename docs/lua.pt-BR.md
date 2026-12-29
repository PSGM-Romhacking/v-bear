# Scripts Lua

**Idioma:** [English](lua.md) · Português · [Español](lua.es.md)

**Ferramentas › Scripts Lua…** roda scripts em Lua 5.4 sobre o jogo: eles leem e alteram todas as memórias, são
avisados quando o jogo lê, grava ou executa um endereço, desenham sobre a imagem e apertam botões. Servem para estudar e
traduzir jogos. As funções têm os nomes do console Lua do [BizHawk](https://github.com/TASEmulators/BizHawk); só
existem as que são úteis aqui. Só no aplicativo, também [pela linha de comando](tools.pt-BR.md): o core libretro não roda scripts.

Coloque os arquivos `.lua` na pasta de scripts (**Emulação › Pastas…**) ou abra um de qualquer lugar. Exemplos para
copiar:

- [rom-readers.lua](lua/rom-readers.lua): lista quais instruções leem quais blocos da ROM: acha o código que carrega o
  texto, a fonte e as imagens;
- [dump-memory.lua](lua/dump-memory.lua): salva a VRAM, a paleta, os registradores de vídeo e a RAM em arquivos;
- [sprites.lua](lua/sprites.lua): desenha o número de cada sprite sobre ele.

```lua
-- que código grava na paleta?
event.on_bus_write_range(function(addr, val, flags)
  print(string.format("%06X = %04X por %06X", addr, val, emu.getregister("M68K PC")))
end, 0xF00200, 0xF003FF)
```

## Como um script roda

- Roda até `emu.frameadvance()` e continua depois do próximo quadro. O que ele desenhou é apagado nesse momento, então
  um script que desenha precisa de um laço. `emu.yield()` espera sem precisar de um quadro: continua também com o jogo
  pausado.
- Quando a parte principal termina, ele segue ativo enquanto tiver eventos.
- Um erro para o script e mostra a linha. Rodar por mais de 5 segundos em um quadro também.
- Abrir outro jogo para todos.
- Por segurança, não há acesso a programas, à rede nem aos seus arquivos: `io.open` aceita só um nome de arquivo, que
  fica na pasta `output`, dentro da pasta de scripts.

## Memórias

`Main RAM` (a padrão), `VRAM`, `Palette`, `Video Registers`, `ROM`, `Sound RAM`, `SRAM` e `System Bus` (os endereços do
68000, só leitura; as portas dão 0). Gravar em `ROM` altera só a cópia na memória, até o jogo ser aberto de novo: um
jeito rápido de testar um texto traduzido.

## Eventos de memória

A função recebe `(addr, val, flags)`. Diferenças em relação ao BizHawk:

- Uma leitura ou gravação é avisada quando a instrução termina, e uma execução logo antes dela. Em todas,
  `emu.getregister("M68K PC")` é a instrução responsável; numa leitura ou gravação, os outros registradores já são os
  de depois.
- O que a função devolve é ignorado: para mudar um valor, grave-o.
- `addr` é o primeiro byte do acesso: num longword, pode estar até 3 bytes antes do endereço pedido.
- Um DMA também é avisado: `flags & 0x100` é 0 (pela CPU, `0x100`). Tamanho: `flags >> 16` é 1, 2 ou 3 (byte, word,
  longword). Os acessos da CPU de som não são avisados.
- A RAM de trabalho vem sempre como `$FC0000-$FCFFFF`, mesmo quando o jogo usa as outras cópias.
- Não existe no BizHawk: `event.on_bus_read_range(f, primeiro, último, nome)`, e o mesmo com `write` e `exec`.

Registradores: `M68K PC`, `M68K SR`, `M68K D0`-`D7`, `M68K A0`-`A7`; só D e A podem ser alterados.

## Quem gravou

Não existe no BizHawk: `debugger.record()` inicia o registro do depurador, e `debugger.item(aba, n)` dá o que um clique
no depurador mostra. Em `"Screen"`, `n` é `y * 320 + x`; em `"Tiles 4bpp"`, o tile.

## Funções

| | |
|---|---|
| `memory.` | `read_u8`, `read_s8`, `read_u16_be`, `read_s16_le`… (8 a 32 bits, `_be`/`_le`) e `write_…`, `readbyte`, `writebyte`, `readfloat`, `writefloat`, `readbyterange`, `writebyterange`, `read_bytes_as_array`, `read_bytes_as_dict`, `read_bytes_as_binary_string` e `write_bytes_as_…`, `usememorydomain`, `getcurrentmemorydomain`, `getcurrentmemorydomainsize`, `getmemorydomainlist`, `getmemorydomainsize` |
| `mainmemory.` | as mesmas leituras e gravações, sempre na RAM principal |
| `event.` | `on_bus_read`, `on_bus_write`, `on_bus_exec`, `on_bus_exec_any` (também como `onmemoryread`, `onmemorywrite`, `onmemoryexecute`, `onmemoryexecuteany`), `onframestart`, `onframeend`, `onloadstate`, `onsavestate`, `onexit`, `unregisterbyid`, `unregisterbyname`, `availableScopes` |
| `emu.` | `frameadvance`, `yield`, `framecount`, `getregister`, `getregisters`, `setregister`, `disassemble`, `getsystemid` |
| `gui.` | `text`, `drawText`, `drawString`, `pixelText`, `drawBox`, `drawRectangle`, `drawLine`, `drawPixel`, `clearGraphics`, `cleartext`, `addmessage` |
| `joypad.` | `get`, `getimmediate`, `set` |
| `savestate.` | `saveslot`, `loadslot` (1 a 9) |
| `memorysavestate.` | `savecorestate`, `loadcorestate`, `removestate`, `clearstatesfrommemory` |
| `client.` | `pause`, `unpause`, `togglepause`, `ispaused`, `screenshot`, `reboot_core`, `bufferwidth`, `bufferheight` |
| `console.` | `log`, `writeline`, `write`, `clear`; e `print` |
| `bit.` | `band`, `bor`, `bxor`, `bnot`, `lshift`, `rshift`, `arshift`, `rol`, `ror`, `check`, `set`, `clear`, `byteswap_16`, `byteswap_32` |
| `gameinfo.` | `getromname` |
| `io.` | `open` (modos `r`, `w`, `a`), `lines` |

Nomes e flags dos eventos conferidos no código do BizHawk ([EventsLuaLibrary.cs, IMemoryCallbackSystem.cs](https://github.com/TASEmulators/BizHawk/tree/b477505714cbfb0656f2022e3c904c007dbe2ab1/src), 28/12/2026).
