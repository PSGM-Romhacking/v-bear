# Ferramentas na linha de comando

**Idioma:** [English](tools.md) · Português · [Español](tools.es.md)

O [depurador](manual.pt-BR.md), o desmontador e os [scripts Lua](lua.pt-BR.md) sem janela, para outros programas e para
trabalho repetido. `v-bear JOGO OPÇÕES…` roda o jogo por `--frames` quadros, o mais rápido que puder, e depois mostra o
que foi pedido, na ordem pedida.

| Opção | |
|---|---|
| `--frames N` | quadros a rodar antes; sem ela, nenhum, ou enquanto houver scripts |
| `--input 600:start,900:a` | aperta botões: quadro, botão, por 8 quadros |
| `--state ARQUIVO` | começa de um save state da interface |
| `--bios CAMINHO` | o BIOS; sem ela, `bios/` ou `supracan.zip` junto do jogo, aqui ou junto do programa |
| `--lua SCRIPT` | roda um script; pode ser repetida |
| `--output PASTA` | onde scripts e abas gravam; sem ela, `output` na pasta atual |
| `--disasm FAIXA` | código 68000: `4000` (32 linhas), `4000-40FF`, `4000:20` (20 linhas) ou `pc` |
| `--dump MEMÓRIA[:FAIXA][=ARQUIVO]` | uma memória, em hexadecimal ou para um arquivo |
| `--view NOME[=ARQUIVO.png]` | uma aba do depurador: imagens vão para um `.png`, tabelas para o terminal; `all` para todas |
| `--item ABA:X,Y` | o que há num ponto, tile ou cor, e quem gravou; também `ABA:NÚMERO`, em hexadecimal |
| `--regs` | os registradores do 68000 |
| `--shot ARQUIVO.png` | a última imagem |

```bash
# o descompactador do Super Dragon Force
v-bear sdf.bin --disasm 1650-17C2
# o que há num ponto da tela depois de 1340 quadros, e quem gravou
v-bear sdf.bin --frames 1340 --item screen:140,30 \
  --input 540:start,630:a,720:a,810:start,900:a,990:a,1080:start,1170:a
# a VRAM para um arquivo, 64 bytes da RAM em hexadecimal, todas as abas do depurador
v-bear sdf.bin --frames 1340 --dump vram=vram.bin --dump "main ram:8000:64" --view all
# um script, até terminar
v-bear sdf.bin --lua docs/lua/dump-memory.lua
```

Os endereços são em hexadecimal; o número depois de `:` é em decimal. As memórias são as dos
[scripts](lua.pt-BR.md#memórias), e os nomes de memórias e abas são os em inglês (`screen`, `palette`, `routines`).
Maiúsculas e espaços não importam, e basta uma parte se só um nome a tiver: `main-ram`, `bus`, `4bpp`.

O que foi pedido vai para a saída padrão, e o resto para a saída de erro. O código de saída é 0, 1 para um erro (também
num script) ou 2 para uma opção errada. Os slots de save state começam vazios e não são guardados; o save de bateria não é
lido nem gravado. No Windows o programa não tem console próprio: mande a saída para um arquivo (`> saida.txt`).
