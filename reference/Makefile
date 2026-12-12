# The MiSTer core of the Super A'Can simulated with Verilator (no window), to compare
# V-Bear with the hardware described in SystemVerilog.
#   make -C reference        builds reference/acan-ref
#   make -C reference fetch  only downloads the MiSTer core (done by the build when missing)
# MISTER points at the SuperACan_MiSTer sources: by default reference/mister (outside git), fetched at the
# commit recorded in docs/references.md; `make MISTER=/other/path` uses another copy.

MISTER_URL    := https://github.com/MiSTer-devel/SuperACan_MiSTer.git
MISTER_COMMIT := 59ba2750592f825aee73003142209c9f0f4d1cf6
MISTER ?= $(CURDIR)/mister
# expanded when used, so the files are listed after the fetch
RTL_SV = $(MISTER)/rtl/6502/mos6502_pkg.sv \
          $(filter-out $(MISTER)/rtl/6502/mos6502_pkg.sv, \
            $(shell find $(MISTER)/rtl/6502 $(MISTER)/rtl/board $(MISTER)/rtl/cart $(MISTER)/rtl/um6618 \
                         $(MISTER)/rtl/um6619 $(MISTER)/rtl/fx68k $(MISTER)/rtl/mem $(MISTER)/rtl/ss \
                         $(MISTER)/rtl/cheats -name '*.sv' | sort)) \
          $(MISTER)/rtl/mem/cache_ram.v

acan-ref: sim_top.sv ref_main.cpp sim.h | $(MISTER)/rtl
	verilator --cc --exe --build -j $(shell nproc) --top-module sim_top \
	  --default-language 1800-2017 -O3 --x-assign fast --x-initial fast --noassert \
	  --timescale 1ns/1ps \
	  -Wno-fatal -Wno-lint -Wno-style -Wno-BLKANDNBLK -Wno-TIMESCALEMOD -Wno-MULTIDRIVEN -Wno-COMBDLY \
	  -I$(MISTER)/rtl/fx68k -I$(MISTER)/rtl/ss -I$(MISTER)/rtl/6502 \
	  -CFLAGS "-O3 -std=c++17 -Wno-error -I$(CURDIR)" \
	  --Mdir obj_dir -o acan-ref $(MISTER)/rtl/ss/ss_map.svh $(RTL_SV) sim_top.sv ref_main.cpp
	install -m 755 obj_dir/acan-ref ./acan-ref
	# fx68k reads its microcode ROMs from the current directory
	cp $(MISTER)/rtl/fx68k/microrom.mem $(MISTER)/rtl/fx68k/nanorom.mem .

# only that commit, with no history
$(MISTER)/rtl:
	git init -q $(MISTER)
	git -C $(MISTER) fetch -q --depth 1 $(MISTER_URL) $(MISTER_COMMIT)
	git -C $(MISTER) checkout -q FETCH_HEAD

fetch: | $(MISTER)/rtl

clean:
	rm -rf obj_dir acan-ref microrom.mem nanorom.mem

.PHONY: clean fetch
