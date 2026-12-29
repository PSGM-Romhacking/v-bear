-- Draws the number of each sprite at its position, from the sprite table in the VRAM
-- (docs/hardware.md): the same number the debugger's Screen tab shows.

local function position(word)
  local p = word & 0x1FF
  if p >= 0x180 then p = p - 0x200 end
  return p
end

while true do
  local base = (memory.read_u16_be(0x20, "Video Registers") & 0x7FFF) * 4
  local count = math.min((memory.read_u16_be(0x22, "Video Registers") & 0x7FFF) + 1, 128)
  -- in the 256-dot modes the picture is stretched to 320
  local wide = memory.read_u16_be(0x08, "Video Registers") & 0x0100 ~= 0
  for i = 0, count - 1 do
    local at = (base + i * 8) & 0x1FFFF
    if at <= 0x1FFF8 and memory.read_u16_be(at + 6, "VRAM") ~= 0 then
      local x = position(memory.read_u16_be(at + 4, "VRAM"))
      local y = position(memory.read_u16_be(at, "VRAM"))
      if not wide then x = x * 320 // 256 end
      gui.pixelText(x, y, i, "yellow")
    end
  end
  emu.frameadvance()
end
