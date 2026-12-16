-- playr.lua -- playr search inside VLC (Lua extension, single file).
--
-- Install: packaging/vlc/install.sh copies this file into VLC's
-- per-user Lua extensions directory (~/.local/share/vlc/lua/extensions/
-- on Linux). Restart VLC, then open it from the View menu
-- ("playr search" -- the descriptor shortdesc below).
-- Target: VLC 3.0.x (Lua 5.1 API).
--
-- Transport (Phase B, spike GO Path 1): the sandbox exposes real
-- io.popen/os.execute, so every backend call shells out to the playr
-- binary and parses its stdout:
--   search   playr find '<q>' --list --json   (+ --quality/--season/
--                                              --episode when set)
--   history  playr history --json
--   next / continue / fallback playback: detached `playr ... &`
--   archive/direct play: `find --pick N --print-url` -> playlist.add
--   magnet/page play: `playr find '<q>' --serve-find --pick N` (or
--     `playr --serve <magnet>` when the JSON carries the magnet URI),
--     read URL line 1 + `PID <n>` line 2, playlist.add(URL), keep pid.
-- Searches block the VLC UI thread while io.popen reads (accepted v1).
-- The list widget has no selection callback, so Play polls
-- get_selection() on click (same for the history list).
--
-- Binary resolution (M.resolve_playr): $PLAYR_BIN when set, else an
-- injected sibling directory's `playr` when present, else plain
-- `playr` on PATH. (A sibling of the VLC binary itself cannot be
-- located from inside the sandbox, hence env/PATH.)
--
-- Structure: pure helpers live in the returned module table M and are
-- loadable without VLC (dofile with vlc == nil must be safe; VLC
-- registration at the bottom is guarded). The JSON decoder is the
-- copy of packaging/vlc/json.lua embedded between the markers below
-- (its final `return json` is dropped: this file returns M instead,
-- and M.json is the decoder table).

local M = {}

-- BEGIN embedded json decoder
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
-- END embedded json decoder

M.json = json

-- ---------------------------------------------------------------------------
-- Small pure helpers
-- ---------------------------------------------------------------------------

local function trim(s)
  if type(s) ~= "string" then return "" end
  return (s:gsub("^%s+", ""):gsub("%s+$", ""))
end
M.trim = trim

--- Quote one argument for POSIX sh: single-quote wrap, with embedded
--- single quotes escaped as '\'' (close, escaped quote, reopen).
function M.shell_quote(s)
  if s == nil then s = "" end
  return "'" .. tostring(s):gsub("'", "'\\''") .. "'"
end

--- Join a binary and an argument array into one shell command string,
--- every word single-quote escaped via M.shell_quote.
function M.command_string(binary, args)
  local parts = { M.shell_quote(binary) }
  for i = 1, #(args or {}) do
    parts[#parts + 1] = M.shell_quote(args[i])
  end
  return table.concat(parts, " ")
end

--- Detached-spawn form of a command (for os.execute backgrounding).
function M.detached_string(binary, args)
  return M.command_string(binary, args) .. " >/dev/null 2>&1 &"
end

--- `kill <pid>` command string; nil,err unless pid is a positive int.
function M.kill_command(pid)
  local n = tonumber(pid)
  if n == nil or n <= 0 or n ~= math.floor(n) then
    return nil, "invalid pid: " .. tostring(pid)
  end
  return "kill " .. tostring(n)
end

--- Normalize the inconsistent return shapes of a popen/file close
--- into an exit code (or nil when undeterminable):
---   number            -> that code (POSIX wait status >= 256 with a
---                        zero low byte is shifted back down)
---   true              -> 0 (Lua 5.1 popen:close() returns true even
---                        on child failure; callers must also check
---                        the captured output parses)
---   nil/false,"exit",n -> n; nil/false,n -> n
function M.normalize_exit(a, b, c)
  if type(a) == "number" then
    if a >= 256 and a % 256 == 0 then return math.floor(a / 256) end
    return a
  end
  if a == true then return 0 end
  if type(c) == "number" then return c end
  if type(b) == "number" then return b end
  return nil
end

local function file_exists(path)
  local f = io.open(path, "r")
  if f then f:close(); return true end
  return false
end

--- Resolve the playr binary. opts (all optional, injectable for tests):
---   env    table with PLAYR_BIN, a function(name)->value, or nil to
---          fall back to os.getenv
---   dir    directory whose sibling `playr` wins over PATH when present
---   exists function(path)->boolean (default: io.open probe)
--- Precedence: $PLAYR_BIN > <dir>/playr (when it exists) > "playr".
function M.resolve_playr(opts)
  opts = opts or {}
  local env_val
  if type(opts.env) == "function" then
    env_val = opts.env("PLAYR_BIN")
  elseif type(opts.env) == "table" then
    env_val = opts.env.PLAYR_BIN
  elseif type(os.getenv) == "function" then
    env_val = os.getenv("PLAYR_BIN")
  end
  if type(env_val) == "string" and env_val ~= "" then
    return env_val
  end
  if type(opts.dir) == "string" and opts.dir ~= "" then
    local candidate
    if opts.dir:sub(-1) == "/" then
      candidate = opts.dir .. "playr"
    else
      candidate = opts.dir .. "/playr"
    end
    local exists = opts.exists or file_exists
    if exists(candidate) then return candidate end
  end
  return "playr"
end

-- ---------------------------------------------------------------------------
-- Control fields (parity with the former egui front-end)
-- ---------------------------------------------------------------------------

--- Parse one numeric control field: empty/`0` means unset (nil).
--- Returns value|nil, or nil,err for non-numeric input.
function M.parse_optional_field(text, field)
  local t = trim(tostring(text or ""))
  if t == "" then return nil end
  if not t:match("^%d+$") then
    return nil, (field or "Field") .. " must be a number (0 or empty = unset)."
  end
  local n = tonumber(t)
  if n == 0 then return nil end
  return n
end

--- Quality field: like parse_optional_field but also accepts a
--- trailing "p" ("720p" as well as "720").
function M.parse_quality_field(text)
  local t = trim(tostring(text or ""))
  t = t:gsub("[pP]$", "")
  if t == "" then return nil end
  if not t:match("^%d+$") then
    return nil, "Quality must be a number (0 or empty = unset)."
  end
  local n = tonumber(t)
  if n == 0 then return nil end
  return n
end

--- Validate params: an episode without a season is an error,
--- mirroring the CLI `requires = "season"` constraint.
--- Returns true, or nil,err.
function M.validate_params(params)
  if params and params.episode ~= nil and params.season == nil then
    return nil, "Episode needs a season: set Season first (0/empty = unset)."
  end
  return true
end

--- Build params from the three control texts and validate them.
--- Returns params table ({quality=,season=,episode=}, only set
--- fields present) or nil,err.
function M.params_from_fields(quality_text, season_text, episode_text)
  local params = {}
  local v, err
  if type(quality_text) == "number" then
    if quality_text ~= 0 then params.quality = quality_text end
  else
    v, err = M.parse_quality_field(quality_text)
    if err then return nil, err end
    params.quality = v
  end
  v, err = M.parse_optional_field(season_text, "Season")
  if err then return nil, err end
  params.season = v
  v, err = M.parse_optional_field(episode_text, "Episode")
  if err then return nil, err end
  params.episode = v
  local ok, verr = M.validate_params(params)
  if not ok then return nil, verr end
  return params
end

local function push_param_args(args, params)
  if params then
    if params.quality ~= nil then
      args[#args + 1] = "--quality"; args[#args + 1] = tostring(params.quality)
    end
    if params.season ~= nil then
      args[#args + 1] = "--season"; args[#args + 1] = tostring(params.season)
    end
    if params.episode ~= nil then
      args[#args + 1] = "--episode"; args[#args + 1] = tostring(params.episode)
    end
  end
  return args
end
M.push_param_args = push_param_args

-- ---------------------------------------------------------------------------
-- Command builders: args arrays (nil,err on invalid params) and the
-- final shell strings built from them.
-- ---------------------------------------------------------------------------

function M.search_args(query, params)
  local ok, err = M.validate_params(params)
  if not ok then return nil, err end
  return push_param_args(
    { "find", tostring(query or ""), "--list", "--json" }, params)
end

function M.play_args(query, index, params)
  local ok, err = M.validate_params(params)
  if not ok then return nil, err end
  return push_param_args(
    { "find", tostring(query or ""), "--pick", tostring(index) }, params)
end

function M.print_url_args(query, index, params)
  local ok, err = M.validate_params(params)
  if not ok then return nil, err end
  return push_param_args(
    { "find", tostring(query or ""), "--pick", tostring(index),
      "--print-url" }, params)
end

function M.serve_find_args(query, index, params)
  local ok, err = M.validate_params(params)
  if not ok then return nil, err end
  return push_param_args(
    { "find", tostring(query or ""), "--serve-find", "--pick",
      tostring(index) },
    params)
end

function M.serve_args(magnet)
  if type(magnet) ~= "string" or trim(magnet) == "" then
    return nil, "serve needs a magnet URI."
  end
  return { "--serve", magnet }
end

function M.history_args()
  return { "history", "--json" }
end

function M.next_args()
  return { "--next" }
end

function M.continue_args()
  return { "--continue" }
end

--- Replay a history entry: a movie plays its title directly
--- (`playr "<title>"`); an episode searches `find` with its
--- season/episode, falling back to the direct title when either
--- is missing (parity with the former egui GUI).
function M.history_play_args(entry)
  if entry and entry.kind == "episode"
      and entry.season ~= nil and entry.episode ~= nil then
    return { "find", tostring(entry.title or ""),
             "--season", tostring(entry.season),
             "--episode", tostring(entry.episode) }
  end
  return { tostring(entry and entry.title or "") }
end

local function string_builder(args_fn)
  return function(binary, ...)
    local args, err = args_fn(...)
    if not args then return nil, err end
    return M.command_string(binary, args), args
  end
end

M.search_command = string_builder(M.search_args)
M.play_command = string_builder(M.play_args)
M.print_url_command = string_builder(M.print_url_args)
M.serve_find_command = string_builder(M.serve_find_args)
M.serve_command = string_builder(M.serve_args)
M.history_command = string_builder(M.history_args)
M.next_command = string_builder(M.next_args)
M.continue_command = string_builder(M.continue_args)
M.history_play_command = string_builder(M.history_play_args)

--- Detached string for a find --pick fallback playback.
function M.detach_find_command(binary, query, index, params)
  local args, err = M.play_args(query, index, params)
  if not args then return nil, err end
  return M.detached_string(binary, args)
end

-- ---------------------------------------------------------------------------
-- Response parsing (parity with the former egui front-end's parse_* helpers)
-- ---------------------------------------------------------------------------

local function is_null(v) return v == nil or v == json.null end

local function opt_string(v)
  if type(v) == "string" then return v end
  return nil
end

local function opt_nonempty_string(v)
  if type(v) == "string" and v ~= "" then return v end
  return nil
end

local function opt_number(v)
  if type(v) == "number" then return v end
  return nil
end

local function num_or(v, fallback)
  local n = opt_number(v)
  if n ~= nil then return n end
  return fallback
end

local function opt_quality(v)
  if type(v) == "number" then return v end
  if type(v) == "string" then
    local digits = v:match("^(%d+)")
    if digits then return tonumber(digits) end
  end
  return nil
end

local function decode_payload(text, what)
  if type(text) ~= "string" then
    return nil, "invalid JSON from playr (" .. what .. "): expected a string"
  end
  local ok, value = pcall(json.decode, text)
  if not ok then
    return nil, "invalid JSON from playr (" .. what .. "): " .. tostring(value)
  end
  return value
end

--- Parse `find --list --json` output into {query,season,episode,
--- matches={rows}}. Returns nil,err on invalid JSON / no matches.
function M.parse_search(text)
  local value, err = decode_payload(text, "search")
  if not value then return nil, err end
  if type(value) ~= "table" or value == json.null
      or type(value.matches) ~= "table" or value.matches == json.null then
    return nil, 'playr JSON has no "matches" array.'
  end
  local matches = {}
  for i = 1, #value.matches do
    local m = value.matches[i] or {}
    local title = opt_string(m.title) or ""
    matches[i] = {
      index = num_or(m.index, 0),
      title = title,
      describe = opt_nonempty_string(m.describe) or title,
      episode_title = opt_nonempty_string(m.episode_title),
      year = opt_number(m.year),
      season = opt_number(m.season),
      episode = opt_number(m.episode),
      episode_end = opt_number(m.episode_end),
      is_pack = m.is_pack == true,
      quality = opt_quality(m.quality),
      seeds = num_or(m.seeds, 0),
      downloads = num_or(m.downloads, 0),
      source = opt_string(m.source) or "",
      engine = opt_nonempty_string(m.engine),
      magnet = opt_nonempty_string(m.magnet),
      page_url = opt_nonempty_string(m.page_url),
      identifier = opt_nonempty_string(m.identifier),
    }
  end
  return {
    query = opt_string(value.query) or "",
    season = opt_number(value.season),
    episode = opt_number(value.episode),
    matches = matches,
  }
end

--- Parse `history --json` output into an entries array.
--- Returns nil,err on invalid JSON / no entries.
function M.parse_history(text)
  local value, err = decode_payload(text, "history")
  if not value then return nil, err end
  if type(value) ~= "table" or value == json.null
      or type(value.entries) ~= "table" or value.entries == json.null then
    return nil, 'playr JSON has no "entries" array.'
  end
  local entries = {}
  for i = 1, #value.entries do
    local e = value.entries[i] or {}
    entries[i] = {
      title = opt_string(e.title) or "",
      kind = opt_nonempty_string(e.kind) or "",
      season = opt_number(e.season),
      episode = opt_number(e.episode),
      played_at = num_or(e.played_at, 0),
      position_secs = opt_number(e.position_secs),
    }
  end
  return entries
end

local function split_lines(text)
  local lines = {}
  if type(text) ~= "string" then return lines end
  for line in (text .. "\n"):gmatch("(.-)\r?\n") do
    lines[#lines + 1] = line
  end
  -- gmatch above yields a trailing empty chunk for a final newline;
  -- drop trailing empty lines.
  while #lines > 0 and lines[#lines] == "" do lines[#lines] = nil end
  return lines
end

--- Parse a serve response: line 1 = URL, line 2 = `PID <n>`.
--- Accepts one text blob, or (line1, line2) read separately.
--- Returns {url=, pid=} or nil,err.
function M.parse_serve_response(text, pid_line)
  if pid_line ~= nil then
    text = tostring(text or "") .. "\n" .. tostring(pid_line)
  end
  local lines = split_lines(text)
  local url = trim(lines[1] or "")
  if url == "" then
    return nil, "serve response is missing its URL line."
  end
  local pid = tostring(lines[2] or ""):match("^PID%s+(%d+)%s*$")
  if not pid then
    return nil, "serve response is missing its 'PID <n>' line."
  end
  return { url = url, pid = tonumber(pid) }
end

--- Parse `--print-url` output: the first non-empty line is the URL.
--- Returns url or nil,err.
function M.parse_print_url(text)
  local lines = split_lines(text)
  for i = 1, #lines do
    local line = trim(lines[i])
    if line ~= "" then return line end
  end
  return nil, "playr printed no URL."
end

-- ---------------------------------------------------------------------------
-- Row text (parity with the former egui front-end)
-- ---------------------------------------------------------------------------

--- Primary row text: `describe`, plus `— "<episode_title>"` when set.
function M.primary_text(m)
  local text = (m and opt_nonempty_string(m.describe)) or (m and m.title) or ""
  local et = m and opt_nonempty_string(m.episode_title)
  if et then text = text .. ' — "' .. et .. '"' end
  return text
end

--- Secondary row text: engine, quality, archive identifier, seeds.
function M.secondary_text(m)
  local parts = {}
  if m then
    local engine = opt_nonempty_string(m.engine)
    if engine then parts[#parts + 1] = engine end
    local q = opt_quality(m.quality)
    if q ~= nil then parts[#parts + 1] = tostring(q) .. "p" end
    if m.source == "archive" then
      local ident = opt_nonempty_string(m.identifier)
      if ident then parts[#parts + 1] = ident end
    end
    parts[#parts + 1] = "seeds " .. tostring(m.seeds or 0)
  end
  return table.concat(parts, " · ")
end

--- Format a resume position as `h:mm:ss`.
function M.format_position(position_secs)
  local s = math.floor(tonumber(position_secs) or 0)
  return string.format("%d:%02d:%02d",
    math.floor(s / 3600), math.floor((s % 3600) / 60), s % 60)
end

--- History row text: title, plus `SxxExx` for complete episode
--- entries, plus the resume position (or `—`).
function M.history_row_text(entry)
  local text = tostring(entry.title or "")
  if entry.kind == "episode" and entry.season ~= nil
      and entry.episode ~= nil then
    text = text .. string.format(" S%02dE%02d", entry.season, entry.episode)
  end
  local pos = "—"
  if entry.position_secs ~= nil then
    pos = M.format_position(entry.position_secs)
  end
  return text .. " · " .. pos
end

-- ---------------------------------------------------------------------------
-- Play dispatch decision (pure): source kind -> action kind
-- ---------------------------------------------------------------------------

--- Decide how to play a match row:
---   source "archive"                    -> "print-url"
---   source "magnet" with a magnet URI   -> "serve-magnet"
---   source "magnet" (no URI) or "page"  -> "serve-find"
---   anything else                       -> "detach" (fallback spawn)
--- Returns {kind=, index=, source=, magnet=, page_url=} or nil,err.
function M.decide_play(m)
  if type(m) ~= "table" then return nil, "no match selected." end
  local source = opt_string(m.source) or ""
  local action = {
    index = m.index, source = source,
    magnet = opt_nonempty_string(m.magnet),
    page_url = opt_nonempty_string(m.page_url),
  }
  if source == "archive" then
    action.kind = "print-url"
  elseif source == "magnet" and action.magnet ~= nil then
    action.kind = "serve-magnet"
  elseif source == "magnet" or source == "page" then
    action.kind = "serve-find"
  else
    action.kind = "detach"
  end
  return action
end

--- Pick a selection id from a list widget's get_selection() table
--- ({[id]=text, ...}): the lowest numeric id, or nil for none.
function M.pick_selection(sel)
  if type(sel) ~= "table" then return nil end
  local best = nil
  for k in pairs(sel) do
    local n = tonumber(k)
    if n ~= nil and math.floor(n) == n and (best == nil or n < best) then
      best = n
    end
  end
  return best
end

M.DESCRIPTOR = {
  title = "playr",
  version = "1.0",
  author = "playr",
  shortdesc = "playr search",
  description = "Search playr.library / playr engines from inside VLC "
    .. "and play results in this VLC window. Spawns the playr binary "
    .. "($PLAYR_BIN or PATH) via io.popen; see packaging/vlc/install.sh.",
  capabilities = {},
}

-- ---------------------------------------------------------------------------
-- VLC UI (only exercised when the `vlc` global exists; defining these
-- locals is safe without it -- they are never called during tests)
-- ---------------------------------------------------------------------------

local dlg = nil
local search_w, quality_w, season_w, episode_w
local results_w, history_w, status_w
local matches = {}
local history_entries = {}
local searched_query = ""
local searched_params = {}
local serve_pid = nil
local serve_handle = nil

local function set_status(text)
  if status_w then status_w:set_text(tostring(text)) end
  if vlc and vlc.msg then vlc.msg.info("[playr] " .. tostring(text)) end
end

local function playr_bin()
  return M.resolve_playr()
end

local function kill_serve()
  if serve_pid ~= nil then
    local cmd = M.kill_command(serve_pid)
    if cmd and type(os.execute) == "function" then os.execute(cmd) end
    serve_pid = nil
  end
  if serve_handle ~= nil then
    local h = serve_handle
    serve_handle = nil
    pcall(function() h:close() end)
  end
end

local function spawn_detached(binary, args)
  local cmd = M.detached_string(binary, args)
  os.execute(cmd)
  return cmd
end

local function run_capture(cmd)
  if type(io.popen) ~= "function" then
    return nil, "io.popen is unavailable in this VLC build."
  end
  local h, err = io.popen(cmd .. " 2>/dev/null")
  if not h then return nil, "could not start playr: " .. tostring(err) end
  local out = h:read("*a") or ""
  local a, b, c = h:close()
  return out, M.normalize_exit(a, b, c)
end

local function add_and_play(url, name)
  vlc.playlist.add({ { path = url, name = name } })
  vlc.playlist.play()
end

local function do_search()
  local query = trim(search_w:get_text())
  if query == "" then
    set_status("Enter a search query first.")
    return
  end
  local params, err = M.params_from_fields(
    quality_w:get_text(), season_w:get_text(), episode_w:get_text())
  if not params then
    set_status(err)
    return
  end
  searched_query = query
  searched_params = params
  set_status('Searching for "' .. query .. '"…')
  local cmd = M.search_command(playr_bin(), query, params)
  local out, code = run_capture(cmd)
  if not out then
    set_status("Search failed: " .. tostring(code))
    return
  end
  local response, perr = M.parse_search(out)
  if not response then
    if code ~= nil and code ~= 0 then
      set_status("Search failed (playr exit " .. code .. "): " .. perr)
    else
      set_status("Search failed: " .. perr)
    end
    matches = {}
    if results_w then results_w:clear() end
    return
  end
  matches = response.matches
  results_w:clear()
  for i = 1, #matches do
    -- Full describe goes in the list; secondary detail is shown in
    -- the status label by the Play poll (list rows truncate).
    results_w:add_value(M.primary_text(matches[i]), i)
  end
  set_status(#matches .. ' match(es) for "' .. query .. '"')
end

local function fallback_detach(row, reason)
  local cmd = M.detach_find_command(
    playr_bin(), searched_query, row.index, searched_params)
  if cmd then os.execute(cmd) end
  set_status("Playing #" .. tostring(row.index)
    .. " in a separate window via playr (" .. reason .. ")…")
end

local function play_via_serve(cmd, row, fallback_reason)
  kill_serve()
  if type(io.popen) ~= "function" then
    fallback_detach(row, fallback_reason)
    return
  end
  local h, err = io.popen(cmd .. " 2>/dev/null")
  if not h then
    fallback_detach(row, fallback_reason .. ": " .. tostring(err))
    return
  end
  local line1 = h:read("*l")
  local line2 = h:read("*l")
  local served, serr = M.parse_serve_response(line1, line2)
  if not served then
    pcall(function() h:close() end)
    fallback_detach(row, fallback_reason .. ": " .. serr)
    return
  end
  serve_handle = h
  serve_pid = served.pid
  add_and_play(served.url, row.describe or row.title)
  set_status("Playing via playr serve (pid " .. served.pid .. ")…")
end

local function do_play()
  local sel = results_w:get_selection()
  local id = M.pick_selection(sel)
  local row = id and matches[id]
  if not row then
    set_status("Select a result first, then press Play.")
    return
  end
  set_status(M.primary_text(row) .. " · " .. M.secondary_text(row))
  local action, aerr = M.decide_play(row)
  if not action then
    set_status(tostring(aerr))
    return
  end
  local bin = playr_bin()
  if action.kind == "print-url" then
    kill_serve()
    local cmd = M.print_url_command(
      bin, searched_query, row.index, searched_params)
    local out, code = run_capture(cmd)
    local url = out and M.parse_print_url(out) or nil
    if url and (code == nil or code == 0) then
      add_and_play(url, row.describe or row.title)
      set_status("Playing URL from playr…")
    else
      fallback_detach(row, "playr --print-url failed"
        .. (code ~= nil and code ~= 0 and (" (exit " .. code .. ")") or ""))
    end
  elseif action.kind == "serve-magnet" then
    local cmd = M.serve_command(bin, row.magnet)
    play_via_serve(cmd, row, "serve failed")
  elseif action.kind == "serve-find" then
    local cmd, err = M.serve_find_command(
      bin, searched_query, row.index, searched_params)
    if not cmd then
      fallback_detach(row, tostring(err))
    else
      play_via_serve(cmd, row, "serve-find failed")
    end
  else
    fallback_detach(row, "no in-VLC play path for source '"
      .. tostring(row.source) .. "'")
  end
end

local function do_refresh_history()
  local out, code = run_capture(M.history_command(playr_bin()))
  if not out then
    set_status("History failed: " .. tostring(code))
    return
  end
  local entries, err = M.parse_history(out)
  if not entries then
    set_status("History failed: " .. tostring(err))
    return
  end
  history_entries = entries
  history_w:clear()
  for i = 1, #history_entries do
    history_w:add_value(M.history_row_text(history_entries[i]), i)
  end
end

local function do_history_play()
  local id = M.pick_selection(history_w:get_selection())
  local entry = id and history_entries[id]
  if not entry then
    set_status("Select a history entry first, then press Play history.")
    return
  end
  spawn_detached(playr_bin(), M.history_play_args(entry))
  set_status('Playing "' .. entry.title .. '" via playr…')
end

local function do_next()
  spawn_detached(playr_bin(), M.next_args())
  set_status("Playing next episode via playr…")
end

local function do_continue()
  spawn_detached(playr_bin(), M.continue_args())
  set_status("Continuing via playr…")
end

local function guarded(fn)
  return function(...)
    local ok, err = pcall(fn, ...)
    if not ok then
      if status_w then status_w:set_text("Error: " .. tostring(err)) end
    end
  end
end

local function teardown_dialog()
  kill_serve()
  if dlg then
    local d = dlg
    dlg = nil
    pcall(function() d:delete() end)
  end
  search_w, quality_w, season_w, episode_w = nil, nil, nil, nil
  results_w, history_w, status_w = nil, nil, nil
end

-- VLC registration: guarded so dofile/require without a `vlc` global
-- (the test harness) is safe and simply returns M.
-- Defined unconditionally: VLC also loads this file in scan contexts
-- without a `vlc` global, where a missing descriptor() is a warning
-- (and, for the extension scan, a skipped script).
function descriptor()
  return M.DESCRIPTOR
end

if vlc ~= nil then
  function meta_changed()
  end

  function activate()
    if dlg then
      dlg:show()
      return
    end
    dlg = vlc.dialog("playr")
    dlg:add_label("Search:", 1, 1)
    search_w = dlg:add_text_input("", 2, 1, 4, 1)
    dlg:add_button("Search", guarded(do_search), 6, 1)
    dlg:add_label("Quality:", 1, 2)
    quality_w = dlg:add_text_input("", 2, 2)
    dlg:add_label("Season:", 3, 2)
    season_w = dlg:add_text_input("", 4, 2)
    dlg:add_label("Episode:", 5, 2)
    episode_w = dlg:add_text_input("", 6, 2)
    results_w = dlg:add_list(nil, nil, 1, 3, 6, 6)
    dlg:add_button("Play", guarded(do_play), 1, 9)
    dlg:add_button("Next episode", guarded(do_next), 2, 9)
    dlg:add_button("Continue", guarded(do_continue), 3, 9)
    status_w = dlg:add_label("Type a search and press Search.", 1, 10, 6, 1)
    dlg:add_label("History", 1, 11)
    dlg:add_button("Refresh", guarded(do_refresh_history), 2, 11)
    dlg:add_button("Play history", guarded(do_history_play), 3, 11)
    history_w = dlg:add_list(nil, nil, 1, 12, 6, 6)
    dlg:show()
    do_refresh_history()
  end

  function close()
    teardown_dialog()
  end

  function deactivate()
    teardown_dialog()
  end
end

return M
