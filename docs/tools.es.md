# Herramientas en la línea de comandos

**Idioma:** [English](tools.md) · [Português](tools.pt-BR.md) · Español

El [depurador](manual.es.md), el desensamblador y los [scripts Lua](lua.es.md) sin ventana, para otros programas y para
trabajo repetido. `v-bear JUEGO OPCIONES…` ejecuta el juego durante `--frames` cuadros, lo más rápido que pueda, y después
muestra lo pedido, en el orden pedido.

| Opción | |
|---|---|
| `--frames N` | cuadros a ejecutar antes; sin ella, ninguno, o mientras haya scripts |
| `--input 600:start,900:a` | pulsa botones: cuadro, botón, durante 8 cuadros |
| `--state ARCHIVO` | empieza desde un save state de la interfaz |
| `--bios RUTA` | la BIOS; sin ella, `bios/` o `supracan.zip` junto al juego, aquí o junto al programa |
| `--lua SCRIPT` | ejecuta un script; se puede repetir |
| `--output CARPETA` | donde escriben los scripts y las pestañas; sin ella, `output` en la carpeta actual |
| `--disasm RANGO` | código 68000: `4000` (32 líneas), `4000-40FF`, `4000:20` (20 líneas) o `pc` |
| `--dump MEMORIA[:RANGO][=ARCHIVO]` | una memoria, en hexadecimal o a un archivo |
| `--view NOMBRE[=ARCHIVO.png]` | una pestaña del depurador: las imágenes van a un `.png`, las tablas al terminal; `all` para todas |
| `--item PESTAÑA:X,Y` | qué hay en un punto, tile o color, y quién lo escribió; también `PESTAÑA:NÚMERO`, en hexadecimal |
| `--regs` | los registros del 68000 |
| `--shot ARCHIVO.png` | la última imagen |

```bash
# el descompresor de Super Dragon Force
v-bear sdf.bin --disasm 1650-17C2
# qué hay en un punto de la pantalla tras 1340 cuadros, y quién lo escribió
v-bear sdf.bin --frames 1340 --item screen:140,30 \
  --input 540:start,630:a,720:a,810:start,900:a,990:a,1080:start,1170:a
# la VRAM a un archivo, 64 bytes de la RAM en hexadecimal, todas las pestañas del depurador
v-bear sdf.bin --frames 1340 --dump vram=vram.bin --dump "main ram:8000:64" --view all
# un script, hasta que termine
v-bear sdf.bin --lua docs/lua/dump-memory.lua
```

Las direcciones son en hexadecimal; el número después de `:` es en decimal. Las memorias son las de los
[scripts](lua.es.md#memorias), y los nombres de memorias y pestañas son los ingleses (`screen`, `palette`, `routines`).
Las mayúsculas y los espacios no importan, y basta una parte si solo un nombre la tiene: `main-ram`, `bus`, `4bpp`.

Lo pedido va a la salida estándar, y el resto a la salida de error. El código de salida es 0, 1 para un error (también en
un script) o 2 para una opción incorrecta. Los slots de save state empiezan vacíos y no se guardan; la partida de batería
no se lee ni se escribe. En Windows el programa no tiene consola propia: envía la salida a un archivo (`> salida.txt`).
