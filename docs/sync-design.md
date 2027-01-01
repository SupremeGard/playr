# ADR: Optional device synchronization for playr/Vistora state

- **Status:** Proposed (design only — no implementation in this round)
- **Date:** 2026-12-14
- **Scope:** playr (Rust core) + Vistora (GPUI front-end)
- **Related:** backup envelope v2 export (`crates/playr/src/backup.rs`, import accepts v1
  and v2), history format v1 (`crates/playr/src/history.rs`), roadmap issue #1

## 1. Context

All user state today lives in single-machine JSON files under the state
home (`history.json`, `vistora-settings.json`, `vistora-watchlist.json`,
`vistora-search-recents.json`, `vistora-command-recents.json`,
`vistora-collections.json`, `vistora-ratings.json`, per-profile `profile.json`
metadata under `profiles/<slug>/`). The only transfer mechanism is the manual,
versioned backup file (envelope v2 export accepting v1/v2 imports:
export/import replaces whole sections, no merge, no device identity, no
tombstones).

Users with two machines (desktop + laptop) currently re-create state by
hand or shuttle backup files. Any synchronization must preserve every
existing guarantee: fail-closed moderation (canonical-global, never
per-device or per-profile), backup secret-stripping, atomic state
writes, per-profile isolation, and the rule that playback paths never
depend on the network.

## 2. Goals / non-goals

**Goals**

- Optional, explicit opt-in synchronization of user state between the
  user's own devices.
- Self-hostable endpoint as a first-class option; no mandatory cloud
  service, no account required to use playr/Vistora at all.
- Safe offline operation: sync failure never blocks or corrupts local
  use; local files remain the source of truth on each device.
- Versioned protocol converging with the existing backup envelope, so
  sync and backup share validation and secret-stripping code.
- No private data leaves a device without the owner's explicit,
  per-profile consent.

**Non-goals**

- Syncing media files themselves (library contents stay local; only
  metadata/state syncs).
- Syncing artwork caches, tool binaries, TVMaze episode caches, or
  temp files (machine-local by design today).
- Real-time collaboration, shared accounts, or multi-user profiles.
- Syncing secrets (see §4 — credentials are stripped, not synced).
- Any coupling to the playback path: sync never runs inside
  play/serve/download flows.

## 3. Synchronized data inventory

| Data | File today | Sync? | Notes |
|---|---|---|---|
| Watch history (incl. resume, completion, play counts) | `history.json` | Yes | Most sensitive data we hold; see §6 |
| Watchlist | `vistora-watchlist.json` | Yes | Union merge + tombstones |
| Collections (names, order, members) | `vistora-collections.json` | Yes | Per-collection ordering, LWW |
| Ratings (like/dislike) | `vistora-ratings.json` | Yes | Per-title LWW |
| Search recents | `vistora-search-recents.json` | Yes | Union, MRU order by timestamp |
| Command-palette recents | `vistora-command-recents.json` | Yes | Same as search recents |
| Settings (non-secret fields) | `vistora-settings.json` | Yes, allowlisted fields only | §4 |
| Profile metadata (display name, avatar) | `profile.json` | Yes | `pin_phc` excluded (§4) |
| Blocked-sources denylist, moderation reports | canonical state dir | **No** | Machine-admin data; deliberately local and global |
| Artwork/tools/TVMaze caches, temp dirs | cache/temp | **No** | Rebuildable machine-local data |
| Library index | `vistora-library-index.json` | **No** | Derived from local files; meaningless elsewhere |

## 4. Secrets: never synced

Three fields are credentials or credential-equivalent and are excluded
by construction, reusing the backup strip rules:

- `tmdb_api_key` in settings ( already stripped from backups).
- `pin_phc` in profile metadata (Argon2id PHC string; profile metadata
  enters backups in envelope v2, with PIN material stripped). A PIN set on
  one device does **not** unlock the profile on another; each device sets its
  own.
- Any future token minted for the sync endpoint itself (device
  credential — §5) never appears in synced payloads.

Enforcement: the sync serializer builds payloads from an explicit
per-file **allowlist** of fields (not a denylist), and a regression
test asserts known secret strings never appear in serialized payloads
(mirroring the backup tests). Denylist approaches are rejected: a new
secret field would leak by default.

## 5. Architecture sketch

### 5.1 Principles

1. **Opt-in per profile, per device.** Sync is off by default. Enabling
   it is an explicit Settings action per profile; the consent state is
   stored locally (`sync_enabled`, endpoint URL, device id) in a
   machine-local file that is itself never synced (sync config must
   not propagate).
2. **Local files stay authoritative.** Sync exchanges versioned
   envelopes; merge results are written through the existing atomic
   writers. There is no sync-only storage format.
3. **Manual/push-pull first.** MVP is explicit user-triggered
   push/pull; automatic sync on launch is a later phase (§9).
4. **No playback coupling.** Sync runs as a background task from
   launch/settings actions only — never from play/serve/download code
   paths (mirrors the library-scan background-task conventions).

### 5.2 Endpoint and transport

- HTTPS only (TLS ≥1.2), using the existing rustls configuration —
  no plaintext mode, no verify-off, ever.
- The server is a dumb envelope store: it accepts, versions, and
  serves opaque per-profile blobs keyed by an opaque sync id. It does
  **not** parse the envelope (keeps the server trivially self-hostable
  and keeps playr's moderation/validation rules server-independent).
- Authentication: per-device bearer token (generated on first enable,
  shown once, stored in the machine-local config file with `0600`
  permissions) or, later, device keypairs. Token-over-TLS is the MVP;
  the protocol must not preclude upgrading to signed requests.
- Client-side (end-to-end) encryption of envelopes is a **phase-2
  decision** (§10): the envelope format reserves an `encryption`
  field now so blobs can become ciphertext without a format break.
  Until then, the self-hosted server operator is trusted with
  plaintext state — this limitation is stated in the UI and in this
  ADR, not hidden.

### 5.3 Envelope

Sync reuses the backup envelope shape
(`{app, version, created_at, sections…}`) extended additively:

```json
{
  "app": "playr",
  "version": 3,
  "created_at": 1765…,
  "device_id": "…",
  "profile": "alice",
  "sections": { "history": {…}, "watchlist": […], "settings": {…} },
  "tombstones": { "watchlist": [{"id": "…", "deleted_at": 1765…}] },
  "encryption": null
}
```

`version: 3` distinguishes sync envelopes from backup files (backup
exports v2 and imports v1/v2); the section validators and
secret-stripping from `crates/playr/src/backup.rs` are
shared. Profile slug travels in the envelope (enabling per-profile
opt-in server-side) and is validated with the same strict slug rules
as local paths — an envelope can never name a slug that escapes the
profile slot.

### 5.4 Merge / conflict rules (deterministic, per entity)

All rules are total functions of (local, remote) → merged, pure and
unit-testable without network, in the same style as the recommender
and stats aggregation.

- **History** (key = the existing dedup key: normalized title, kind,
  season, episode): union of keys. For a shared key:
  `played_at` = max; resume `position_secs` from the entry with the
  latest `played_at`; `watched_secs` = max (accumulated counters are
  per-device sums in reality, but max is the safe, monotonic choice
  that never double-counts after repeated merges — documented
  trade-off); `play_count` = max; `duration_secs` = latest non-null;
  `completed` = OR (once completed anywhere, completed everywhere).
  This extends the existing latest-`played_at`-wins rule in
  `History::record` rather than replacing it.
- **Watchlist / ratings**: union by id (ratings by title key as today).
  Deletes propagate via tombstones `{id, deleted_at}` retained ≥90 days:
  an id present on one side and tombstoned on the other stays deleted
  iff `deleted_at` > the surviving copy's `updated_at` (watchlist
  gains an `updated_at` field additively, or tombstone comparison
  falls back to `created_at`-less LWW by envelope time — to be pinned
  in the implementation spec). Ratings conflict (like vs dislike):
  latest `updated_at` wins.
- **Collections**: whole-collection LWW by a new `updated_at` field;
  membership/order taken from the winning copy wholesale (per-member
  merge would need vector clocks for marginal benefit). Deletes via
  collection tombstones, same retention.
- **Settings (allowlisted fields)**: per-field LWW. Each synced field
  carries its last-modified timestamp in the envelope sidecar
  (`settings_field_times`), so independent edits on two devices merge
  instead of clobbering. Fields without timestamps (legacy) fall back
  to envelope-time LWW.
- **Recents** (search + palette): union, ordered by recorded
  timestamp desc, capped at existing bounds (20 / 10).
- **Profile metadata** (display name, avatar): whole-record LWW by
  `updated_at`. Slug itself is identity and never changes via sync.

Clock skew: `played_at`/`updated_at` come from device clocks; rules
above degrade gracefully (worst case: a stale resume position wins
once). No attempt is made to solve distributed-clock consensus.

### 5.5 Sync flow (push/pull)

1. On trigger (manual MVP; launch later): if the profile is
   PIN-protected, the profile must be unlocked in this session first —
   a locked profile never syncs (its plaintext state is not even
   loaded).
2. `GET` current server envelope version for (sync_id, profile).
3. Merge remote into local sections (pure functions, §5.4); write
   merged state through existing atomic writers.
4. `PUT` merged envelope with the new version (compare-and-swap on
   version; a 409 means another device pushed first — re-pull, re-merge,
   retry once, then surface a status message).
5. Record sync outcome on the status surface (last-synced time, bytes,
   conflicts resolved count is *not* shown — merge is silent by
   design; only failures surface).

Failures (offline, 5xx, TLS errors) are non-fatal: local state is
untouched except already-merged sections, and the next trigger
retries. There is no background retry loop in the MVP.

## 6. Privacy and threat model

Assets: viewing history (sensitive — reveals tastes/habits), watchlist,
ratings, collections, profile existence.

| Threat | Mitigation |
|---|---|
| Network observer learns what/when you watch | TLS everywhere; optional phase-2 E2E encryption (§5.2) |
| Server operator reads history | MVP: trusted-operator model, stated in UI/docs. Phase 2: client-side encryption removes this trust |
| Another device/person with the token pushes forged state | Per-device tokens, revocable per device; envelope schema-validated before merge (same validators as backup import); slugs strictly validated |
| Forged envelope injects blocked content into recommendations/search | Impossible by construction: sync carries only user-state sections; no media catalog data syncs at all. Display filtering (moderation) applies unchanged to merged state |
| Leaked secrets via sync payload | Allowlist serialization + secret-stripping regression tests (§4) |
| Profile confusion (Alice's data lands in Bob's slot) | Envelope profile slug validated; merge only into the matching local profile; PIN-locked profiles never sync |
| Server unavailable / data loss server-side | Local state is authoritative and complete; worst case sync restarts from any device |
| Traffic analysis (sizes/timing) | Documented residual in MVP; E2E phase can pad/compress — explicitly out of scope initially |

Erasure: disabling sync deletes the device token locally; server-side
deletion is the operator's endpoint responsibility (documented for
self-hosters: `DELETE` the profile slot). Local tombstones purge after
the retention window so erased items do not resurrect from a stale
device that syncs later — accepted risk, documented.

Consent is auditable locally: the machine-local config records when
sync was enabled, and Settings shows last-synced time per profile.

## 7. Offline behaviour

Fully offline-capable: local files are complete without sync. Sync
triggers while offline fail soft (status message, no state change).
Merges are idempotent (re-running §5.4 with the same inputs is a
no-op), so crash-interrupted syncs converge on the next run.

## 8. Alternatives considered

- **CRDT library (e.g. automerge-class):** rejected for now — heavy
  dependency, poor fit for whole-file JSON state, solves ordering
  problems our per-entity LWW rules don't have. Revisit only if
  collection-ordering conflicts prove painful in practice.
- **Git-backed sync (user's own repo):** viable for tinkerers and
  zero server code, but exposes history in repo history forever and
  needs merge drivers per file. Noted as a community option, not the
  product path.
- **Push notifications / WebSocket live sync:** rejected for MVP —
  complexity and battery/data cost for marginal benefit over
  sync-on-launch.
- **Syncing everything including caches/index:** rejected — derived
  data, machine-specific, large.
- **Mandatory accounts/cloud:** rejected outright (project privacy
  philosophy; LGPL/single-binary ethos).

## 9. Phasing (implementation issues filed only after this ADR is accepted)

1. **MVP:** envelope v3 sync serializer + allowlist/secret tests; pure
   merge functions per entity; manual push/pull against a
   user-configured HTTPS endpoint; Settings UI (enable/disable,
   endpoint, token display/regenerate, last-synced).
2. **Auto-sync on launch** (opt-in toggle, throttled, background task,
   same guards).
3. **Client-side encryption** (key derivation from a user passphrase
   or device keypair — decision in §10) making the server
   zero-trust.
4. **Reference self-host server**: minimal single-binary/project
   (outside this crate) implementing the dumb envelope store, so
   self-hosting is turnkey.

Each phase gets its own spec → tasks → implementation cycle per the
project workflow; none of it lands in the core playback path.

## 10. Open questions

- E2E encryption key management: passphrase-derived (memorable, loss =
  data loss) vs device-keypair with recovery file vs both. Recommendation
  to decide before phase 3, not blocking MVP.
- Token format/rotation UX for non-technical users (QR pairing?).
- Rating/watchlist `updated_at` additive fields: confirm no
  old-binary breakage (additive JSON is already the house rule).
- Should `settings` sync include library directory paths? (Machine-
  specific paths are usually wrong on the other device — default to
  excluding `library_dirs`, `ytdlp_bin`, `vpn_iface`, player path;
  include playback/subtitle/filter preferences.) Final allowlist to
  be pinned in the MVP spec.

## 11. Decision

Adopt the envelope-convergent, opt-in, self-hostable design above.
No code is written under this ADR until it is accepted and the MVP
spec is approved. Synchronization remains independent of moderation,
VPN gating, and playback at every phase.
