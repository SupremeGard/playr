-- test_extension.lua -- standalone tests for playr.lua (VLC extension).
--
-- Run from the repo root:
--   lua5.1 packaging/vlc/test_extension.lua
--   luajit packaging/vlc/test_extension.lua
--
-- Loads playr.lua via dofile with no `vlc` global (the guarded
-- registration must stay inert) and exercises the pure helpers in
-- the returned module table M. Prints one "ok" line per assertion;
-- any failure raises via assert() and exits nonzero.

local script = (arg and arg[0]) or "packaging/vlc/test_extension.lua"
local dir = script:match("^(.*)/[^/]*$") or "."

vlc = nil -- load without VLC, exactly like the test harness contract
local M = dofile(dir .. "/playr.lua")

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

local function eq_array(actual, expected, name)
  local same = type(actual) == "table" and #actual == #expected
  if same then
    for i = 1, #expected do
      if actual[i] ~= expected[i] then same = false; break end
    end
  end
  local function show(t)
    if type(t) ~= "table" then return tostring(t) end
    local parts = {}
    for i = 1, #t do parts[#parts + 1] = tostring(t[i]) end
    return "{" .. table.concat(parts, ", ") .. "}"
  end
  ok(same, name .. " (expected " .. show(expected) ..
     ", got " .. show(actual) .. ")")
end

ok(type(M) == "table", "dofile returns module table M with vlc=nil")
eq(activate, nil, "no VLC globals registered when vlc is nil (activate)")
ok(type(descriptor) == "function" and descriptor() == M.DESCRIPTOR,
   "descriptor() defined even without vlc (scan contexts)")
eq(M.DESCRIPTOR.shortdesc, "playr search", "descriptor shortdesc is the menu label")

-- ---------------------------------------------------------------------------
-- Embedded JSON decoder (M.json)
-- ---------------------------------------------------------------------------

ok(type(M.json) == "table" and type(M.json.decode) == "function",
   "embedded decoder exposed as M.json")
local sample = M.json.decode(
  '{"query":"sintel","season":null,"matches":[{"index":1,"seeds":42}]}')
eq(sample.query, "sintel", "embedded decoder: query string")
ok(sample.season == M.json.null, "embedded decoder: null sentinel identity")
eq(sample.matches[1].seeds, 42, "embedded decoder: number in array object")
ok(M.json.decode("[null]")[1] == M.json.null,
   "embedded decoder: null identity stable")

-- ---------------------------------------------------------------------------
-- Shell quoting
-- ---------------------------------------------------------------------------

eq(M.shell_quote("sintel"), "'sintel'", "shell_quote: plain word")
eq(M.shell_quote("sintel 2010"), "'sintel 2010'", "shell_quote: spaces")
eq(M.shell_quote(""), "''", "shell_quote: empty string")
eq(M.shell_quote("o'clock"), "'o'\\''clock'", "shell_quote: embedded single quote")
eq(M.shell_quote("café ☃"), "'café ☃'", "shell_quote: UTF-8 bytes pass through")
eq(M.shell_quote("a'b'c"), "'a'\\''b'\\''c'", "shell_quote: multiple quotes")
eq(M.command_string("playr", { "find", "sintel", "--list" }),
   "'playr' 'find' 'sintel' '--list'", "command_string: binary + args quoted")
eq(M.command_string("/opt/my bin/playr", { "--next" }),
   "'/opt/my bin/playr' '--next'", "command_string: binary path with space")
eq(M.detached_string("playr", { "--next" }),
   "'playr' '--next' >/dev/null 2>&1 &", "detached_string: background suffix")

-- ---------------------------------------------------------------------------
-- Binary resolution precedence (injectable env/dir)
-- ---------------------------------------------------------------------------

local function always(path) return true end
local function never(path) return false end

eq(M.resolve_playr({ env = { PLAYR_BIN = "/custom/playr" },
                     dir = "/sibling", exists = always }),
   "/custom/playr", "resolve: PLAYR_BIN env beats sibling dir")
eq(M.resolve_playr({ env = { PLAYR_BIN = "" },
                     dir = "/sibling", exists = always }),
   "/sibling/playr", "resolve: empty env falls through to sibling")
eq(M.resolve_playr({ env = {}, dir = "/sibling/", exists = always }),
   "/sibling/playr", "resolve: trailing-slash dir joins cleanly")
eq(M.resolve_playr({ env = {}, dir = "/sibling", exists = never }),
   "playr", "resolve: missing sibling falls back to PATH name")
eq(M.resolve_playr({ env = {} }), "playr", "resolve: no env/dir -> PATH name")
eq(M.resolve_playr({ env = function(name)
       if name == "PLAYR_BIN" then return "/fn/playr" end
     end }),
   "/fn/playr", "resolve: env as function")

-- ---------------------------------------------------------------------------
-- Control fields and validation (parity with the former egui front-end)
-- ---------------------------------------------------------------------------

eq(M.parse_optional_field("", "Season"), nil, "field: empty is unset")
eq(M.parse_optional_field("0", "Season"), nil, "field: 0 is unset")
eq(M.parse_optional_field(" 3 ", "Season"), 3, "field: trimmed number parses")
local bad, bad_err = M.parse_optional_field("two", "Season")
eq(bad, nil, "field: non-numeric rejected")
ok(type(bad_err) == "string" and bad_err:find("Season must be a number", 1, true),
   "field: non-numeric error names the field")
eq(M.parse_optional_field("-1", "Season"), nil, "field: negative rejected")

eq(M.parse_quality_field("720p"), 720, "quality field: trailing p accepted")
eq(M.parse_quality_field("1080"), 1080, "quality field: bare number")
eq(M.parse_quality_field(""), nil, "quality field: empty is unset")
eq(M.parse_quality_field("0"), nil, "quality field: 0 is unset")
eq((M.parse_quality_field("hd")), nil, "quality field: junk rejected")

eq(M.validate_params({}), true, "validate: empty params ok")
eq(M.validate_params({ season = 1, episode = 2 }), true,
   "validate: episode with season ok")
local vok, verr = M.validate_params({ episode = 2 })
eq(vok, nil, "validate: episode without season rejected")
ok(type(verr) == "string" and verr:find("Episode needs a season", 1, true),
   "validate: episode-without-season error message")

local params, perr = M.params_from_fields("720p", "1", "2")
ok(params ~= nil, "params_from_fields: valid triple parses")
eq(params and params.quality, 720, "params_from_fields: quality")
eq(params and params.season, 1, "params_from_fields: season")
eq(params and params.episode, 2, "params_from_fields: episode")
local p2 = M.params_from_fields("", "0", "")
ok(p2 ~= nil and p2.quality == nil and p2.season == nil and p2.episode == nil,
   "params_from_fields: empty/0 all unset")
local p3, p3err = M.params_from_fields("", "", "2")
eq(p3, nil, "params_from_fields: episode without season rejected")
ok(type(p3err) == "string" and p3err:find("Episode needs a season", 1, true),
   "params_from_fields: rejection carries the GUI error")

-- ---------------------------------------------------------------------------
-- Command builders: args arrays
-- ---------------------------------------------------------------------------

eq_array(M.search_args("sintel"), { "find", "sintel", "--list", "--json" },
         "search_args: bare")
eq_array(M.search_args("show", { quality = 720, season = 1, episode = 2 }),
         { "find", "show", "--list", "--json",
           "--quality", "720", "--season", "1", "--episode", "2" },
         "search_args: all controls")
eq_array(M.search_args("show", { season = 3 }),
         { "find", "show", "--list", "--json", "--season", "3" },
         "search_args: only set controls included")
eq_array(M.play_args("show", 4), { "find", "show", "--pick", "4" },
         "play_args: bare")
eq_array(M.play_args("show", 4, { quality = 1080 }),
         { "find", "show", "--pick", "4", "--quality", "1080" },
         "play_args: quality control")
eq_array(M.print_url_args("show", 2, { season = 1, episode = 2 }),
         { "find", "show", "--pick", "2", "--print-url",
           "--season", "1", "--episode", "2" },
         "print_url_args: --print-url before controls")
eq_array(M.serve_find_args("show", 2, { quality = 720 }),
         { "find", "show", "--serve-find", "--pick", "2", "--quality", "720" },
         "serve_find_args: find subcommand flag then pick")
eq_array(M.serve_args("magnet:?xt=urn:btih:abc"),
         { "--serve", "magnet:?xt=urn:btih:abc" }, "serve_args: magnet")
eq((M.serve_args("")), nil, "serve_args: empty magnet rejected")
eq_array(M.history_args(), { "history", "--json" }, "history_args")
eq_array(M.next_args(), { "--next" }, "next_args")
eq_array(M.continue_args(), { "--continue" }, "continue_args")
eq_array(M.history_play_args({ title = "Sintel", kind = "movie" }),
         { "Sintel" }, "history_play_args: movie plays title direct")
eq_array(M.history_play_args(
           { title = "Dark", kind = "episode", season = 2, episode = 5 }),
         { "find", "Dark", "--season", "2", "--episode", "5" },
         "history_play_args: episode uses find + season/episode")
eq_array(M.history_play_args(
           { title = "Dark", kind = "episode", episode = 5 }),
         { "Dark" }, "history_play_args: episode missing season falls back")

local rej, rej_err = M.search_args("show", { episode = 2 })
eq(rej, nil, "search_args: episode without season rejected (no spawn args)")
ok(type(rej_err) == "string", "search_args: rejection carries error")
eq((M.play_args("show", 1, { episode = 2 })), nil,
   "play_args: episode without season rejected")
eq((M.serve_find_args("show", 1, { episode = 2 })), nil,
   "serve_find_args: episode without season rejected")

-- ---------------------------------------------------------------------------
-- Command builders: final shell strings
-- ---------------------------------------------------------------------------

eq(M.search_command("playr", "sintel"),
   "'playr' 'find' 'sintel' '--list' '--json'",
   "search_command: bare string")
eq(M.search_command("playr", "o'clock show", { quality = 720, season = 1, episode = 2 }),
   "'playr' 'find' 'o'\\''clock show' '--list' '--json' '--quality' '720' '--season' '1' '--episode' '2'",
   "search_command: controls + quote escaping")
eq(M.search_command("/x/playr", "show", { season = 3 }),
   "'/x/playr' 'find' 'show' '--list' '--json' '--season' '3'",
   "search_command: custom binary + partial controls")
local sc, sc_err = M.search_command("playr", "show", { episode = 2 })
eq(sc, nil, "search_command: episode without season rejected")
ok(type(sc_err) == "string", "search_command: rejection carries error")

eq(M.play_command("playr", "show", 4),
   "'playr' 'find' 'show' '--pick' '4'", "play_command: string")
eq(M.print_url_command("playr", "show", 2),
   "'playr' 'find' 'show' '--pick' '2' '--print-url'",
   "print_url_command: string")
eq(M.serve_find_command("playr", "show", 2, { quality = 720 }),
   "'playr' 'find' 'show' '--serve-find' '--pick' '2' '--quality' '720'",
   "serve_find_command: string")
eq(M.serve_command("playr", "magnet:?xt=urn:btih:abc&dn=a b"),
   "'playr' '--serve' 'magnet:?xt=urn:btih:abc&dn=a b'",
   "serve_command: magnet quoted as one word")
eq(M.history_command("playr"), "'playr' 'history' '--json'",
   "history_command: string")
eq(M.next_command("playr"), "'playr' '--next'", "next_command: string")
eq(M.continue_command("playr"), "'playr' '--continue'",
   "continue_command: string")
eq(M.history_play_command("playr",
     { title = "Dark", kind = "episode", season = 2, episode = 5 }),
   "'playr' 'find' 'Dark' '--season' '2' '--episode' '5'",
   "history_play_command: episode string")
eq(M.detach_find_command("playr", "show", 4),
   "'playr' 'find' 'show' '--pick' '4' >/dev/null 2>&1 &",
   "detach_find_command: detached fallback string")
eq((M.detach_find_command("playr", "show", 4, { episode = 2 })), nil,
   "detach_find_command: episode without season rejected")

eq(M.kill_command(4242), "kill 4242", "kill_command: valid pid")
eq((M.kill_command(0)), nil, "kill_command: zero rejected")
eq((M.kill_command("abc")), nil, "kill_command: non-numeric rejected")
eq((M.kill_command(1.5)), nil, "kill_command: fractional rejected")

-- Exit-code normalization across Lua popen:close() shapes.
eq(M.normalize_exit(2), 2, "normalize_exit: bare exit code")
eq(M.normalize_exit(512), 2, "normalize_exit: POSIX wait status shifted")
eq(M.normalize_exit(true), 0, "normalize_exit: Lua 5.1 true means closed-ok")
eq(M.normalize_exit(nil, "exit", 2), 2, "normalize_exit: 5.2+ exit triple")
eq(M.normalize_exit(false, "exit", 1), 1, "normalize_exit: false + exit code")
eq(M.normalize_exit(nil), nil, "normalize_exit: unknown shape -> nil")

-- ---------------------------------------------------------------------------
-- Search response parsing -> rows
-- ---------------------------------------------------------------------------

local find_json = [[{"query":"sintel","season":null,"episode":null,"matches":[{"index":1,"title":"Sintel 2010 1080p","describe":"Sintel (2010) [720p]","episode_title":"Director's cut","year":2010,"season":null,"episode":null,"episode_end":null,"is_pack":false,"quality":720,"seeds":34,"downloads":10,"source":"magnet","engine":"YTS","magnet":"magnet:?xt=urn:btih:abc","page_url":null,"identifier":null},{"index":2,"title":"Sintel (2010)","describe":"Sintel (2010)","episode_title":null,"year":2010,"season":null,"episode":null,"episode_end":null,"is_pack":false,"quality":null,"seeds":null,"downloads":null,"source":"archive","engine":"Archive","magnet":null,"page_url":null,"identifier":"sintel-2010"},{"index":3,"title":"Dark S02E05","describe":"Dark S02E05 720p","episode_title":"Pilot","year":null,"season":2,"episode":5,"episode_end":null,"is_pack":true,"quality":null,"seeds":7,"downloads":0,"source":"page","engine":"Knaben","magnet":null,"page_url":"https://example.invalid/page","identifier":null}]}]]

local resp, rerr = M.parse_search(find_json)
ok(resp ~= nil, "parse_search: sample parses (" .. tostring(rerr) .. ")")
eq(resp.query, "sintel", "parse_search: query")
eq(resp.season, nil, "parse_search: null season -> nil")
eq(#resp.matches, 3, "parse_search: three rows")

local r1 = resp.matches[1]
eq(r1.index, 1, "row1: index")
eq(r1.describe, "Sintel (2010) [720p]", "row1: describe")
eq(r1.episode_title, "Director's cut", "row1: episode_title")
eq(r1.engine, "YTS", "row1: engine")
eq(r1.quality, 720, "row1: quality")
eq(r1.seeds, 34, "row1: seeds")
eq(r1.source, "magnet", "row1: source")
eq(r1.magnet, "magnet:?xt=urn:btih:abc", "row1: magnet")
eq(r1.year, 2010, "row1: year")
eq(r1.is_pack, false, "row1: is_pack")

local r2 = resp.matches[2]
eq(r2.source, "archive", "row2: source archive")
eq(r2.identifier, "sintel-2010", "row2: identifier")
eq(r2.quality, nil, "row2: null quality -> nil")
eq(r2.seeds, 0, "row2: null seeds -> 0")
eq(r2.episode_title, nil, "row2: null episode_title -> nil")

local r3 = resp.matches[3]
eq(r3.source, "page", "row3: source page")
eq(r3.page_url, "https://example.invalid/page", "row3: page_url")
eq(r3.season, 2, "row3: season")
eq(r3.episode, 5, "row3: episode")
eq(r3.is_pack, true, "row3: is_pack")

local minimal = M.parse_search('{"query":"x","matches":[{"index":3,"source":"page"}]}')
eq(minimal.matches[1].title, "", "parse_search: missing title defaults empty")
eq(minimal.matches[1].describe, "", "parse_search: missing describe falls back to title")
eq(minimal.matches[1].seeds, 0, "parse_search: missing seeds defaults 0")

eq((M.parse_search("not json")), nil, "parse_search: invalid JSON rejected")
local nomatch, nomatch_err = M.parse_search('{"query":"x"}')
eq(nomatch, nil, "parse_search: missing matches rejected")
ok(type(nomatch_err) == "string"
   and nomatch_err:find("matches", 1, true) ~= nil,
   "parse_search: missing-matches error names the field")

-- ---------------------------------------------------------------------------
-- Row text
-- ---------------------------------------------------------------------------

eq(M.primary_text(r1), 'Sintel (2010) [720p] — "Director\'s cut"',
   "primary_text: describe + quoted episode title")
eq(M.primary_text(r2), "Sintel (2010)", "primary_text: describe alone")
eq(M.secondary_text(r1), "YTS · 720p · seeds 34",
   "secondary_text: engine + quality + seeds")
eq(M.secondary_text(r2), "Archive · sintel-2010 · seeds 0",
   "secondary_text: archive identifier included")
eq(M.secondary_text({ source = "magnet", seeds = 9 }), "seeds 9",
   "secondary_text: bare row is seeds only")

-- ---------------------------------------------------------------------------
-- History parsing + row text
-- ---------------------------------------------------------------------------

local hist_json = [[{"entries":[{"title":"Dark","kind":"episode","season":2,"episode":5,"played_at":1700000060,"position_secs":754},{"title":"Sintel","kind":"movie","season":null,"episode":null,"played_at":1700000000,"position_secs":null}]}]]
local entries, herr = M.parse_history(hist_json)
ok(entries ~= nil, "parse_history: sample parses (" .. tostring(herr) .. ")")
eq(#entries, 2, "parse_history: two entries")
eq(entries[1].title, "Dark", "history1: title")
eq(entries[1].kind, "episode", "history1: kind")
eq(entries[1].season, 2, "history1: season")
eq(entries[1].episode, 5, "history1: episode")
eq(entries[1].position_secs, 754, "history1: position_secs")
eq(entries[2].kind, "movie", "history2: kind movie")
eq(entries[2].season, nil, "history2: null season -> nil")
eq(entries[2].position_secs, nil, "history2: null position -> nil")

eq((M.parse_history("nope")), nil, "parse_history: invalid JSON rejected")
eq((M.parse_history('{"query":"x"}')), nil,
   "parse_history: missing entries rejected")

eq(M.format_position(0), "0:00:00", "format_position: zero")
eq(M.format_position(3661), "1:01:01", "format_position: h:mm:ss")
eq(M.history_row_text(entries[1]), "Dark S02E05 · 0:12:34",
   "history_row_text: episode with position")
eq(M.history_row_text(entries[2]), "Sintel · —",
   "history_row_text: movie without position")

-- ---------------------------------------------------------------------------
-- Serve / print-url response parsing
-- ---------------------------------------------------------------------------

local served = M.parse_serve_response("http://127.0.0.1:49152/stream\nPID 4242\n")
ok(served ~= nil, "parse_serve_response: blob parses")
eq(served.url, "http://127.0.0.1:49152/stream", "serve: URL line 1")
eq(served.pid, 4242, "serve: PID line 2")

local served2 = M.parse_serve_response("http://127.0.0.1:49152/s", "PID 77")
ok(served2 ~= nil, "parse_serve_response: two-line form parses")
eq(served2.pid, 77, "serve: two-arg pid")

eq((M.parse_serve_response("")), nil, "serve: empty response rejected")
eq((M.parse_serve_response("http://x/stream\n")), nil,
   "serve: missing PID line rejected")
eq((M.parse_serve_response("http://x/stream\nPID abc")), nil,
   "serve: non-numeric PID rejected")
eq((M.parse_serve_response("\nPID 7")), nil, "serve: blank URL rejected")
local _, serr = M.parse_serve_response("http://x/stream\n")
ok(type(serr) == "string" and serr:find("PID", 1, true) ~= nil,
   "serve: malformed PID error names the line")

eq(M.parse_print_url("https://example.invalid/movie.mkv\n"),
   "https://example.invalid/movie.mkv", "parse_print_url: URL line")
eq(M.parse_print_url("\nhttps://example.invalid/a\n"),
   "https://example.invalid/a", "parse_print_url: skips blank lines")
eq((M.parse_print_url("")), nil, "parse_print_url: empty rejected")

-- ---------------------------------------------------------------------------
-- Play dispatch decisions per source kind
-- ---------------------------------------------------------------------------

local a_archive = M.decide_play(r2)
eq(a_archive.kind, "print-url", "decide: archive -> print-url")
eq(a_archive.index, 2, "decide: archive carries index")

local a_magnet = M.decide_play(r1)
eq(a_magnet.kind, "serve-magnet", "decide: magnet+URI -> serve-magnet")
eq(a_magnet.magnet, "magnet:?xt=urn:btih:abc", "decide: magnet URI carried")

local a_magnet_no_uri = M.decide_play(
  { index = 5, source = "magnet", magnet = nil })
eq(a_magnet_no_uri.kind, "serve-find", "decide: magnet without URI -> serve-find")

local a_magnet_null = M.decide_play(
  M.parse_search('{"matches":[{"index":1,"source":"magnet","magnet":null}]}')
    .matches[1])
eq(a_magnet_null.kind, "serve-find",
   "decide: magnet with JSON null URI -> serve-find")

local a_page = M.decide_play(r3)
eq(a_page.kind, "serve-find", "decide: page -> serve-find")
eq(a_page.index, 3, "decide: page carries index")

eq(M.decide_play({ index = 9, source = "mystery" }).kind, "detach",
   "decide: unknown source -> detach fallback")
eq(M.decide_play({ index = 9 }).kind, "detach",
   "decide: missing source -> detach fallback")
local no_row, no_row_err = M.decide_play(nil)
eq(no_row, nil, "decide: nil match rejected")
ok(type(no_row_err) == "string", "decide: nil match carries error")

-- ---------------------------------------------------------------------------
-- Selection polling helper
-- ---------------------------------------------------------------------------

eq(M.pick_selection({ [2] = "b", [1] = "a" }), 1,
   "pick_selection: lowest numeric id wins")
eq(M.pick_selection({}), nil, "pick_selection: empty selection -> nil")
eq(M.pick_selection(nil), nil, "pick_selection: nil table -> nil")
eq(M.pick_selection({ ["3"] = "c" }), 3, "pick_selection: string id coerced")

print("ok - all " .. count .. " assertions passed")
