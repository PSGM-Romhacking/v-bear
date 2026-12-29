-- The script API, with the names BizHawk uses, over the two tables the program gives:
-- `api` (functions that need no game) and `now` (`now.core`, there only while a script runs).
local api, now = ...

local function core(op, ...)
  return now.core(op, ...)
end

-- A script that ran for too long is stopped by an error; these must not let it go on.
local function guard(...)
  if api.expired() then error("the script ran for too long", 0) end
  return ...
end
local pcall0, xpcall0, resume0, wrap0 = pcall, xpcall, coroutine.resume, coroutine.wrap
pcall = function(...) return guard(pcall0(...)) end
xpcall = function(...) return guard(xpcall0(...)) end
coroutine.resume = function(...) return guard(resume0(...)) end
coroutine.close = nil

-- Text only: precompiled code can break the interpreter. Finalizers run where the time limit
-- does not reach.
local load0, setmetatable0, rawget0 = load, setmetatable, rawget
load = function(chunk, name, _, ...)
  if select("#", ...) > 0 then return load0(chunk, name, "t", (...)) end
  return load0(chunk, name, "t")
end
setmetatable = function(t, mt)
  if mt ~= nil and rawget0(mt, "__gc") ~= nil then error("__gc is not available", 2) end
  return setmetatable0(t, mt)
end
string.dump, dofile, loadfile = nil, nil, nil

os = { time = api.time, clock = api.clock }

---------------------------------------------------------------- console

local function describe(v)
  if type(v) ~= "table" then return tostring(v) end
  local rows = {}
  for k, x in pairs(v) do rows[#rows + 1] = tostring(k) .. ": " .. tostring(x) end
  table.sort(rows)
  return table.concat(rows, "\n")
end

local function joined(sep, ...)
  local t = table.pack(...)
  for i = 1, t.n do t[i] = describe(t[i]) end
  return table.concat(t, sep)
end

console = { clear = api.clear }
function console.log(...) api.log(joined("", ...)) end
console.writeline = console.log
console.write = console.log
function print(...) api.log(joined("\t", ...)) end

---------------------------------------------------------------- memory

local domains, by_name = api.domains, {}
for i, d in ipairs(domains) do by_name[d.name] = i end
local current = 1

local function domain(name)
  if name == nil or name == "" then return current end
  return by_name[name] or error("no memory domain called " .. tostring(name), 3)
end

local function methods(pick)
  local m = {}
  local function read(a, n, name) return core("peek", pick(name), a, n) end
  local function write(a, s, name) core("poke", pick(name), a, s) end
  local function number(suffix, format, size)
    m["read_" .. suffix] = function(a, name) return (string.unpack(format, read(a, size, name))) end
    local bits = size * 8
    local unsigned = ">I" .. size
    if format:sub(1, 1) == "<" then unsigned = "<I" .. size end
    -- values wrap to the size, signed or not
    m["write_" .. suffix] = function(a, v, name)
      write(a, string.pack(unsigned, math.floor(v) & ((1 << bits) - 1)), name)
    end
  end
  number("u8", ">I1", 1)
  number("s8", ">i1", 1)
  for size = 2, 4 do
    number("u" .. size * 8 .. "_be", ">I" .. size, size)
    number("s" .. size * 8 .. "_be", ">i" .. size, size)
    number("u" .. size * 8 .. "_le", "<I" .. size, size)
    number("s" .. size * 8 .. "_le", "<i" .. size, size)
  end
  m.readbyte, m.writebyte = m.read_u8, m.write_u8
  function m.readfloat(a, big, name) return (string.unpack(big and ">f" or "<f", read(a, 4, name))) end
  function m.writefloat(a, v, big, name) write(a, string.pack(big and ">f" or "<f", v), name) end
  function m.read_bytes_as_binary_string(a, n, name) return read(a, n, name) end
  function m.write_bytes_as_binary_string(a, s, name) write(a, s, name) end
  local function bytes(a, n, name, base)
    local s, t = read(a, n, name), {}
    for i = 1, #s do t[base + i] = s:byte(i) end
    return t
  end
  function m.read_bytes_as_array(a, n, name) return bytes(a, n, name, 0) end
  function m.read_bytes_as_dict(a, n, name) return bytes(a, n, name, a - 1) end
  function m.readbyterange(a, n, name) return bytes(a, n, name, -1) end
  function m.write_bytes_as_array(a, t, name)
    local s = {}
    for i, v in ipairs(t) do s[i] = string.char(v & 0xFF) end
    write(a, table.concat(s), name)
  end
  function m.write_bytes_as_dict(t, name)
    for a, v in pairs(t) do m.write_u8(a, v, name) end
  end
  m.writebyterange = m.write_bytes_as_dict
  return m
end

memory = methods(domain)
function memory.getmemorydomainlist()
  local t = {}
  for i, d in ipairs(domains) do t[i - 1] = d.name end -- from 0, as in BizHawk
  return t
end
function memory.getmemorydomainsize(name) return domains[domain(name)].size end
function memory.getcurrentmemorydomain() return domains[current].name end
function memory.getcurrentmemorydomainsize() return domains[current].size end
function memory.usememorydomain(name)
  if not by_name[name] then return false end
  current = by_name[name]
  return true
end

mainmemory = methods(function() return 1 end)
function mainmemory.getname() return domains[1].name end
function mainmemory.getcurrentmemorydomainsize() return domains[1].size end

---------------------------------------------------------------- emu, client, gameinfo

local yield = coroutine.yield
emu = {}
function emu.frameadvance() yield("frame") end
emu["yield"] = function() yield("tick") end
emu.framecount = api.framecount
function emu.getsystemid() return api.system end
function emu.getregisters() return core("registers") end
function emu.getregister(name)
  return core("registers")[name] or error("no register called " .. tostring(name), 2)
end
function emu.disassemble(pc, domain)
  if domain and domain ~= "System Bus" then error("only the System Bus can be disassembled", 2) end
  local text, length = core("disassemble", math.floor(pc) & 0xFFFFFF)
  return { disasm = text, length = length }
end
function emu.setregister(name, v) core("setregister", name, math.floor(v) & 0xFFFFFFFF) end

local wish = api.wish
client = {
  pause = function() wish("pause") end,
  unpause = function() wish("unpause") end,
  togglepause = function() wish(api.paused() and "unpause" or "pause") end,
  ispaused = api.paused,
  screenshot = function() wish("screenshot") end,
  reboot_core = function() wish("reset") end,
  bufferwidth = function() return api.width end,
  bufferheight = function() return api.height end,
}
gameinfo = { getromname = function() return api.game end }

---------------------------------------------------------------- joypad

joypad = {}
function joypad.set(buttons, player)
  for name, v in pairs(buttons) do
    local p, label = tostring(name):match("^P(%d+) (.+)$")
    p, label = player or tonumber(p) or 1, label or tostring(name)
    if not api.buttons[label] then error("no button called " .. tostring(name), 2) end
    if p < 1 or p > api.players then error("no player " .. p, 2) end
    api.pad(p, api.buttons[label], v ~= false and v ~= 0)
  end
end
function joypad.get(player)
  local t = {}
  for p = player or 1, player or api.players do
    local bits = api.input(p)
    for label, bit in pairs(api.buttons) do
      t[(player and "" or "P" .. p .. " ") .. label] = bits & bit ~= 0
    end
  end
  return t
end
joypad.getimmediate = joypad.get

---------------------------------------------------------------- savestate, memorysavestate

savestate = {
  saveslot = function(n) core("saveslot", n) end,
  loadslot = function(n) return core("loadslot", n) end,
}
local states, last_state = {}, 0
memorysavestate = {
  savecorestate = function()
    last_state = last_state + 1
    local id = "state" .. last_state
    states[id] = core("savestate")
    return id
  end,
  loadcorestate = function(id) core("loadstate", states[id] or error("no state called " .. tostring(id), 2)) end,
  removestate = function(id) states[id] = nil end,
  clearstatesfrommemory = function() states = {} end,
}

---------------------------------------------------------------- event

local ALL = 0xFFFFFF
local function scoped(scope)
  if scope ~= nil and scope ~= "" and scope ~= "System Bus" then
    error("the only scope is System Bus", 3)
  end
end
local function on(kind)
  return function(f, name) return api.on(kind, f, 0, 0, name) end
end
local function bus(kind, needs_address)
  return function(f, address, name, scope)
    scoped(scope)
    if address == nil and needs_address then error("an address is needed", 2) end
    return api.on(kind, f, address or 0, address or ALL, name)
  end
end
local function range(kind)
  return function(f, first, last, name) return api.on(kind, f, first, last, name) end
end
event = {
  onframestart = on("framestart"),
  onframeend = on("frameend"),
  onloadstate = on("loadstate"),
  onsavestate = on("savestate"),
  onexit = on("exit"),
  on_bus_read = bus("read"),
  on_bus_write = bus("write"),
  on_bus_exec = bus("execute", true),
  on_bus_exec_any = function(f, name, scope)
    scoped(scope)
    return api.on("execute", f, 0, ALL, name)
  end,
  -- not in BizHawk: every address from `first` to `last`
  on_bus_read_range = range("read"),
  on_bus_write_range = range("write"),
  on_bus_exec_range = range("execute"),
  unregisterbyid = api.off,
  unregisterbyname = api.offname,
  availableScopes = function() return { "System Bus" } end,
}
event.onmemoryread, event.onmemorywrite = event.on_bus_read, event.on_bus_write
event.onmemoryexecute, event.onmemoryexecuteany = event.on_bus_exec, event.on_bus_exec_any

---------------------------------------------------------------- gui

local draw = api.draw
gui = { clearGraphics = api.cleardraw, cleartext = api.cleardraw, addmessage = function(m) wish("message", describe(m)) end }
function gui.drawBox(x, y, x2, y2, line, back) draw("box", x, y, x2, y2, line, back) end
function gui.drawRectangle(x, y, w, h, line, back) draw("box", x, y, x + w, y + h, line, back) end
function gui.drawLine(x, y, x2, y2, color) draw("line", x, y, x2, y2, color) end
function gui.drawPixel(x, y, color) draw("box", x, y, x, y, color) end
function gui.drawString(x, y, message, fore, back, size, _, _, h, v)
  draw("text", x, y, size or 12, 0, fore, back, describe(message), (h or "left") .. (v or "top"))
end
gui.drawText = gui.drawString
function gui.pixelText(x, y, message, fore, back) draw("text", x, y, 8, 0, fore, back or 0xC0000000, describe(message)) end
function gui.text(x, y, message, fore, anchor) draw("window", x, y, 0, 0, fore, nil, describe(message), anchor) end

---------------------------------------------------------------- debugger (not in BizHawk)

debugger = {}
-- who wrote each byte, as the debugger window shows it; starts recording at the first call
function debugger.record(on) api.record(on ~= false) end
function debugger.item(view, n) return core("item", view, n) end

---------------------------------------------------------------- bit

local M = 0xFFFFFFFF
bit = {
  band = function(a, b) return a & b & M end,
  bor = function(a, b) return (a | b) & M end,
  bxor = function(a, b) return (a ~ b) & M end,
  bnot = function(a) return ~a & M end,
  lshift = function(a, n) return (a << n) & M end,
  rshift = function(a, n) return (a & M) >> n end,
  arshift = function(a, n)
    a = a & M
    if a >= 0x80000000 then a = a - 0x100000000 end
    return (a // (1 << n)) & M
  end,
  rol = function(a, n) n = n % 32; a = a & M; return ((a << n) | (a >> (32 - n))) & M end,
  ror = function(a, n) n = n % 32; a = a & M; return ((a >> n) | (a << (32 - n))) & M end,
  check = function(a, n) return a & (1 << n) ~= 0 end,
  set = function(a, n) return (a | (1 << n)) & M end,
  clear = function(a, n) return a & ~(1 << n) & M end,
  byteswap_16 = function(a) return ((a & 0xFF) << 8) | ((a >> 8) & 0xFF) end,
  byteswap_32 = function(a) return (string.unpack("<I4", string.pack(">I4", a & M))) end,
}

---------------------------------------------------------------- io: files in the output folder

io = {}
function io.open(name, mode)
  mode = (mode or "r"):gsub("b", "")
  if mode == "r" then
    local text, err = api.readfile(name)
    if not text then return nil, err end
    local pos, f = 1, {}
    function f:read(what)
      what = tostring(what or "l"):gsub("^%*", "")
      if what:sub(1, 1) == "a" then
        local s = text:sub(pos)
        pos = #text + 1
        return s
      elseif pos > #text then
        return nil
      elseif tonumber(what) then
        local s = text:sub(pos, pos + tonumber(what) - 1)
        pos = pos + #s
        return s
      elseif what:sub(1, 1) == "l" then
        local e = text:find("\n", pos, true) or #text + 1
        local s = text:sub(pos, e - 1)
        pos = e + 1
        return s
      end
      error("read: use \"a\", \"l\" or a number of bytes", 2)
    end
    function f:lines() return function() return f:read("l") end end
    function f:close() text = "" end
    return f
  elseif mode == "w" or mode == "a" then
    local id, err = api.openfile(name, mode == "a")
    if not id then return nil, err end
    local f = {}
    function f:write(...)
      for i = 1, select("#", ...) do api.writefile(id, tostring((select(i, ...)))) end
      return f
    end
    function f:flush() end
    function f:close() api.closefile(id) end
    return f
  end
  return nil, "modes: r, w, a (and b)"
end
function io.lines(name) return assert(io.open(name)):lines() end
