-- Saves the video memory, the palette and the work RAM of the moment to the output folder, and
-- ends. The files are named after the frame, so that two moments can be compared.

local frame = emu.framecount()
for _, name in ipairs({ "VRAM", "Palette", "Video Registers", "Main RAM" }) do
  local file = string.format("%s-%06d.bin", name:lower():gsub(" ", "-"), frame)
  local f = assert(io.open(file, "wb"))
  f:write(memory.read_bytes_as_binary_string(0, memory.getmemorydomainsize(name), name))
  f:close()
  print(file)
end
