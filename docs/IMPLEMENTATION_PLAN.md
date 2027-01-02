# Switchloft: Implementation Plan

Status: **draft v1** · 2026-11-26
Stack: **Flutter UI + Rust core**, connected with **flutter_rust_bridge**
Product: **Switchloft**, desktop client for WAHA ("All your sessions under one roof.")
Companion design: the "Switchloft Blueprint" artifact (interactive prototype + feature map) · Brand: [`brand/README.md`](../brand/README.md)
Research behind this plan: [`docs/research/`](research/)

---

## 0. Decisions

| Topic | Decision | Notes |
|---|---|---|
| UI | **Flutter 3.50.1** (Dart 3.14), stable channel | One renderer on all three OSes: no webview drift |
| Core | **Rust** (edition 2024, stable toolchain) | Owns networking, sync, storage, search, media, voice, secrets |
| Bridge | **flutter_rust_bridge 2.13.0** (pub + crate) | Async functions and streams; generated code committed |
| Name | **Switchloft** (chosen 2026-11-27) | English name. `switchloft.com/.app/.dev/.chat/.io` and `github.com/switchloft` were free on 2026-11-27; register them first. Logo, icons and rules are in [`brand/`](../brand/) |
| Oldest WAHA supported | **2026.3.1** fully; older servers run in reduced mode | Detected from `GET /api/server/version` |
| Automation (scheduler, broadcast) | **Later (v1.x), off by default** | Safety rails: random delays, caps, STOP opt-out |
| License | **Apache-2.0** | Same as WAHA |
| Languages at launch | **English + Arabic** | Arabic proves RTL from day one; others by community (ARB files) |
| Platforms | Windows 10 1809+, macOS 12+, Ubuntu 22.04+ / Fedora 40+ (x64; arm64 where Flutter supports it) | macOS 12.0 confirmed (owner, 2026-11-28; `MACOSX_DEPLOYMENT_TARGET` in the Xcode project). Confirm the Windows and Linux minimums during Phase 0 |

Rejected for now: Tauri/Electron/Wails (webview; user preference and WebKit media bugs), GPUI/Slint/iced/egui (RTL, selectable text or video missing), Qt QML (kept as the fallback shell if Phase 0 fails). Full reasoning: [`research/tech-stack.md`](research/tech-stack.md).

---

## 1. Goals, non-goals, quality bars

### Goals
1. **A better session manager** than the WAHA dashboard: every server, every session state, every login method, explained.
2. **A real messenger**: one unified inbox across all sessions and servers, correct and fast.
3. **A real ops console**: webhooks, API keys, events, health, environment, capability awareness.
4. **Light and fast**: cached start, native-feeling scrolling, small download.
5. **Open-source friendly**: easy setup, clear architecture, tests, translations.

### Non-goals (for now)
- Voice/video **calls** (WAHA has no API to answer calls; we only alert and reject).
- Deploying or upgrading WAHA servers (we link to docs; no Docker management).
- Any cloud service, account system or telemetry.
- Mobile apps. Flutter makes this possible later, but it's not planned.
- Bulk messaging in the MVP.

### Performance budgets (provisional, finalized by Phase 0, then enforced in CI)

| Measure | Target |
|---|---|
| Cold start → cached inbox painted | ≤ 600 ms (Win/mac), ≤ 1 s (Linux) |
| Idle RAM, 5 sessions, inbox open | ≤ 150 MB Win/mac, ≤ 200 MB Linux |
| RAM, 10k-message chat with images open | ≤ 300 MB |
| WebSocket event → bubble on screen | p95 ≤ 50 ms |
| Scrolling a 10k-message chat | 60 fps (120 on high-refresh displays), no jumps when older pages load |
| Idle CPU (window hidden) | ~0% (no polling) |
| Download | ≤ 40 MB Windows/macOS; Flathub primary on Linux |

Measured with the same metric per OS: Windows private working set, macOS footprint, Linux PSS.

---

## 2. Architecture

```mermaid
flowchart LR
  subgraph Servers["WAHA servers (any number)"]
    S1["srv-eu · GOWS"]
    S2["srv-us · NOWEB (SSH tunnel)"]
    S3["lab · WEBJS"]
  end
  subgraph App["Switchloft (one process)"]
    subgraph Rust["Rust core (Tokio runtime)"]
      API["waha-api\nREST client"]
      WS["waha-ws\n1 socket per server"]
      CORE["switchloft-core\nsync · outbox · caps · policies"]
      STORE["switchloft-store\nSQLite WAL + FTS5"]
      MEDIA["switchloft-media\ndisk cache · thumbnails · QR"]
      VOICE["switchloft-voice\nOgg/Opus · cpal"]
      SYS["switchloft-sys\nkeychain · updater · SSH"]
      BR["switchloft-bridge\nFRB API surface"]
    end
    subgraph Flutter["Flutter UI (Dart isolate)"]
      UI["Screens · Riverpod state"]
      PLAT["tray · window · notifications · hotkeys"]
    end
  end
  S1 & S2 & S3 <-- "REST + X-Api-Key" --> API
  S1 & S2 & S3 -- "WebSocket /ws" --> WS
  API & WS --> CORE
  CORE <--> STORE
  CORE <--> MEDIA
  CORE <--> VOICE
  CORE <--> SYS
  CORE <--> BR
  BR <-- "async calls + UiEvent stream (batched 16 ms)" --> UI
  MEDIA -. "local file paths" .-> UI
```

### Principles (enforced in review)
1. **Rust + SQLite are the source of truth.** Dart holds view state only.
2. **Secrets never cross the bridge.** API keys live in the OS keychain and are used only in Rust. Dart refers to servers by id.
3. **The UI never calls WAHA directly.** Every request goes through the core.
4. **Offline first.** Paint from SQLite, then sync in the background.
5. **Capability-gated UI.** Every action asks the core `can(action)` first; unsupported actions are hidden or explained, never left to fail.
6. **Media by file path.** Rust downloads into the cache; Flutter shows `Image.file` / plays local files. No keys in URLs.
7. **No polling.** All live state comes from the WebSocket; REST is for paging, gap-fill and actions.
8. **`switchloft-core` has no UI dependency.** That keeps it testable, and lets a different shell (Qt, GPUI, CLI) reuse it later.

### Threading
- Rust owns one multi-thread Tokio runtime started by `bridge::init()`.
- SQLite: one writer task (all writes batched in transactions), plus a small read pool.
- FRB async functions run on the runtime and return Dart `Future`s.
- One `Stream<UiEventBatch>` carries all pushes. The core coalesces per key every **16 ms** while the window is visible and every **250 ms** while it's hidden.

---

## 3. Repository layout

```
switchloft/
├─ brand/                     # logo, app icons (.icns/.ico/PNG), social image, brand rules
├─ core/                      # Cargo workspace (Rust)
│  ├─ Cargo.toml
│  └─ crates/
│     ├─ waha-types/          # IDs, enums, DTOs shared by all crates
│     ├─ waha-api/            # typed REST client (reqwest + rustls)
│     ├─ waha-ws/             # WebSocket event stream, reconnect, decoding
│     ├─ switchloft-store/    # SQLite schema, migrations, repositories, FTS5
│     ├─ switchloft-media/    # media cache, downloads/uploads, thumbnails, QR
│     ├─ switchloft-voice/    # Ogg/Opus decode/encode, playback/record (cpal)
│     ├─ switchloft-sys/      # keychain, updater (velopack), SSH tunnel, OS helpers
│     ├─ switchloft-core/     # orchestration: servers, sessions, sync, outbox, caps, policies
│     ├─ switchloft-bridge/   # the ONLY crate scanned by flutter_rust_bridge
│     └─ waha-mock/           # mock WAHA server (axum) for tests and UI development
├─ app/                       # Flutter application
│  ├─ lib/
│  │  ├─ main.dart
│  │  ├─ src/rust/            # FRB-generated bindings (do not edit)
│  │  ├─ core/                # theme, tokens, l10n, routing, shared widgets, utils
│  │  ├─ platform/            # tray, window, notifications, hotkeys, drag-drop, deep links
│  │  └─ features/
│  │     ├─ servers/  sessions/  pairing/  inbox/  thread/  composer/
│  │     ├─ contacts/  groups/  updates/  events/  health/  settings/  palette/
│  ├─ l10n/                   # app_en.arb, app_ar.arb
│  ├─ assets/fonts/           # Inter, Noto Sans Arabic, JetBrains Mono, color emoji (Windows)
│  ├─ test/                   # unit, widget, golden tests
│  └─ integration_test/       # desktop E2E against waha-mock
├─ third_party/               # vendored forks if needed (e.g. media_kit)
├─ tools/
│  ├─ openapi/2026.12.1.json  # pinned WAHA spec for contract checks
│  ├─ fixtures/               # recorded payloads per engine, 10k-message perf seed
│  └─ perf/                   # RAM / startup / frame-time scripts
├─ docs/  (research/, IMPLEMENTATION_PLAN.md, ARCHITECTURE.md, USER_GUIDE.md)
├─ .github/workflows/  (ci.yml, nightly-contract.yml, release.yml)
├─ justfile                   # dev tasks: setup, codegen, dev-mock, test, bench
├─ LICENSE · NOTICE · README.md · CONTRIBUTING.md · CODE_OF_CONDUCT.md · SECURITY.md
```

---

## 4. Rust core design

### 4.1 Pinned crates (checked 2026-11-26)

| Purpose | Crate | Version |
|---|---|---|
| Bridge | flutter_rust_bridge | 2.13.0 |
| Async runtime | tokio | 1.54.1 |
| HTTP | reqwest (rustls) · url (media URL rules) · bytes (file chunks) | 0.13.5 · 2.5.9 · 1.12.2 |
| TLS | rustls (aws-lc-rs provider) · rustls-platform-verifier (OS trust store) | 0.23.46 · 0.7.1 |
| WebSocket | tokio-tungstenite (`rustls-tls-native-roots`; waha-ws passes its own rustls config) · futures-util (`sink`; also the tests' WebSocket client) | 0.30.0 · 0.3.34 |
| JSON | serde · serde_json | 1.0.229 · 1.0.154 |
| SQLite | rusqlite (bundled, FTS5) + rusqlite_migration | 0.43.0 + 2.9.0 |
| Keychain | keyring · keyring-core | 4.2.0 · 1.1.0 |
| Secrets file (Linux fallback) and wiping | argon2 0.6.0 · chacha20poly1305 0.11.0 · getrandom 0.4.3 (also the fixture recorder's time shift) · zeroize 1.9.2 | |
| Updates | velopack | 1.2.161 |
| SSH tunnel | russh | 0.65.4 |
| Voice | opus 0.4.0 · ogg 0.9.2 · cpal 0.18.2 · symphonia 0.6.1 (fallback decode) | |
| Images | image 0.25.10 · fast_image_resize 6.2.0 | |
| QR | qrcode | 0.15.0 |
| IDs / hashing | ulid 3.0.0 · sha2 0.11.2 | |
| Errors / retry / logs | thiserror 2.0.21 · backon 1.6.0 · tracing 0.1.44 · tracing-subscriber 0.3.23 · tracing-appender 0.2.5 · log 0.4.35 (capped at debug: tungstenite's trace lines hold the key) | |
| Text | unicode-normalization 0.1.26 · idna 1.1.0 (the Unicode form of a server's host, for the diagnostics report; the version url uses) | |
| Tests | axum 0.8.9 (mock) · insta 1.49.0 · wiremock 0.6.5 · proptest 1.12.0 · toml 1.2.3 (contract exceptions) | |

Crate naming: `waha-*` crates model the WAHA protocol (`waha-types`, `waha-api`, `waha-ws`, `waha-mock`). `switchloft-*` crates are the app.

### 4.2 `waha-types`
- `ServerId` (local ULID), `SessionKey { server, name }`.
- `ChatId` enum: `Contact(@c.us)`, `Lid(@lid)`, `Group(@g.us)`, `Newsletter(@newsletter)`, `Status(status@broadcast)`, `Broadcast`. Includes `parse`, `canonical()` (`@s.whatsapp.net` → `@c.us`) and `path_encoded()` (`@` → `%40`).
- `MessageId`: parse and format `{fromMe}_{chatId}_{msgId}[_{participant}]`, and keep the bare `msgId` for edit/revoke lookups.
- `Ack` (`ERROR=-1, PENDING=0, SERVER=1, DEVICE=2, READ=3, PLAYED=4`). This is monotonic: an ack never moves backwards.
- `Engine` (`WEBJS | WPP | NOWEB | GOWS | Unknown`), `WahaVersion` (CalVer parse/compare), `Tier`.
- `SessionStatus` (`STOPPED, STARTING, SCAN_QR_CODE, PASSKEY_REQUIRED, PASSKEY_CONFIRMATION_REQUIRED, WORKING, FAILED`) plus typed `status.data` (QR, passkey challenge, timelock, capping, GOWS failure reason).

### 4.3 `waha-api`
- One client per server: base URL (subpaths supported), `X-Api-Key` header, timeouts, retry with backoff for idempotent GETs, and a per-session token bucket.
- Endpoint modules mirror the OpenAPI tags. Hand-written serde types are checked against the pinned spec. Engine-specific `_data` / `_chat` blobs are kept as `serde_json::Value`.
- `ApiError`: `Unauthorized(401)`, `Forbidden(403)` (scoped key), `NotFound`, `Unsupported(501 or engine)`, `ReachoutTimelock(463)`, `MessageCapped(475)`, `RateLimited`, `Server(5xx)`, `Network`, `Decode`.
- **Never used**: deprecated endpoints (`/api/sendText` GET, `/api/reply`, `/api/sendLinkPreview`, `/api/messages`, `/api/checkNumberStatus`, `/api/sessions/start|stop|logout`). Exception: `start`/`stop` are compat fallbacks only for servers too old to have per-session routes.

**MVP endpoint set**
- Server: `GET /ping`, `GET /api/server/version`, `GET /api/server/status`, `GET /health` (v1.0 UI), `GET /api/server/environment` (v1.0 UI)
- Sessions: `GET /api/sessions?all=true&expand=apps`, `GET|PUT|DELETE /api/sessions/{s}`, `POST /api/sessions`, `POST /api/sessions/{s}/start|stop|restart|logout`, `GET /api/sessions/{s}/me`
- Pairing: `GET /api/{s}/auth/qr?format=raw`, `POST /api/{s}/auth/request-code`, passkey `GET .../auth/passkey/challenge`, `POST .../auth/passkey`, `GET .../auth/passkey/confirmation`, `POST .../auth/passkey/confirm`
- Chats: `GET /api/{s}/chats/overview?limit&offset&ids&merge=true`, `GET /api/{s}/chats/{chat}/messages?limit&offset&filter.timestamp.lte|gte&downloadMedia=false&merge=true`, `GET /api/{s}/chats/{chat}/messages/{id}?downloadMedia=true`, `GET /api/{s}/chats/all/messages?filter.timestamp.gte` (GOWS/NOWEB gap-fill), `GET /api/{s}/chats/all/messages/{id}`, `POST /api/{s}/chats/{chat}/messages/read`
- Send: `POST /api/sendText`, `sendImage`, `sendFile`, `sendVideo`, `sendVoice`, `PUT /api/reaction`, edit (`PUT /api/{s}/chats/{chat}/messages/{id}`), delete (`DELETE …/messages/{id}`), `POST /api/sendSeen`, `POST /api/startTyping|stopTyping`, `GET /api/{s}/new-message-id` (≥ 2026.4.3)
- People: `GET /api/contacts/check-exists`, `GET /api/contacts/all` (paged), `GET /api/{s}/lids*`, `GET /api/{s}/groups?exclude=participants`, `GET /api/{s}/groups/{id}`, `GET /api/{s}/groups/{id}/participants/v2`, profile pictures
- Presence: `POST /api/{s}/presence` (offline/online)

### 4.4 `waha-ws`
- **One socket per server:** `ws(s)://host/ws?x-api-key=…&session=*&events=…`. With a session-scoped key, use `session=<name>`.
- **Explicit event list.** `events=*` is avoided so we control payload volume, and it excludes `engine.event` anyway:
  `session.status, message.any, message.ack, message.ack.group, message.reaction, message.edited, message.revoked, presence.update, group.v2.join, group.v2.leave, group.v2.update, group.v2.participants, chat.archive, label.upsert, label.deleted, label.chat.added, label.chat.deleted, call.received, call.accepted, call.rejected, poll.vote, poll.vote.failed`
  `message.any` covers both incoming and own messages, so `message` isn't needed. `engine.event` gets a separate socket that's open only while the debug view is visible.
- Reconnect: exponential backoff with jitter (1 s → 30 s cap), ping/pong heartbeat, and a `Reconnected { server, gap_since }` signal to the sync engine.
- Decoding: an envelope `{ id, timestamp, event, session, metadata, me, payload, engine, environment }` around a typed `Event` enum, with an `Unknown(Value)` fallback so new WAHA events never crash the app.
- Dedupe by envelope `id` (bounded LRU).
- The envelope's `me`, `engine` and `environment` refresh account and server info without extra GETs.

### 4.5 `switchloft-store` (SQLite)
- File: `<app data dir>/store.db`. WAL mode, foreign keys on, mmap enabled. Migrations run at startup with rusqlite_migration.
- Write path: one writer task with batched transactions (≤ 16 ms or 500 rows). Reads: a pool of 2–4 read-only connections.

**Schema v1 (MVP)**

| Table | Key columns |
|---|---|
| `servers` | id, name, base_url, engine, version, tier, worker_id, key_ref (keychain id), key_scope, tls_mode, ssh_profile_id, last_seen_at, insecure_http (schema v3, M1-14) |
| `sessions` | server_id, name, status, status_data_json, me_id, me_lid, me_pushname, metadata_json, config_json, config_hash, color, last_activity_at, status_at (Unix ms; schema v4, M1-15), me_jid, assigned_worker, me_restrictions_json (`me`'s timelock and capping; schema v6, M2-03) |
| `session_accounts` | pk, server_id, name, session, pn, lid: whose rows are stored under a session's name (schema v5, M1-15b). An earlier account's rows are kept apart under another `session` value; a query over every session must leave them out. A Delete of the session deletes the rows under its name, those kept apart and its accounts (M2-03) |
| `session_status_history` | pk, server_id, session, status, ts_ms (Unix ms), data_json, source (`event` \| `statuses` \| `local`): each status a session went into (schema v6, M2-03). Unique on (server_id, session, status, ts_ms); the newest 100 per session; the rows go with the session's row. When another account logs in, the data of the `WORKING` rows (the old account's restrictions) is dropped |
| `deleted_sessions` | server_id, name, deleted_at (Unix ms): the sessions a Delete removed (schema v7, M2-03b). While a session's row is here, nothing that comes for it late (an event on the socket or in ingest's window, a page) stores rows, an account or aliases under its name; the check is in the same write. Storing the session again (a status or a list entry that brings it back) deletes the row, and so do removing the server and the app's next start |
| `chats` | pk, server_id, session, chat_id (canonical), kind, name, avatar_media, avatar_fetched_at (when its avatar was last fetched, also when it found none; schema v14, M3-17), last_msg_pk, last_ts, unread, unread_mentions, archived, pinned, muted_until, draft, raw_json, head_newest and head_offset (where a head refresh that stopped before the stored messages goes on, also after a restart; both NULL otherwise; schema v9, M3-06b) |
| `chat_aliases` | server_id, session, alias_id, chat_id: @lid ↔ @c.us merges |
| `messages` | pk, server_id, session, chat_id, msg_id (full, unique), short_id, temp_id, from_me, sender_id, ts, kind, body, has_media, media_hash, quoted_msg_id, quoted_body, ack, edited_at, revoked, source, extra_json (poll/location/vcard), raw_json, ord (schema v11, M3-06e). A chat's messages sort by (ts, ord, pk). A row that the socket, gap-fill, the first sync or a head refresh stores has ord 0, so it sorts newest last in its second; a row that a history page stores goes under every row of its chat's second stored before it, in the page's order (ord below 0), so a cursor inside a second never hides what paging back stores of it |
| `messages_fts` | FTS5 (external content) over normalized body + sender name, tokenizer `unicode61 remove_diacritics 2` |
| `reactions` | message_pk, sender_id, emoji, ts |
| `receipts` | message_pk, participant, ack, ts (group read details) |
| `contacts` | server_id, session, id, lid, pn, name, pushname, is_my_contact, is_blocked, avatar_media, avatar_fetched_at |
| `groups`, `group_participants` | subject, description, owner, settings_json, fetched_at / participant_id, pn, role, tag |
| `labels`, `chat_labels` | id, name, color / chat ↔ label |
| `media` | hash, mime, bytes, path, width, height, duration_ms, waveform (blob), source_url, last_access_at |
| `outbox` | temp_id, server_id, session, chat_id, kind, payload_json, file_path, state, attempts, last_error, server_msg_id, created_at |
| `sync_state` | server_id, session, last_event_ts, last_overview_at, gap_fill_cursor |
| `uncounted_messages` | message_pk: the messages a session's first sync stored without counting them as unread, while it runs (schema v10, M3-07b). The message's socket copy deletes its row and counts it once; the end of the first sync deletes the rest. A row goes with its message |
| `settings` | key, value_json |
| `events_log` (v1.0) | ring buffer: id, server_id, session, event, ts, summary, payload_json (capped by age/size) |

**Search normalization** (applied in Rust before insert and on queries): NFKC; Arabic-script folding (ي/ی/ى → ي, ك/ک → ك, alef forms أإآٱ → ا, ة/ه configurable, remove tatweel and harakat, strip ZWNJ); case folding. An optional trigram index can be added if prefix search on Arabic proves weak in Phase 0.

### 4.6 `switchloft-media`
- **Cache:** content-addressed files under `<cache dir>/media/{hash[0..2]}/{hash}`. An LRU size cap (default 2 GB, configurable) evicts by `last_access_at`.
- **Eager download** on `message.any` with `media.url`. Media links expire after `WHATSAPP_FILES_LIFETIME`, 180 s by default.
  - Fetched right away: images, voice notes, stickers, documents ≤ 5 MB.
  - Fetched on demand by default: video and large files (a setting can change this).
  - Concurrency: 4 per server.
- **Fallback** when the link has expired or `url` is null: `GET …/messages/{id}?downloadMedia=true`. `media.error` maps to a "Failed, retry" state.
- **URL rules:**
  - Same origin as the server: attach `X-Api-Key`.
  - URL host is `localhost` or an internal Docker host: rewrite it to the server's base URL.
  - Any foreign host (S3 presigned): **never** attach the key.
- **Thumbnails:** decode with `image`, resize with `fast_image_resize`, cache variants.
- **Uploads:** WAHA accepts only JSON base64 (`file.data`) or `file.url`.
  - Stream-encode base64 into the request body (no double buffering) and report progress.
  - Convert images to JPEG before sending (no server-side image conversion).
  - Video and voice use `convert: true` (server-side ffmpeg).
- **QR:** `qrcode` → module matrix → Dart `CustomPainter`, so it stays crisp at any scale.

### 4.7 `switchloft-voice`
- **Playback** (all OSes): demux Ogg (`ogg`) → decode Opus (`opus`, `symphonia` fallback) → PCM → `cpal` output.
  - Position and duration ticks go to Dart every 50 ms; seeking is supported.
  - Duration comes from Ogg granule positions, which avoids the WebKit Opus timing bug.
  - Playback speed 1×/1.5×/2× is v1.0.
- **Waveform:** 64 peaks computed on first decode and stored in `media.waveform`.
- **Recording** (v1.0): `cpal` input → 48 kHz mono → Opus encode → Ogg container, with a level-meter stream to Dart, then sent with `sendVoice` (`convert: false`).

### 4.8 `switchloft-sys`
- **Keychain** (`keyring`): Windows Credential Manager, macOS Keychain, Linux Secret Service. Fallback: a file encrypted with a user passphrase when no Secret Service exists.
  - The fallback is `<app data dir>/secrets.enc`: a versioned header (magic, version, Argon2id settings, salt, nonce) and an XChaCha20-Poly1305 ciphertext of a JSON map from key ref to key. The key is derived with Argon2id and kept in memory for the session only; the passphrase is never stored. Stores that share the file lock `secrets.enc.lock` and reload the file before each change, so no write is lost. Built on Linux only (spec M1-12).
- **Updater** (`velopack`): GitHub Releases feed with stable/beta channels. Flatpak builds disable it (Flathub updates them).
- **SSH tunnel** (v1.0, `russh`): key/agent auth, local port-forward to the WAHA port, and auto-reconnect alongside the WebSocket.
- **TLS options:** system roots, custom CA file, or a pinned SHA-256 certificate fingerprint. A warning is shown for plain `http://` to non-localhost hosts.

### 4.9 `switchloft-core` modules

| Module | Responsibility |
|---|---|
| `servers` | Add/edit/remove servers. Probe: `/ping` → `/api/server/version` → `/api/sessions?all=true` (403 → session-scoped key → ask for the session name). Save the key to the keychain, then connect. |
| `caps` | Capability registry: `can(server, session, Action) -> Yes \| No(reason) \| Unknown`. Table-driven by engine × min version × tier (§7). Learns at runtime: a 501/404 on an action downgrades it for that server. |
| `sessions` | List and resync (after every WS reconnect: `GET /api/sessions?all=true`), lifecycle actions, create with **chat-ready presets** per engine, **read-merge-write** config editing (GET `?expand=apps` → apply patch → PUT the full config; abort if `config_hash` changed meanwhile). |
| `pairing` | QR: refetch `auth/qr?format=raw` on every `SCAN_QR_CODE` event and track the n-of-6 counter. Phone code: request a code, warn about custom device names. Passkey: challenge from status data → loopback bridge page + official browser extension, or paste fallback → confirmation code. |
| `sync` | Per-session state machine: `Initial` (overview pages + last 50 messages for the top 30 chats) → `Live` (WS) → `GapFill` after reconnect or wake (GOWS/NOWEB: `chats/all/messages?filter.timestamp.gte=last_event_ts`; WEBJS/WPP: per-chat for the top N overview chats) → `Live`. History pages on demand: SQLite first, then WAHA (`filter.timestamp.lte` cursor, dedupe inclusive bounds). |
| `normalize` | Canonical IDs, `merge=true` on every call for servers ≥ 2026.3.1, an @lid ↔ @c.us alias table fed by payloads, `participants/v2` `pn`, `/lids` and check-exists. Bare-id lookups via `chats/all/messages/{id}` for edited/revoked/reaction events whose target isn't cached. `replyTo` falls back to the quoted body when the id is missing. |
| `outbox` | Optimistic sends with a temp row (`PENDING`) shown at once. Text, poll, location, vCard and forward pre-generate the id via `new-message-id` (≥ 2026.4.3) and send `id`. Media sends reconcile via the response id and `message.any` (`source: api`). Retries with backoff, offline queueing, and a terminal `ERROR` with Retry. |
| `unread` | Local unread and mention counts (the API has none). Increment on incoming `message.any` when the chat isn't focused; reset on read; mentions = own id/lid in `mentionedIds` or `@number` in the body. |
| `presence` | "Keep phone notifications" policy: after 60 s of window blur or idle, `POST presence {offline}` for each WORKING session. Never poll. The NOWEB preset sets `markOnline: false`. |
| `notify` | Decides OS notifications: skip the focused chat, muted chats and muted sessions; mentions-only mode for groups; do-not-disturb; group per session. |
| `restrictions` | Parse timelock/capping from `session.status` WORKING data and `/me`; map send errors 463/475 to banners with reset times; never suggest restart or logout for them. |
| `failures` | Map GOWS `FAILED` reasons (`LoggedOut`, `TemporaryBan` codes 101–106 with expiry, `ClientOutdated`, `StreamReplaced`, `ConnectFailure` reasons, `CATRefreshError`) to an explanation, an action and a countdown. Re-pair is hidden during temporary bans. |
| `doctor` | Session and server checks with one-click fixes (config patches): WEBJS `tagsEventsOn`, NOWEB `store.enabled`/`fullSync` (warn: set before pairing), NOWEB `markOnline`, GOWS `storage.*` off, `WHATSAPP_FILES_LIFETIME`, `WAHA_PRESENCE_AUTO_ONLINE`, version and tier gates, apps prerequisites. |
| `avatars` | Lazy fetch for visible rows only, 24 h disk TTL, never bulk `refresh=true`, cooldown on manual refresh. |
| `events_log` (v1.0) | Persist every WS envelope to the ring buffer for the Event Monitor. |

### 4.10 `switchloft-bridge` (the API Dart sees)

Rules: only this crate is scanned by FRB; DTOs are plain data; nothing secret; everything paged.

```rust
// lifecycle
pub async fn init(cfg: InitConfig) -> Result<AppInfo>;          // data dirs, locale, platform
pub fn ui_events(sink: StreamSink<UiEventBatch>) -> Result<()>;  // the single push stream
pub async fn set_window_state(visible: bool, focused_chat: Option<ChatRef>) -> Result<()>;

// servers & sessions
pub async fn add_server(input: AddServerInput) -> Result<ServerDto>;   // key goes straight to keychain
pub async fn list_servers() -> Result<Vec<ServerDto>>;
pub async fn list_sessions(filter: SessionFilter) -> Result<Vec<SessionDto>>;
pub async fn session_action(s: SessionRef, action: SessionAction) -> Result<()>;
pub async fn create_session(input: CreateSessionInput) -> Result<SessionDto>;
pub async fn get_session_config(s: SessionRef) -> Result<SessionConfigDto>;
pub async fn update_session_config(s: SessionRef, patch: ConfigPatch, expected_hash: String) -> Result<()>;
pub async fn request_pairing_code(s: SessionRef, phone: String) -> Result<String>;
pub async fn submit_passkey_assertion(s: SessionRef, json: String) -> Result<()>;
pub async fn capabilities(s: SessionRef) -> Result<CapsDto>;
pub async fn doctor(s: SessionRef) -> Result<Vec<FindingDto>>;

// inbox & thread
pub async fn inbox(q: InboxQuery) -> Result<Page<ChatRowDto>>;
pub async fn messages(chat: ChatRef, cursor: Option<Cursor>, dir: Direction, limit: u32) -> Result<Page<MessageDto>>;
pub async fn messages_around(chat: ChatRef, msg: MsgRef, radius: u32) -> Result<Page<MessageDto>>; // jump-to
pub async fn search(q: SearchQuery) -> Result<Page<SearchHitDto>>;
pub async fn mark_read(chat: ChatRef) -> Result<()>;

// sending
pub async fn send(chat: ChatRef, draft: OutgoingDraft) -> Result<TempId>;   // text/media/reply/mentions
pub async fn react(msg: MsgRef, emoji: String) -> Result<()>;
pub async fn edit(msg: MsgRef, text: String) -> Result<()>;
pub async fn delete(msg: MsgRef) -> Result<()>;
pub async fn set_typing(chat: ChatRef, typing: bool) -> Result<()>;
pub async fn check_number(s: SessionRef, phone: String) -> Result<NumberCheckDto>;

// media & voice
pub async fn ensure_media(msg: MsgRef, variant: MediaVariant) -> Result<MediaFileDto>; // local path
pub async fn voice_play(msg: MsgRef, from_ms: u32) -> Result<()>;
pub async fn voice_pause() -> Result<()>;
pub async fn qr_matrix(s: SessionRef) -> Result<QrDto>;
```

`UiEvent` variants:
- `ServerChanged`, `SessionUpsert`, `SessionStatus`, `PairingQr`
- `ChatsUpsert`, `ChatRemoved`
- `MessagesUpsert`, `MessagePatch` (ack/edit/revoke/reaction)
- `Typing`, `MediaReady`, `VoiceTick`
- `Notify`, `Banner`, `SyncProgress`, `Error`

Batches are coalesced per key so a burst of 200 acks becomes one patch.

### 4.11 `waha-mock`
An axum server implementing the MVP endpoint set and `/ws`, with scripted scenarios built from per-engine payload fixtures taken from the docs and recorded traffic.
- Pairing: rotates QR codes 6 times.
- Sessions: can drop the socket and can return `FAILED` reasons, 463/475 errors, 501 for unsupported actions, and expiring media URLs.
- Uses a deterministic clock.
- Seeds a **10k-message mixed Arabic/English** chat with images and voice notes for perf tests.
- Used by Rust integration tests, Flutter `integration_test`, CI perf jobs and `just dev-mock` (UI work without a phone).

---

## 5. Flutter app design

### 5.1 Pinned packages (checked 2026-11-26)

| Purpose | Package | Version | Note |
|---|---|---|---|
| Material widgets | material_ui | 1.11.1 | Flutter 3.50's app template imports `package:material_ui/material_ui.dart`, not `package:flutter/material.dart`; brings `cupertino_ui`. Added by #158 (merged 2026-11-28) |
| State | flutter_riverpod + riverpod_annotation · riverpod_generator (dev) | 3.5.0 + 4.0.8 · 4.0.10 | Codegen providers. riverpod_generator 4.0.10 is the release for riverpod_annotation 4.0.8; build_runner (below) runs it with `just codegen` (spec M1-17) |
| Data classes | freezed_annotation · freezed + build_runner (dev) | 3.1.0 · 4.0.3 + 2.17.2 | flutter_rust_bridge uses it for Rust enums that carry data, such as `UiEvent`. Run by `just codegen` (spec M1-16), which also runs riverpod_generator |
| Routing | go_router | 18.1.4 | Shell route: rail + content |
| Window | window_manager | 0.7.1 | Size, position, hide-to-tray, title bar |
| Tray | tray_manager | 0.9.1 | Unread badge, menu |
| Notifications | flutter_local_notifications | 23.0.4 | Actions + text reply on Windows; verify packaging needs in Phase 0 |
| Global hotkey | hotkey_manager | 0.4.1 | Show/hide window |
| Start at login | launch_at_startup | 0.5.1 | |
| Drag-drop, paste | super_drag_and_drop, super_clipboard | 0.9.1 | Files and images in/out |
| File dialogs | file_selector | 1.1.0 | |
| Links | url_launcher · app_links | 6.3.3 · 7.2.2 | wa.me and `switchloft://` deep links |
| Single instance | windows_single_instance / flutter_single_instance | 1.2.0 / 1.7.0 | |
| Emoji picker | emoji_picker_flutter | 4.5.4 | Verify RTL and desktop keyboard |
| Video | media_kit + media_kit_video | 1.2.6 + 2.0.1 | **No release since Dec 2025**: pin and vendor a fork in `third_party/` if needed; `fvp` 0.40.0 as fallback |
| SVG icons | flutter_svg | 2.5.1 | |
| i18n | flutter_localizations + intl | SDK + 0.20.3 | gen-l10n with ARB files in `app/l10n/`; intl is the release the SDK's flutter_localizations asks for. Added by M1-18 (#38) |
| Updates | velopack (Rust, in `switchloft-sys`) | 1.2.161 | `velopack_flutter` 0.3.3 only if the Rust route has gaps |

Avoided: `scrollable_positioned_list` and `super_sliver_list` (no releases since 2023–2024; we build jump-to with a centered `CustomScrollView`), `auto_updater` (stale), `local_notifier` (stale).

### 5.2 Structure and state
- Feature-first folders: `features/<name>/{data,state,ui}`.
  - `data` wraps bridge calls in providers.
  - `state` holds Riverpod notifiers (`family` by session or chat).
  - `ui` holds widgets.
- One `UiEventDispatcher` listens to the bridge stream and routes patches to notifiers by key.
- Lists hold **ids plus an LRU of DTOs**, never whole histories.

### 5.3 Screens (match the blueprint prototype)

| Screen | Contents |
|---|---|
| Inbox | Chat list (session chips, Unread/Groups/Labels/Archived filters, restriction banner) · thread · details drawer |
| Sessions | Grouped by server, status chips, "Needs action" filter, metadata search, detail panel (status history, limits, readiness checks, actions) |
| Pairing (dialog) | QR with countdown ring and n-of-6 · phone code · passkey hand-off |
| Status & channels (v1.0) | Story strip and player · channel list and feed · composer for owners/admins |
| Event monitor (v1.0) | Multi-server stream, filters, JSON inspector, export, replay |
| Servers / health | Server cards, version and update hint, health, capability table, environment (v1.0 detail) |
| Settings | Appearance, language, notifications, privacy (read receipts, keep phone notifications), storage (cache size), shortcuts, about |
| Command palette | ⌘K / Ctrl+K: sessions, chats, actions, navigation |

### 5.4 Thread and list rendering
- **Chat list:** `ListView.builder` with fixed row height, so it's virtualized for free. Avatars load from cached files with `cacheWidth`.
- **Thread:** `CustomScrollView(reverse: true)` + `SliverList.builder`, keyed by message pk.
  - New messages append at the bottom with no anchor problems.
  - Older pages load as the user nears the top.
  - **Jump to message/date:** rebuild with a `center` key on the target, with the older sliver above and the newer sliver below. Bidirectional paging, no extra package.
- **Bubbles:** a Dart parser for WhatsApp formatting (`*bold*`, `_italic_`, `~strike~`, `` `code` ``, ```` ```block``` ````, `> quote`, lists) builds a `TextSpan` tree, plus linkify and mentions (names resolved by the core).
  - Each bubble sets `textDirection` from its first strong character (`Bidi.detectRtlDirectionality`), so Arabic and English mix correctly in either app direction.
  - **Selection:** `SelectionArea` around the thread for cross-bubble selection. Phase 0 checks this with lazy lists; the fallback is per-bubble selection plus a Copy action.
- **Media:**
  - Images: `Image.file` with blur-up thumbnails.
  - Video: `media_kit` playing the local cached file, in-bubble preview plus a full-window viewer.
  - Voice: a Rust playback engine with a waveform `CustomPainter` driven by `VoiceTick`.
- **Emoji:** system fonts on macOS and Linux. On Windows, a bundled COLR emoji font in `fontFamilyFallback` makes country flags render.

### 5.5 Design system
- Tokens from the blueprint: WhatsApp-style greens (accent `#008069` light / `#00A884` dark, sent bubble `#D9FDD3` / `#005C4B`, chat background `#EFEAE2` / `#0B141A`), neutral grays, semantic ok/warn/crit/idle, six session colors with no teal green, light and dark palettes. Brand colors and the icon rule are in [`brand/README.md`](../brand/README.md).
- Type: Inter (UI), Noto Sans Arabic (Arabic script), JetBrains Mono (IDs, JSON).
- RTL: `EdgeInsetsDirectional` and `AlignmentDirectional` everywhere (lint rule), directional icons mirrored, golden tests in LTR and RTL.
- Keyboard: `Shortcuts`/`Actions` map for every action, visible focus rings, focus traversal groups per pane.
- Accessibility: `Semantics` for bubbles (sender, time, status) and status chips. Linux screen-reader support in Flutter is limited; we document it and track upstream.

---

## 6. Key flows

### 6.1 Cold start
1. `init()` opens the DB, reads servers and sessions, and starts the runtime (no network yet).
2. Flutter shows the window and paints the inbox from `inbox()` (budget ≤ 600 ms).
3. The core connects one WS per server, resyncs sessions (`/api/sessions?all=true`), then gap-fills each WORKING session.
4. Patches stream in. The user never waits on the network to read.

### 6.2 Add a server
1. URL, API key, name (optional SSH/TLS) → `add_server`.
2. The core probes `/ping` → `/api/server/version` (engine, version, tier, worker) → `/api/sessions?all=true`.
3. A 401 means a wrong key. A 403 means a session-scoped key, so the UI asks for the session name and connects with `session=<name>`.
4. The key is stored in the keychain, the WS connects, and sessions appear.

### 6.3 Create and pair a session
```mermaid
sequenceDiagram
  participant UI as Flutter
  participant C as Rust core
  participant W as WAHA
  UI->>C: create_session(name, metadata, preset)
  C->>W: POST /api/sessions {start:false, config: chat-ready preset}
  UI->>C: session_action(start)
  C->>W: POST /api/sessions/{s}/start
  W-->>C: WS session.status STARTING → SCAN_QR_CODE
  C->>W: GET /api/{s}/auth/qr?format=raw
  C-->>UI: PairingQr(matrix, n=1, expires 60s)
  W-->>C: WS session.status SCAN_QR_CODE (rotated)
  C->>W: GET /api/{s}/auth/qr?format=raw
  C-->>UI: PairingQr(n=2, expires 20s)
  W-->>C: WS session.status WORKING (me)
  C-->>UI: SessionStatus WORKING → start initial sync
```
Chat-ready presets:
- WEBJS: `tagsEventsOn: true`, with a performance note.
- NOWEB: `store.enabled: true`, `fullSync` chosen by the user before pairing, `markOnline: false`.
- GOWS: `storage.*` left on.

The device name is optional, with a warning that it can break phone-code pairing.

### 6.4 Receive a message
WS `message.any` → normalize ids and aliases → one write transaction (messages, chats, unread, FTS) → queue eager media fetch → `MessagesUpsert` + `ChatsUpsert` batch → notification policy → tray badge.

### 6.5 Send a text (optimistic)
```mermaid
sequenceDiagram
  participant UI as Flutter
  participant C as Rust core
  participant W as WAHA
  UI->>C: send(chat, Text{body, reply_to, mentions})
  C->>C: insert outbox + PENDING message (temp id)
  C-->>UI: MessagesUpsert (clock icon)
  C->>W: GET /api/{s}/new-message-id (≥2026.4.3)
  C->>W: POST /api/sendText {session, chatId, text, reply_to, id}
  W-->>C: 201 {id}
  C-->>UI: MessagePatch (temp → id, SERVER ✓)
  W-->>C: WS message.ack DEVICE / READ
  C-->>UI: MessagePatch (✓✓ / blue)
```
Errors:
- 463 or 475 → the message shows Failed, plus a restriction banner (no auto-retry).
- Network error → queued and retried with backoff.
- 5xx → retried up to 3 times, then Failed with a Retry button.

### 6.6 Edit session config safely
`GET /api/sessions/{s}?expand=apps` → form shows the engine-relevant fields → diff preview → `PUT` the **full merged config** → warn that a running session restarts. If the stored hash differs from the server's, refetch and show the diff again.

### 6.7 Reconnect after sleep
WS closes → backoff → reconnect → `sessions?all=true` → per WORKING session, gap-fill:
- **GOWS/NOWEB:** one paged query, `chats/all/messages?filter.timestamp.gte=last_event_ts&downloadMedia=false`.
- **WEBJS/WPP:** refresh the overview, then fetch messages for each chat whose `lastMessage.timestamp` is newer than the cache (top 50).

Edited or revoked events for messages not in the cache resolve through `chats/all/messages/{id}`.

---

## 7. Capability matrix (initial)

Built from WAHA 2026.10.1 docs. Checked against 2026.11.1 on 2026-12-16 and 2026.12.1 on 2026-12-30: WAHA's engine comparison page is the same. At runtime a 501/404 overrides the table for that server.

| Action / event | WEBJS | WPP | NOWEB | GOWS | Min version / note |
|---|:-:|:-:|:-:|:-:|---|
| Chats/messages/contacts APIs | ✓ | ✓ | store only | ✓ | NOWEB needs `store.enabled` |
| `merge` (@lid + @c.us) | ✓ | ✓ | ✓ | ✓ | 2026.3.1 |
| Gap-fill `chats/all/messages` | – | – | ✓ | ✓ | |
| Pre-generated message id | ✓ | ✓ | ✓ | ✓ | 2026.4.3; text/poll/location/vCard/forward only |
| `message.ack` / `presence.update` | tagsEventsOn | ✓ | ✓ | ✓ | |
| Archive / unarchive / delete chat | ✓ | ✓ | ✓ | – | |
| `chat.archive` event | ✓ | – | – | – | |
| Star message | ✓ | ✓ | ✓ | – | |
| Pin message | ✓ | – | ✓ | – | |
| Forward | ✓ | ✓ | ✓ | ? | GOWS unconfirmed |
| Contact About / block | ✓ | ✓ | – | – | |
| Label events `upsert/deleted` | – | – | ✓ | ✓ | |
| Passkey pairing | – | – | – | ✓ | 2026.7 |
| Reach-out timelock | ✓ | ? | ✓ | ✓ | 2026.7 |
| Message capping | ? | ? | ? | ✓ | 2026.8; docs unclear per engine |
| Group join requests | ✓ | ✓ | ✓ | ✓ | 2026.8 (WEBJS/WPP: create events only) |
| Stickers (send) | ✓ | ✓ | ✓ | ✓ | 2026.8 |
| Member tags | ✓ | – | ✓ | ✓ | 2026.10 |
| Follow / mute channel | – | ✓ | – | ✓ | |
| Create channel | – | ✓ | ✓ | ✓ | |
| Status audience list / delete status | – | – | ✓ | ✓ | NOWEB needs store |
| Event messages (RSVP) | – | – | – | ✓ | |
| Session screenshot | ✓ | ✓ | – | – | |
| Scoped API keys | all | | | | 2026.4 |
| Multiple sessions / media sending | all | | | | Before 2026.6 the CORE tier allowed 1 session and no media |

`?` = not stated in the docs; the action is enabled and learns from the first response.

---

## 8. Security and privacy
- **Keys:** stored in the OS keychain only; never in the DB, logs, the bridge or URLs. `X-Api-Key` and `x-api-key=` are scrubbed from all logs.
- **Scoped keys** are first-class. Read-only or one-session keys disable what they can't do instead of showing errors.
- **Transport:** rustls; custom CA or pinned fingerprint; warning for `http://` off localhost; SSH tunnel in v1.0.
- **Environment view:** names matching `KEY|SECRET|PASSWORD|TOKEN|DATABASE_URL|S3|HMAC` are masked; revealing takes a click.
- **Passkey bridge page:** a loopback server on a random port with a one-time token. It accepts only the assertion POST and shuts down after.
- **Local data:** message history in `store.db` is sensitive. MVP relies on OS disk encryption. v1.0 decides on **encryption at rest** (SQLCipher via rusqlite with the key in the keychain) after measuring size and FTS impact.
- **No telemetry.** Diagnostics stay local; "Copy report" includes versions, capability flags and the last `traceparent` ids, never message content.
- README disclaimer: not affiliated with WhatsApp/Meta or devlike.pro; WAHA is unofficial and accounts can be restricted by WhatsApp.

---

## 9. Testing strategy

| Layer | What | Tools |
|---|---|---|
| Rust unit | ID parsing/canonicalization (property tests), capability table, outbox reconciliation, unread rules, search normalization, failure mapping | cargo test, proptest |
| Rust decode | Real payload fixtures per engine decode without loss | insta snapshots |
| Rust integration | Sync, gap-fill, pairing, reconnect, media expiry, 463/475, 501 against `waha-mock` | tokio tests, wiremock for edge cases |
| Contract (nightly) | Pinned OpenAPI diff vs the latest WAHA image; session-less endpoints against real `devlikeapro/waha` containers (GOWS, NOWEB, WEBJS) up to `SCAN_QR_CODE` | GitHub Actions + Docker |
| Flutter widget/golden | Every screen in {light, dark} × {LTR, RTL} | flutter_test, golden files |
| Flutter E2E | Add server, pair (QR rotation), receive, send with ticks, search, reconnect | integration_test on all 3 OSes against `waha-mock` |
| Performance | Cold start, idle and peak RAM, frame times on the 10k fixture, event→bubble latency | `tools/perf`, profile builds, FrameTiming |
| Manual release QA | Real phones: OS × engine × pairing method (QR, code, passkey) | Checklist in `docs/QA.md` |

---

## 10. CI/CD, packaging, releases
- **`ci.yml` (every PR):**
  - Rust: `cargo fmt --check`, `clippy -D warnings`, `cargo test` on Linux, macOS and Windows.
  - Flutter: `flutter analyze`, `flutter test` (goldens on Linux).
  - A check that FRB codegen is up to date (generated code is committed).
- **`nightly-contract.yml`:** spec diff and real-container checks (§9).
- **`release.yml` (tag `v*`), per platform:**

  | Platform | Build | Signing |
  |---|---|---|
  | Windows x64 | Velopack Setup.exe with delta updates | SignPath Foundation (free for OSS) |
  | macOS universal | DMG | Developer ID + notarization (Apple developer account, $99/yr) |
  | Linux x64 | Flatpak (Flathub, primary), AppImage, .deb | — |

  Windows arm64 and Linux arm64 come after v0.3.
- **Updates:** Velopack feed on GitHub Releases, with stable and beta channels. Flathub updates its own builds.
- **Build profile:** Rust release `lto = "thin"`, `codegen-units = 1`, `strip = true`; Flutter `--split-debug-info`, tree-shaken icons.
- **Versioning:** SemVer; conventional commits generate the changelog.

---

## 11. Milestones

Effort assumes **one experienced full-time developer**. Double it for part-time. Each milestone ends with a demo against `waha-mock` **and** a real WAHA server.

### Phase 0: Spike and foundations (1–2 weeks), go/no-go gate
- Repo scaffold: Cargo workspace, Flutter app, FRB hello-stream, `justfile`, CI skeleton, LICENSE and README.
- `waha-mock` minimum: overview, messages, `/ws` `message.any`, plus the 10k mixed AR/EN fixture.
- Flutter thread prototype:
  - Reverse sliver list with markdown bubbles, images and voice bubbles.
  - Jump-to via `center`.
  - `SelectionArea` across bubbles.
  - Windows flag emoji.
- `media_kit`: play a cached mp4 on Win/macOS/Linux; verify `fvp` as a fallback.
- `switchloft-voice`: Ogg/Opus decode, play and seek on all three OSes.
- `flutter_local_notifications`: actions and reply on Windows with our installer type.
- Measure the §1 budgets on Windows 11, macOS 14/15 and Ubuntu 24.04 (Intel + NVIDIA).

**Gate:**
- Pass all of:
  - RAM within budget.
  - 60 fps with no jumps when older pages load.
  - RTL bubbles correct.
  - Video and voice work on all three OSes.
  - Selection acceptable, or the fallback accepted.
- **On a fail:** evaluate the Qt QML shell over the same Rust core before continuing.

### M1: Core foundations (≈3 weeks, internal)
- `waha-types`, `waha-api` (MVP endpoints), `waha-ws`, `switchloft-store` schema v1 with FTS, `switchloft-sys` keychain, `caps` table, bridge API v1.
- Flutter shell: rail, routing, theme tokens, light/dark, l10n en/ar with RTL, settings skeleton.
- Add-server flow and a basic servers list.

**Done when:** connected to real GOWS and NOWEB servers, sessions show live, and the app survives a server restart and laptop sleep.

### M2: Sessions and pairing (≈3 weeks) → **v0.1 "Manage" public preview**
- Sessions screen: grouped list, filters, metadata search, detail panel.
- Lifecycle actions with honest confirmations; delete asks you to type the session name.
- Create wizard with chat-ready presets.
- Safe config editor: read-merge-write with a diff.
- QR pairing with rotation, phone code, passkey (paste fallback + extension bridge).
- Failure explainer, restriction banners, duplicate-session warning, basic doctor.
- Tray and notifications for session status changes; signed builds on all three OSes; auto-update.

**Done when:** everything the dashboard does for sessions works, with clearer states.

### M3: Inbox read path (≈4 weeks)
- Sync engine (initial, live, gap-fill) and @lid/@c.us merging.
- Unified inbox with session, unread and group filters.
- Thread with paging and jump-to-date.
- Rendering for every incoming type:
  - text, links, mentions
  - image, video, voice, document, sticker
  - location, vCard, poll (read)
  - reactions, quotes, edited, deleted, system lines
- Media cache with the eager policy, and avatar cache.
- Unread and mentions; read receipts with a privacy switch; "keep phone notifications" presence policy; message notifications.
- Global and in-chat search, group info panel, contacts directory.

**Done when:** a day of real use across 3+ sessions shows no duplicate threads, no stuck messages and no expired-media gaps.

### M4: Send path (≈3 weeks) → **v0.2**
- Composer: text, reply, link-preview toggle, emoji picker, per-chat drafts, send-as session picker.
- Attachments: images (JPEG conversion), files, video (`convert`); drag-drop and paste; upload progress.
- Optimistic outbox with ticks and retry; react, edit, delete; typing indicator.
- New chat by number (`check-exists`).
- 463/475-aware sending and a cold-contact warning.

### M5: Desktop polish → **v0.3 = MVP** (≈2 weeks)
- Command palette and the full shortcut map; start at login; global hotkey; single instance; `wa.me` deep links.
- Diagnostics page; accessibility pass; complete Arabic translation.
- Perf budgets enforced in CI; Flathub submission.
- User guide with screenshots.

**MVP total: about 16–17 weeks for one developer.**

### v1.0 (≈10–12 weeks after MVP)

| Milestone | Scope |
|---|---|
| M6 People | Group admin (add/remove/promote/demote, settings), create and join groups, invite links with QR, join-request queue, contact About/block, edit own profile, leave group |
| M7 Updates | Status viewer and posting (audience on NOWEB/GOWS), delete own status, my channels, channel feed and posting, follow/mute |
| M8 Rich messaging | Voice recording, polls with live tallies, forward, location, vCards, star and pin (engine-gated), archive and unread, presence display, mentions with @everyone, anti-ban guidance |
| M9 Ops | Webhook editor (including read-only global env webhooks, HMAC, retries, headers, test send), API key manager, Event Monitor (ring buffer, filters, export, replay), server health, environment inspector, full doctor, bulk session actions, calls (alerts, reject, auto-reject app), labels, SSH tunnel and TLS pinning, encryption-at-rest decision |

### v1.x
- **Developer tools:** API playground generated from each server's OpenAPI, Prometheus metrics, request log with trace ids, debug tools (screenshots, `engine.event`, profilers).
- **Fleet operations:** bulk config edits with diff, CSV/JSON export, encrypted profile export/import.
- **WAHA Apps:** MCP, Chatwoot, phone-number apps.
- **Channels:** discovery, create, insights.
- **More message types:** stickers, event messages, member tags, LID inspector.
- **Desktop and teams:** detached chat windows and quick-reply popup, team profiles, "what upgrading unlocks" per server.
- **Automation** (opt-in, with safety rails): scheduler, safe broadcast, auto-replies.

---

## 12. Open-source setup (Phase 0)
- `LICENSE` (Apache-2.0) and `NOTICE` listing third-party licenses: Flutter BSD, media_kit MIT plus **LGPL libmpv loaded dynamically**, fonts OFL, Rust crates.
- `README`: what it is, screenshots, install, the disclaimer (§8), supported WAHA versions.
- `CONTRIBUTING`:
  - Prerequisites: rustup, Flutter 3.50.1, `flutter_rust_bridge_codegen` 2.13.0, `just`.
  - Commands: `just setup`, `just codegen`, `just dev-mock`, `just test`.
- `CODE_OF_CONDUCT`, `SECURITY.md` (private disclosure), issue and PR templates, "good first issue" labels, GitHub Discussions.
- Translations through ARB files. Weblate later if the community grows.
- **Before the first public release:**
  - Register `switchloft.com`, `switchloft.app` and `switchloft.dev`, and claim `github.com/switchloft`.
  - Do a quick trademark search.
  - Optionally, tell the WAHA maintainer and ask to be listed as a community client.

---

## 13. Risk register

| # | Risk | Mitigation | Trigger to act |
|---|---|---|---|
| 1 | `media_kit` unmaintained (last release Dec 2025) | Pin; vendor a fork in `third_party/`; `fvp` fallback; images and voice don't depend on it | A build break or an unfixed playback bug |
| 2 | Cross-bubble selection unreliable in lazy reversed lists | Per-bubble selection + Copy action | Phase 0 result |
| 3 | Windows can't draw flag emoji | Bundle a COLR emoji font (adds a few MB) | Already decided |
| 4 | Linux screen readers weak in Flutter | Document; keep semantics complete; track upstream | User reports |
| 5 | FRB breaking changes | Pin 2.13.0; commit generated code; upgrade deliberately | New major |
| 6 | WAHA changes monthly | Nightly contract job; tolerant decoding (`Unknown` events, `Value` blobs); runtime capability learning | Contract job fails |
| 7 | Engine differences surprise users | Capability matrix plus per-engine fixtures; doctor checks | 501s in logs |
| 8 | Users get restricted by WhatsApp | No bulk in MVP; restriction banners; anti-ban guidance; disclaimers | — |
| 9 | Windows notification actions need app identity (AUMID/MSIX) | Verify in Phase 0 with the Velopack installer; register AUMID on the shortcut | Phase 0 result |
| 10 | Code-signing cost (Apple $99/yr) | SignPath for Windows (free); macOS signing is the owner's decision | Before v0.1 |
| 11 | Many sessions or servers (50+) | One WS per server, batched writes, indexed queries, mock load test | Perf CI |
| 12 | RAM budget missed on Linux | Measure early; tune image cache sizes; Impeller/Skia settings | Phase 0 |
| 13 | Name taken or challenged before launch | Register domains and the GitHub org now; quick trademark search; protocol crates stay `waha-*` but aren't published under those names without the maintainer's okay | Before v0.1 |

---

## 14. MVP definition of done (v0.3)
- [ ] Add/remove any number of servers; keys only in the keychain; scoped keys work.
- [ ] Every session state shown with an explanation and the right next step; QR, phone-code and passkey pairing work on a real phone.
- [ ] Config edits never drop webhooks, metadata or apps (test included).
- [ ] Unified inbox across ≥ 3 sessions on ≥ 2 servers; no duplicate @lid/@c.us threads.
- [ ] History paging and jump-to-date in a 10k-message chat at 60 fps.
- [ ] Every incoming message type renders; media survives the 180 s link expiry.
- [ ] Send text, reply, image, file and video; optimistic ticks reconcile; failures are retryable.
- [ ] Phone keeps notifying while the app is open and idle.
- [ ] Notifications, tray badge, start at login, ⌘K palette, full keyboard navigation.
- [ ] English and Arabic complete; every screen golden-tested in RTL.
- [ ] Signed installers for Windows and macOS, Flathub listing for Linux, auto-update working.
- [ ] §1 budgets met on all three OSes and enforced in CI.

---

## 15. Next steps (this week)
1. `git init`, push to a public GitHub repo, add LICENSE, README and CONTRIBUTING skeletons.
2. Scaffold `core/` (workspace + empty crates) and `app/` (Flutter desktop), wire FRB with a hello stream.
3. Build the Phase 0 spike (thread prototype, voice, video, notifications) against `waha-mock`.
4. Record a baseline of RAM and startup on all three OSes, then hold the go/no-go review.

## References
- [`research/sessions-auth-dashboard.md`](research/sessions-auth-dashboard.md): sessions, pairing, keys, dashboard gaps
- [`research/engines-config-infra.md`](research/engines-config-infra.md): engines, config, storage, observability
- [`research/sending-messages.md`](research/sending-messages.md): every send type and its limits
- [`research/receiving-chats-events.md`](research/receiving-chats-events.md): WebSocket, events, chats API
- [`research/contacts-groups-labels-profile.md`](research/contacts-groups-labels-profile.md): people, groups, labels, LIDs
- [`research/channels-status.md`](research/channels-status.md): channels and status
- [`research/apps-integrations-releases.md`](research/apps-integrations-releases.md): apps, integrations, changelog
- [`research/dashboard-and-ecosystem.md`](research/dashboard-and-ecosystem.md): pain points and competitors
- [`research/tech-stack.md`](research/tech-stack.md): framework comparison (written when Tauri was the pick; superseded by §0)
