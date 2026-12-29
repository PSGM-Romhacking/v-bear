-- Which instructions read the ROM, and from where: finds the code that loads the text, the font
-- and the pictures. Run it, enter the screen to study, and stop it: the list goes to
-- output/rom-readers.txt, one line per block of ROM an instruction read.
--
-- To see less, narrow the range or list only what a screen loads (start it just before).

local FIRST, LAST = 0x000400, 0x3FFFFF -- after the exception vectors

local pages = {} -- by instruction, then by 256 bytes of ROM: { first, last, reads }

event.on_bus_read_range(function(addr, _, flags)
  local key = emu.getregister("M68K PC")
  if flags & 0x100 == 0 then key = key | 0x1000000 end -- a DMA
  local list = pages[key]
  if not list then
    list = {}
    pages[key] = list
  end
  local p = list[addr >> 8]
  if not p then
    list[addr >> 8] = { addr, addr, 1 }
    return
  end
  if addr < p[1] then p[1] = addr end
  if addr > p[2] then p[2] = addr end
  p[3] = p[3] + 1
end, FIRST, LAST)

event.onexit(function()
  local rows = {}
  for key, list in pairs(pages) do
    local order = {}
    for n in pairs(list) do order[#order + 1] = n end
    table.sort(order)
    local block, previous
    for _, n in ipairs(order) do
      local p = list[n]
      if block and n == previous + 1 then -- pages in a row are one block
        block[3], block[4] = p[2], block[4] + p[3]
      else
        block = { key, p[1], p[2], p[3] }
        rows[#rows + 1] = block
      end
      previous = n
    end
  end
  table.sort(rows, function(a, b)
    if a[1] ~= b[1] then return a[1] < b[1] end
    return a[2] < b[2]
  end)
  local f = assert(io.open("rom-readers.txt", "w"))
  f:write("instruction  first    last     reads\n")
  for _, r in ipairs(rows) do
    f:write(string.format("$%06X %s  $%06X  $%06X  %d\n", r[1] & 0xFFFFFF, r[1] > 0xFFFFFF and "DMA" or "CPU", r[2], r[3], r[4]))
  end
  f:close()
  print(#rows .. " blocks in rom-readers.txt")
end)
