-- json.lua -- minimal JSON decoder for the playr VLC Lua extension.
-- Original decoder written for playr: VLC's Lua (5.1) ships no JSON
-- library, so Phase B embeds this file verbatim in the single-file
-- extension to parse `find --list --json` / `history --json` output.
-- Lua 5.1 compatible (no goto, no // operator, no utf8 library).
-- Load via require("json") (this dir on package.path) or dofile.
--   decode(text) -> Lua value (raises error() on invalid input)
--   objects -> string-keyed tables, arrays -> sequence tables,
--   string/number/boolean as-is, null -> json.null (empty-table
--   sentinel; test with `value == json.null`). Errors look like:
--   "json decode error at byte 42: ..." so callers can pcall.

local json = {}

-- Sentinel for JSON null: a dedicated empty table, compared by identity.
json.null = {}

-- Resolved lazily in decode(): VLC loads extension scripts in a
-- restricted state (descriptor scan) where the standard libs are
-- absent, so indexing them at load time would fail the whole file.
local byte, char, sub, concat, floor

-- Encode one Unicode code point as UTF-8 bytes (Lua 5.1 has no utf8 lib).
local function utf8_encode(cp)
  if cp < 0x80 then
    return char(cp)
  elseif cp < 0x800 then
    return char(0xC0 + floor(cp / 64), 0x80 + (cp % 64))
  elseif cp < 0x10000 then
    return char(0xE0 + floor(cp / 4096), 0x80 + (floor(cp / 64) % 64), 0x80 + (cp % 64))
  else
    return char(0xF0 + floor(cp / 262144), 0x80 + (floor(cp / 4096) % 64),
                0x80 + (floor(cp / 64) % 64), 0x80 + (cp % 64))
  end
end

function json.decode(str)
  byte, char, sub, concat, floor =
    string.byte, string.char, string.sub, table.concat, math.floor
  if type(str) ~= "string" then
    error("json decode error at byte 1: expected a string, got " ..
          type(str), 0)
  end

  local len = #str
  local pos = 1 -- byte index of the next unconsumed byte

  local function fail(msg)
    error("json decode error at byte " .. pos .. ": " .. msg, 0)
  end

  local function peek()
    return byte(str, pos) -- nil past end of input
  end

  local function skip_ws()
    while pos <= len do
      local b = byte(str, pos)
      if b == 32 or b == 9 or b == 10 or b == 13 then pos = pos + 1 else break end
    end
  end

  local parse_value -- forward declaration (mutual recursion)

  local function read_hex4()
    if pos + 3 > len then fail("truncated \\u escape") end
    local hex = sub(str, pos, pos + 3)
    if hex:find("[^0-9a-fA-F]") then
      fail("invalid \\u escape: '\\u" .. hex .. "'")
    end
    pos = pos + 4
    return tonumber(hex, 16)
  end
  local function parse_string()
    pos = pos + 1 -- consume opening quote
    local parts = {}
    local chunk_start = pos
    while true do
      if pos > len then fail("unterminated string") end
      local b = byte(str, pos)
      if b == 34 then -- closing quote
        parts[#parts + 1] = sub(str, chunk_start, pos - 1)
        pos = pos + 1
        return concat(parts)
      elseif b == 92 then -- backslash escape
        parts[#parts + 1] = sub(str, chunk_start, pos - 1)
        pos = pos + 1
        if pos > len then fail("unterminated string") end
        local e = sub(str, pos, pos)
        pos = pos + 1
        if e == '"' then parts[#parts + 1] = '"'
        elseif e == "\\" then parts[#parts + 1] = "\\"
        elseif e == "/" then parts[#parts + 1] = "/"
        elseif e == "b" then parts[#parts + 1] = "\b"
        elseif e == "f" then parts[#parts + 1] = "\f"
        elseif e == "n" then parts[#parts + 1] = "\n"
        elseif e == "r" then parts[#parts + 1] = "\r"
        elseif e == "t" then parts[#parts + 1] = "\t"
        elseif e == "u" then
          local cp = read_hex4()
          if cp >= 0xD800 and cp <= 0xDBFF then
            -- High surrogate: low surrogate must follow immediately.
            if sub(str, pos, pos + 1) ~= "\\u" then
              fail("lone high surrogate in string escape")
            end
            pos = pos + 2
            local lo = read_hex4()
            if lo < 0xDC00 or lo > 0xDFFF then
              fail("lone high surrogate in string escape")
            end
            cp = 0x10000 + (cp - 0xD800) * 0x400 + (lo - 0xDC00)
          elseif cp >= 0xDC00 and cp <= 0xDFFF then
            fail("lone low surrogate in string escape")
          end
          parts[#parts + 1] = utf8_encode(cp)
        else
          fail("invalid escape '\\" .. e .. "' in string")
        end
        chunk_start = pos
      elseif b < 32 then
        fail("unescaped control character in string")
      else
        pos = pos + 1
      end
    end
  end

  -- Number grammar: -? (0|[1-9][0-9]*) (.[0-9]+)? ([eE][+-]?[0-9]+)?
  local function parse_number()
    local start = pos
    if peek() == 45 then pos = pos + 1 end -- '-'
    local b = peek()
    if b == 48 then -- '0'
      pos = pos + 1
    elseif b and b >= 49 and b <= 57 then -- '1'..'9'
      while peek() and peek() >= 48 and peek() <= 57 do pos = pos + 1 end
    else
      fail("invalid number")
    end
    if peek() == 46 then -- '.'
      pos = pos + 1
      if not (peek() and peek() >= 48 and peek() <= 57) then
        fail("invalid number: digit expected after decimal point")
      end
      while peek() and peek() >= 48 and peek() <= 57 do pos = pos + 1 end
    end
    b = peek()
    if b == 101 or b == 69 then -- 'e' / 'E'
      pos = pos + 1
      b = peek()
      if b == 43 or b == 45 then pos = pos + 1 end -- '+' / '-'
      if not (peek() and peek() >= 48 and peek() <= 57) then
        fail("invalid number: digit expected in exponent")
      end
      while peek() and peek() >= 48 and peek() <= 57 do pos = pos + 1 end
    end
    local num = tonumber(sub(str, start, pos - 1))
    if num == nil then fail("invalid number") end
    return num
  end
  local function parse_literal(word, value)
    if sub(str, pos, pos + #word - 1) ~= word then
      fail("invalid literal, expected '" .. word .. "'")
    end
    pos = pos + #word
    return value
  end
  local function parse_array()
    pos = pos + 1 -- consume '['
    local arr = {}
    skip_ws()
    if peek() == 93 then pos = pos + 1; return arr end -- ']'
    while true do
      arr[#arr + 1] = parse_value()
      skip_ws()
      local b = peek()
      if b == 44 then -- ','
        pos = pos + 1
      elseif b == 93 then -- ']'
        pos = pos + 1
        return arr
      else
        fail("expected ',' or ']' in array")
      end
    end
  end
  local function parse_object()
    pos = pos + 1 -- consume '{'
    local obj = {}
    skip_ws()
    if peek() == 125 then pos = pos + 1; return obj end -- '}'
    while true do
      skip_ws()
      if peek() ~= 34 then
        fail("expected string key in object")
      end
      local key = parse_string()
      skip_ws()
      if peek() ~= 58 then -- ':'
        fail("expected ':' after object key")
      end
      pos = pos + 1
      obj[key] = parse_value()
      skip_ws()
      local b = peek()
      if b == 44 then -- ','
        pos = pos + 1
      elseif b == 125 then -- '}'
        pos = pos + 1
        return obj
      else
        fail("expected ',' or '}' in object")
      end
    end
  end
  parse_value = function()
    skip_ws()
    local b = peek()
    if b == nil then
      fail("unexpected end of input")
    elseif b == 123 then -- '{'
      return parse_object()
    elseif b == 91 then -- '['
      return parse_array()
    elseif b == 34 then -- '"'
      return parse_string()
    elseif b == 116 then return parse_literal("true", true) -- 't'
    elseif b == 102 then return parse_literal("false", false) -- 'f'
    elseif b == 110 then return parse_literal("null", json.null) -- 'n'
    elseif b == 45 or (b >= 48 and b <= 57) then
      return parse_number()
    else
      fail("unexpected character '" .. sub(str, pos, pos) .. "'")
    end
  end

  local value = parse_value()
  skip_ws()
  if pos <= len then
    fail("trailing garbage after top-level value")
  end
  return value
end

return json
