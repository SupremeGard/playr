-- test_json.lua -- standalone tests for json.lua (../vlc decoder).
--
-- Run from the repo root:
--   lua5.1 packaging/vlc/test_json.lua
--   luajit packaging/vlc/test_json.lua
--
-- Prints one "ok" line per assertion group; any failure raises via
-- assert() and exits nonzero.

-- Make require("json") work regardless of the caller's cwd by putting
-- this script's own directory on package.path.
local script = (arg and arg[0]) or "packaging/vlc/test_json.lua"
local dir = script:match("^(.*)/[^/]*$") or "."
package.path = dir .. "/?.lua;" .. package.path

local json = require("json")

local count = 0
local function ok(cond, name)
  count = count + 1
  assert(cond, "FAILED: " .. name)
  print("ok " .. count .. " - " .. name)
end

local function eq(actual, expected, name)
  ok(actual == expected,
     name .. " (expected " .. tostring(expected) ..
     ", got " .. tostring(actual) .. ")")
end

local function fails(input, name)
  local success, err = pcall(json.decode, input)
  ok(not success, name .. " raises")
  ok(type(err) == "string" and
     err:find("json decode error at byte %d+:", nil) ~= nil,
     name .. " error carries byte position (got: " .. tostring(err) .. ")")
end

local function bytes(s)
  local t = {}
  for i = 1, #s do t[#t + 1] = string.byte(s, i) end
  return table.concat(t, ",")
end

-- ---------------------------------------------------------------------------
-- Realistic `playr find --list --json` payload: one magnet match, one
-- archive match with identifier and explicit nulls (see hits_json in
-- src/run.rs).
-- ---------------------------------------------------------------------------
local find_json = [[{"query":"Sintel","season":null,"episode":null,"matches":[{"index":1,"title":"Sintel 2010 1080p BluRay x264-GROUP","describe":"Sintel (2010) 1080p BluRay x264","episode_title":null,"year":2010,"season":null,"episode":null,"episode_end":null,"is_pack":false,"quality":"1080p","seeds":42,"downloads":1234,"source":"magnet","engine":"Knaben","magnet":"magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sintel+2010+1080p","page_url":null,"identifier":null},{"index":2,"title":"Sintel (2010)","describe":"Sintel (2010)","episode_title":null,"year":2010,"season":null,"episode":null,"episode_end":null,"is_pack":false,"quality":null,"seeds":null,"downloads":null,"source":"archive","engine":"Archive","magnet":null,"page_url":null,"identifier":"sintel-2010"}]}]]

local find = json.decode(find_json)
eq(find.query, "Sintel", "find: query")
ok(find.season == json.null, "find: season is json.null")
ok(find.episode == json.null, "find: episode is json.null")
eq(#find.matches, 2, "find: two matches")

local m1 = find.matches[1]
eq(m1.index, 1, "find m1: index")
eq(m1.title, "Sintel 2010 1080p BluRay x264-GROUP", "find m1: title")
eq(m1.year, 2010, "find m1: year")
eq(m1.quality, "1080p", "find m1: quality")
eq(m1.seeds, 42, "find m1: seeds")
eq(m1.downloads, 1234, "find m1: downloads")
eq(m1.is_pack, false, "find m1: is_pack false")
eq(m1.source, "magnet", "find m1: source magnet")
eq(m1.engine, "Knaben", "find m1: engine")
eq(m1.magnet,
   "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sintel+2010+1080p",
   "find m1: magnet URI")
ok(m1.page_url == json.null, "find m1: page_url null")
ok(m1.identifier == json.null, "find m1: identifier null")
ok(m1.episode_title == json.null, "find m1: episode_title null")

local m2 = find.matches[2]
eq(m2.index, 2, "find m2: index")
eq(m2.source, "archive", "find m2: source archive")
eq(m2.engine, "Archive", "find m2: engine Archive")
eq(m2.identifier, "sintel-2010", "find m2: identifier")
ok(m2.magnet == json.null, "find m2: magnet null")
ok(m2.page_url == json.null, "find m2: page_url null")
ok(m2.quality == json.null, "find m2: quality null")
ok(m2.seeds == json.null, "find m2: seeds null")

-- ---------------------------------------------------------------------------
-- Realistic `playr history --json` payload: an episode entry with
-- season/episode/position_secs and a movie entry with nulls (see
-- history_json in src/run.rs).
-- ---------------------------------------------------------------------------
local history_json = [[{"entries":[{"title":"Dark","kind":"episode","season":2,"episode":5,"played_at":1700000060,"position_secs":754},{"title":"Sintel","kind":"movie","season":null,"episode":null,"played_at":1700000000,"position_secs":null}]}]]

local history = json.decode(history_json)
eq(#history.entries, 2, "history: two entries")

local e1 = history.entries[1]
eq(e1.title, "Dark", "history e1: title")
eq(e1.kind, "episode", "history e1: kind episode")
eq(e1.season, 2, "history e1: season")
eq(e1.episode, 5, "history e1: episode")
eq(e1.position_secs, 754, "history e1: position_secs")
eq(e1.played_at, 1700000060, "history e1: played_at")

local e2 = history.entries[2]
eq(e2.title, "Sintel", "history e2: title")
eq(e2.kind, "movie", "history e2: kind movie")
ok(e2.season == json.null, "history e2: season null")
ok(e2.episode == json.null, "history e2: episode null")
ok(e2.position_secs == json.null, "history e2: position_secs null")

-- ---------------------------------------------------------------------------
-- String escapes and \u decoding to UTF-8 bytes.
-- ---------------------------------------------------------------------------
eq(json.decode('"a\\"b"'), 'a"b', "escape: quote")
eq(json.decode('"a\\\\b"'), "a\\b", "escape: backslash")
eq(json.decode('"a\\/b"'), "a/b", "escape: solidus")
eq(json.decode('"a\\bb"'), "a\bb", "escape: backspace")
eq(json.decode('"a\\fb"'), "a\fb", "escape: formfeed")
eq(json.decode('"a\\nb"'), "a\nb", "escape: newline")
eq(json.decode('"a\\rb"'), "a\rb", "escape: carriage return")
eq(json.decode('"a\\tb"'), "a\tb", "escape: tab")

local e_acute = json.decode('"\\u00e9"')
eq(e_acute, "é", "escape: \\u00e9 is é")
eq(bytes(e_acute), "195,169", "escape: \\u00e9 UTF-8 bytes C3 A9")

local emoji = json.decode('"\\ud83d\\ude00"')
eq(bytes(emoji), "240,159,152,128",
   "escape: surrogate pair \\ud83d\\ude00 UTF-8 bytes F0 9F 98 80")
eq(#emoji, 4, "escape: surrogate pair is one 4-byte character")

eq(json.decode('"\\u0041\\u00df\\u20ac"'), "Aß€",
   "escape: \\u BMP 1/2/3-byte characters")

-- ---------------------------------------------------------------------------
-- Numbers.
-- ---------------------------------------------------------------------------
eq(json.decode("0"), 0, "number: 0")
eq(json.decode("-3"), -3, "number: -3")
eq(json.decode("1080"), 1080, "number: 1080")
eq(json.decode("3.14"), 3.14, "number: 3.14")
eq(json.decode("1e3"), 1e3, "number: 1e3")
eq(json.decode("[0,-3,1080,3.14,1e3,-1.5E-2]")[6], -0.015,
   "number: signed exponent in array")

-- ---------------------------------------------------------------------------
-- Structures: empty, nested, top-level scalars, whitespace.
-- ---------------------------------------------------------------------------
local empty_obj = json.decode("{}")
ok(type(empty_obj) == "table" and next(empty_obj) == nil,
   "structure: empty object")
local empty_arr = json.decode("[]")
ok(type(empty_arr) == "table" and next(empty_arr) == nil,
   "structure: empty array")

local nested = json.decode('{"a":{"b":[1,{"c":null},true,false],"d":[]},"e":"x"}')
eq(nested.a.b[1], 1, "structure: nested array element")
ok(nested.a.b[2].c == json.null, "structure: nested null")
eq(nested.a.b[3], true, "structure: true")
eq(nested.a.b[4], false, "structure: false")
ok(type(nested.a.d) == "table" and next(nested.a.d) == nil,
   "structure: nested empty array")
eq(nested.e, "x", "structure: sibling key after nested object")

ok(json.decode("null") == json.null, "structure: top-level null")
eq(json.decode("true"), true, "structure: top-level true")
eq(json.decode("false"), false, "structure: top-level false")
eq(json.decode('"plain"'), "plain", "structure: top-level string")
eq(json.decode('  {  "a"  :  [ 1 , 2 ] }  ').a[2], 2,
   "structure: insignificant whitespace tolerated")

-- json.null is a dedicated empty table, identical across decodes.
ok(type(json.null) == "table" and next(json.null) == nil,
   "sentinel: json.null is an empty table")
ok(json.decode("[null,null]")[1] == json.decode("null"),
   "sentinel: identity stable across decodes")

-- ---------------------------------------------------------------------------
-- Invalid inputs must raise (via pcall the caller sees failure).
-- ---------------------------------------------------------------------------
fails('{"a":1} trailing', "invalid: trailing garbage")
fails('"unterminated', "invalid: unterminated string")
fails('"bad \\x escape"', "invalid: bad escape \\x")
fails('{"a":1 "b":2}', "invalid: missing comma in object")
fails('[1 2]', "invalid: missing comma in array")
fails('"\\ud83d alone"', "invalid: lone high surrogate")
fails('"\\ude00 alone"', "invalid: lone low surrogate")
fails('"\\ud83d\\u0041"', "invalid: high surrogate + non-low escape")
fails("", "invalid: empty input")
fails("[1,]", "invalid: trailing comma in array")
fails('{"a":}', "invalid: missing value in object")
fails("01", "invalid: leading zero followed by digit is trailing garbage")
fails("1.", "invalid: decimal point without digit")
fails("nul", "invalid: truncated literal")

print("ok - all " .. count .. " assertions passed")
