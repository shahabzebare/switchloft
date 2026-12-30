# WAHA Research: Engines, Config & Infrastructure

Slice: **engines-config-infra**. Covers the engine comparison and feature-support matrix, storage and media options, the server environment config a desktop client should show, per-session proxy, engine-specific session config, and observability endpoints (ping, health, version, status, environment, stop, debug profiles, screenshot, Prometheus metrics, tracing).

Sources (all read in full):
`docs/how-to/engines`, `docs/engines` (+ `webjs`, `wpp`, `gows`, `noweb`, `venom`), `docs/how-to/storages`, `docs/how-to/config`, `docs/how-to/proxy`, `docs/how-to/observability`, `docs/how-to/development`. Endpoint details come from OpenAPI spec **WAHA 2026.10.1** (`openapi.json`). I also cross-checked these pages: `docs/how-to/waha-plus`, `docs/how-to/sessions` (screenshot, engine config sections), `docs/how-to/security` (media auth, scoped keys), `docs/how-to/events` (WS URL) and the changelog/blog (version gates).

**Checked against WAHA 2026.11.1** on 2026-12-16: the OpenAPI document and the changelog, plus `docs/how-to/engines` (no change) and `docs/how-to/proxy`. New for this slice, so §4 and gotcha 15 describe older servers:
- `config.proxy.scheme` is `http` (default), `https` or `socks5`. WEBJS and WPP ignore the user name and password for `socks5`.
- `config.proxy.server` and `WHATSAPP_PROXY_SERVER` also accept a full URL, `scheme://username:password@host:port`. **They can hold a password, so mask them too.**
- Ten `POST …/proxy/…` endpoints test a proxy. New env vars: `WHATSAPP_PROXY_SERVER_SCHEME` and `WAHA_WEBJS_BACKUP_INTERVAL`.

**Checked against WAHA 2026.12.1** on 2026-12-30: the OpenAPI document and the changelog. New for this slice, and nothing was removed:
- `GET /api/sessions/{session}` now declares `engine: { engine }` (`SessionDetailedInfo`), which gotcha 1 says the document lacked. It is still not on create or on the list.
- The changelog adds `config.ignore.bots` (ignore Meta AI's chats), but the document's `IgnoreConfig` doesn't have it yet.

---

## 1. Overview: what this slice means for the desktop app

1. **WAHA is a Node.js (NestJS) "glue layer" over 4 live engines.** The engine does the actual WhatsApp work. The REST API is "consistent", but **API responses and webhook payloads may differ significantly between engines**, and many endpoints and events are unsupported on some engines.
2. **The engine is chosen per server, not per session.** It is set with `WHATSAPP_DEFAULT_ENGINE` (default `WEBJS`). `POST /api/sessions` (`SessionCreateRequest`) has **no `engine` field**. The desktop app must therefore find out the engine **per server**, and every capability decision is keyed by `(server, engine)`.
3. **Plus and Core were merged in 2026.6.1.** Every former Plus feature (unlimited sessions, multimedia messages, all storages, built-in security, ...) is now free in `devlikeapro/waha`. `GET /api/server/version` still returns `tier` (`CORE`/`PLUS`). For a server older than 2026.6.1 with `tier=CORE`, the app should expect the old Core limits (see Gotchas).
4. **Observability is small but useful:** `/ping`, `/health`, `/api/server/version|status|environment|stop`, debug profilers (CPU, heap, browser trace; these need `WAHA_DEBUG_MODE=True`), `/api/screenshot` (WEBJS/WPP only), optional Prometheus `/metrics`, and W3C `traceparent` correlation on every response.
5. **Server config can only be read, not written, over the API.** `GET /api/server/environment` returns WAHA env vars. There is **no API to change env vars**; changing them means editing docker-compose/.env and restarting the container. Session-level config (proxy, debug, ignore, client, noweb/gows/webjs options, webhooks, metadata) **can** be edited through the Sessions API.

---

## 2. Engines

### 2.1 Engine summary

| Engine | Tech | Browser? | Status / notes | Upstream lib |
|---|---|---|---|---|
| **WEBJS** | Node.js + Puppeteer, runs real WhatsApp Web | Chromium/Chrome | **Default** if `WHATSAPP_DEFAULT_ENGINE` is unset. "Stable, reliable, and predictable." Docs say to read "How to avoid blocking" first. | devlikeapro/whatsapp-web.js (fork of pedroslopez) |
| **WPP** | Node.js + Puppeteer (wppconnect + wa-js) | Chromium/Chrome | New in **2026.3**. Not forked, used straight from upstream. `forwardMessage` supported from the start. | wppconnect-team/wppconnect, wa-js |
| **GOWS** | Go (whatsmeow), WebSocket, talks to WAHA over gRPC on a unix socket | None | "New generation", "future replacement for NOWEB". **Recommended by the Apps docs** ("recommended engine for reliable WhatsApp automation"). Has the richest FAILED-reason reporting (2026.10.1). | devlikeapro/gows-plus + devlikeapro/whatsmeow |
| **NOWEB** | Node.js/TypeScript (Baileys), WebSocket | None | Light: no Chromium, so less CPU and RAM. **Chats/contacts/messages need `config.noweb.store.enabled=true`.** | devlikeapro/Baileys (fork of WhiskeySockets) |
| VENOM | Puppeteer | yes | **DEPRECATED**. Do not offer it in the UI. | devlikeapro/venom |

`WHATSAPP_DEFAULT_ENGINE` values: `WEBJS | WPP | NOWEB | GOWS` (VENOM is deprecated). The config page still lists only "WEBJS, NOWEB, GOWS", which is stale; the dev page and the event schema enum list all four (`WEBJS, WPP, NOWEB, GOWS`).

### 2.2 Docker images (useful for a "deploy a server" helper/wizard)

| Image | CPU | Browser |
|---|---|---|
| `devlikeapro/waha:latest` | x86 | Chromium |
| `devlikeapro/waha:chrome` | x86 | Chrome (**supports video**, so pick it if you need to *receive* videos with browser engines) |
| `devlikeapro/waha:noweb` | x86 | None |
| `devlikeapro/waha:gows` | x86 | None |
| `devlikeapro/waha:arm` | ARM | Chromium |
| (none) | ARM | Chrome is not available |
| `devlikeapro/waha:noweb-arm` | ARM | None |

Tag pattern: `devlikeapro/{image}:{browser}[-cpu][-version]`. A version is pinned by adding `-{version}`. The old `devlikeapro/waha-plus` image is no longer needed.

### 2.3 Engine namespaces (storage isolation)

- `WAHA_NAMESPACE`: main storage (apps, API keys, shared config). Default = current engine name. **Recommended: `all`**, so apps and keys survive an engine switch.
- `WAHA_SESSION_NAMESPACE`: session auth/data storage. Default = engine name. Advanced; keep it unset. Changing it is **not backward compatible**. One documented use is to share auth between WEBJS and WPP (`WAHA_SESSION_NAMESPACE=webjs`).
- **Consequence for the app:** if the user switches a server's engine while `WAHA_NAMESPACE` is unset, sessions, API keys and apps will "disappear" (they live in another namespace). The app should warn about this.

### 2.4 Feature-support matrix (from `docs/how-to/engines#features`)

Legend: Y = supported, blank = not supported/not listed, `-` = not applicable, `#n` = an open GitHub issue is referenced. Footnote ¹: **NOWEB requires `config.noweb.store.enabled=true`** for chats, contacts and messages reads.

> **Note:** column order in the source tables varies (some are `WEBJS|WPP|GOWS|NOWEB`, others `WEBJS|WPP|NOWEB|GOWS`). Every table below is normalized to **WEBJS | WPP | NOWEB | GOWS**.
>
> **HTTP method mismatches between the docs matrix and OpenAPI 2026.10.1. Trust OpenAPI:** QR is `GET /api/{session}/auth/qr` (matrix says POST); session update is `PUT /api/sessions/{session}` (matrix says POST); reaction is `PUT /api/reaction` and star is `PUT /api/star` (matrix says POST); logout is `POST /api/sessions/{session}/logout` (matrix shows the deprecated `POST /api/sessions/logout`).

#### Sessions / Pairing
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| List / Get / Create / Update / Delete session | Y | Y | Y | Y |
| Start / Stop / Restart / Logout | Y | Y | Y | Y |
| `GET /api/screenshot` | Y | Y | - | - |
| `GET /api/sessions/{session}/me` | Y | Y | Y | Y |
| QR `GET /api/{session}/auth/qr` | Y | Y | Y | Y |
| Pairing code `POST /api/{session}/auth/request-code` | Y | Y | Y | Y |
| Passkey pairing, capping, timelock (2026.7+) | not in matrix | | | |

Events: `session.status`, `engine.event`, `state.change` are supported on all 4 engines.

#### Messages (send/receive)
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| sendText, sendSeen, edit msg (PUT), delete msg (DELETE) | Y | Y | Y | Y |
| sendImage, sendFile, sendVoice, sendVideo, sendSticker | Y | Y | Y | Y |
| `POST /api/sendList` | | | Y | Y |
| `POST /api/send/link-custom-preview` | | | Y | Y |
| `POST /api/forwardMessage` | Y (#588) | Y | Y | **no** |
| sendLocation, startTyping, stopTyping, presence, reaction, sendContactVcard, checkNumberStatus | Y | Y | Y | Y |
| `star` | Y | Y | Y | **no** |
| `GET /api/messages` (legacy) | Y | Y | Y¹ | **no** |
| `POST /api/send/buttons/reply` | Y | | | |
| `POST /api/{session}/media/convert/voice` / `convert/video` | Y | Y | Y | Y |

Events: `message`, `message.reaction`, `message.any`, `message.ack`, `message.edited`, `message.revoked` are supported on all engines. `message.waiting` is **WEBJS only**. (WEBJS `message.ack`: `config.webjs.tagsEventsOn` is described as "required for message.ack" (and presence.update in the schema). Treat ACK ticks on WEBJS as unreliable unless it is on.)

#### Status (stories)
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| Send text / image / voice / video status | Y | Y | Y | Y |
| `POST /api/{session}/status/delete` | | | Y | Y |
| `GET /api/{session}/status/new-message-id` | | | Y | Y |

#### Chats
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| Get chats, chats overview, chat picture, unread, read messages, get messages, get message by id | Y | Y | Y¹ | Y |
| Archive / Unarchive | Y | Y | Y¹ | **no** |
| `DELETE /api/{session}/chats/{chatId}` (delete chat) | Y | Y | | |
| Pin / Unpin message | Y | | Y | |
| Edit / Delete message | Y | Y | Y | Y |
| `DELETE .../chats/{chatId}/messages` (clear all) | Y | | | |

Event `chat.archive`: **WEBJS only**.

#### Contacts & LIDs
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| `GET /api/contacts/all`, `GET /api/contacts` | Y | Y | Y¹ | Y |
| `PUT /api/{session}/contacts/{chatId}` (update) | Y | | Y | Y |
| `GET /api/contacts/check-exists` | Y | Y | Y | Y |
| `GET /api/contacts/about` | Y | Y | | |
| `GET /api/contacts/profile-picture` | Y | Y | Y | Y |
| Block / Unblock | Y | Y | | |
| LIDs: list, count, lid->pn, pn->lid | Y | Y | Y¹ | Y |

#### Channels (newsletters)
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| Search by view | Y | | Y | Y |
| Search by text, views/countries/categories, preview messages, get channel, list channels | Y | Y | Y | Y |
| Create channel | #439 | Y | Y | Y |
| Delete channel | | Y | Y | |
| Get channel messages (`/chats/{ChannelID}/messages`) | Y | Y | Y (#433) | |
| Send text / image / video to channel | Y | Y | Y | Y |
| Send poll to channel | | | | |
| Receive text/media | Y | Y | Y | Y |
| Receive polls | | | Y | |
| Receive poll votes / reactions in my channel | | | | |
| Follow/unfollow, mute/unmute | | Y | | Y |
| Admin invite/revoke/accept/demote | | | | |

#### Groups
All group endpoints are supported on all 4 engines, **except**:
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| `DELETE /api/{session}/groups/{id}` | Y | Y | | |
| `PUT .../settings/security/member-share-history-mode` | Y | | Y | Y |
| (GET of member-share-history-mode: matrix says all, but the 2026.9 blog says "Not available on WPP") | ? | ? | | |
| `participants/v2/tags` (GET all, GET one, GET my, PUT my) | Y | | Y | Y |

Group events: `group.v2.join`, `group.v2.leave`, `group.v2.participants`, `group.v2.participants.join-request`, `group.v2.update` are supported on all engines. `group.v2.participants.tag` is supported on all except WPP. Legacy `group.join` is WEBJS + NOWEB only; `group.leave` is WEBJS only.

#### Presence
| API | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| `POST /api/{session}/presence`, `GET /presence/{chatId}`, `POST /presence/{chatId}/subscribe` | Y | Y | Y | Y |
| `GET /api/{session}/presence` (all subscribed) | | Y | Y | Y |

Event `presence.update` is supported on all engines.

#### Labels (WhatsApp Business)
All 7 label APIs are supported on all engines. Events: `label.upsert` and `label.deleted` are **NOWEB + GOWS** only. `label.chat.added` and `label.chat.deleted` are **WPP + NOWEB + GOWS** (not WEBJS).

#### Event messages, polls, calls
| API / Event | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| `POST /api/{session}/events` (send event message) | | | | Y |
| `event.response`, `event.response.failed` | | | | Y |
| `POST /api/sendPoll` | Y | Y | Y | Y |
| `POST /api/sendPollVote` | Y | | | Y |
| `poll.vote` | Y | Y | Y | Y |
| `poll.vote.failed` | Y | | Y | Y |
| `POST /api/{session}/calls/reject` | Y | Y | Y | Y |
| `call.received` | Y | Y | Y | Y |
| `call.accepted` | | | Y | Y |
| `call.rejected` | Y (only when rejected via API) | | Y | Y |

#### Storages
| Storage | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| Local - Session | Y | (blank) | Y | Y |
| Local - Media | Y | (blank) | Y | Y |
| PostgreSQL - Session | Y | (blank) | Y | Y |
| PostgreSQL - Media | Y | (blank) | Y | Y |
| S3 - Media | Y | (blank) | Y | Y |
| MongoDB - Session (**deprecated**) | Y | (blank) | Y | **No** |

The WPP column is empty in the source. Most likely the table was not updated when WPP was added, but this is **unconfirmed** (see Gotchas).

#### Not covered by the docs matrix
Profile (`/api/{session}/profile*`), passkey pairing, capping/timelock, API keys, apps, `groups/refresh`, `POST chats/overview`, `GET /api/{session}/new-message-id`, `sendButtons`, `sendLinkPreview`, `participants/v2`. Engine support for these is **unknown**. Engines that lack a method throw `NotImplementedByEngineError` (dev docs), so the app must handle a "not implemented" error at runtime (see section 8.1).

### 2.5 Engine-specific session config (`config.*` in POST/PUT `/api/sessions`)

| Field | Engine | Type / default | Meaning / UI notes |
|---|---|---|---|
| `config.webjs.tagsEventsOn` | WEBJS | bool, `false` | Emits special `tag:*` engine events, "required for presence.update and message.ack". **May hurt performance and stability.** |
| `config.noweb.markOnline` | NOWEB | bool, `true` (marked required in schema) | Send online presence when the session starts. Needed to get notifications on the phone. |
| `config.noweb.store.enabled` | NOWEB | bool, `false` | **Must be true** for chats/contacts/messages APIs. **Do not change it after the QR scan** (risks losing chat history). |
| `config.noweb.store.fullSync` | NOWEB | bool, `false` | `false` gives about 3 months of history; `true` emulates desktop and gives about 1 year (max 100K msgs/chat). Set it before pairing. |
| `config.gows.storage.messages / groups / chats / labels / contacts / messageSecrets` | GOWS | bool or null (null/omitted = enabled) | Turn local storage off per data type. `contacts=false` means no contact names, no push-name events, and "send status to all contacts" breaks. `messageSecrets=false` means incoming poll votes, event responses and bot messages can't be decrypted and own poll votes can't be sent. (GOWS storage toggle in 2026.1; contacts/messageSecrets flags in 2026.8.1.) |

Generic session config fields (all engines), from the `SessionConfig` schema:
- `proxy` = `ProxyConfig { server* (host:port, no scheme), username?, password? }` (see section 4)
- `debug: bool` (default false): per-session debug logs, equivalent to `WAHA_LOG_LEVEL=debug` for that session
- `ignore: { status?, groups?, channels?, broadcast? }`: drops events and **storage writes (GOWS/NOWEB)** for those chat types. Sending is not limited, and `engine.event` is not filtered.
- `client: { deviceName?, browserName? }`: how the session shows up in "Linked Devices" (see the env equivalents in section 5.3)
- `metadata: object`: echoed in every webhook/event
- `webhooks: WebhookConfig[]` (other slice)
- `apps` (top level of the create/update request, other slice)

Session status enum (2026.10.1): `STOPPED | STARTING | SCAN_QR_CODE | PASSKEY_REQUIRED | PASSKEY_CONFIRMATION_REQUIRED | WORKING | FAILED`.

### 2.6 Engine-specific global env (server-level; read-only from the app)

**WEBJS:** `WAHA_WEBJS_PUPPETER_ARGS` (custom puppeteer args, e.g. `--single-process`; "use with caution").

**NOWEB:**
- `WAHA_NOWEB_WA_VERSION` = exact `2.3000.x` | `auto-web` (recommended, since 2026.8.1) | `auto-baileys`. WAHA uses the higher of the fetched/set version and the built-in one.
- `WAHA_NOWEB_WA_VERSION_FORCE=True` always uses the set version (default False).

**GOWS:**
- `GODEBUG=netdns=go|cgo` (DNS resolver; switch to `go` on DNS issues; can be paired with docker `dns:`)
- Device props (sent at device link; changing them needs a container restart **and re-pairing** (logout + scan)). Unset by default; the value `null` unsets explicitly:
  - `WAHA_GOWS_DEVICE_REQUIRE_FULL_SYNC`
  - `WAHA_GOWS_DEVICE_HISTORY_SYNC_FULL_SYNC_DAYS_LIMIT`, `..._FULL_SYNC_SIZE_MB_LIMIT`, `..._STORAGE_QUOTA_MB`, `..._INLINE_INITIAL_PAYLOAD_IN_E2EE_MSG`, `..._RECENT_SYNC_DAYS_LIMIT`, `..._INITIAL_SYNC_MAX_MESSAGES_PER_CHAT`, `..._THUMBNAIL_SYNC_DAYS_LIMIT`
  - Feature flags `WAHA_GOWS_DEVICE_HISTORY_SYNC_SUPPORT_*` (CALL_LOG_HISTORY, BOT_USER_AGENT_CHAT_HISTORY, CAG_REACTIONS_AND_POLLS, BIZ_HOSTED_MSG, RECENT_SYNC_CHUNK_MESSAGE_COUNT_TUNING, HOSTED_GROUP_MSG, FBID_BOT_CHAT_HISTORY, ADD_ON_HISTORY_SYNC_MIGRATION, MESSAGE_ASSOCIATION, GROUP_HISTORY, GUEST_CHAT, MANUS_HISTORY, HATCH_HISTORY), plus `..._ON_DEMAND_READY`, `..._COMPLETE_ON_DEMAND_READY`
  - By default GOWS syncs **the full history (years)**. That causes proxy bandwidth use and DB bloat, so the DAYS/MAX limits are worth suggesting.
- `WAHA_GOWS_STATUS_PARTICIPANTS_BATCH_SIZE=500` (lower it on gRPC timeouts when posting status to large contact lists)
- `WAHA_GOWS_LINK_PREVIEW_TIMEOUT=10s` (Go duration; if it is exceeded, the message is sent without a preview) (2026.7.2)
- `WAHA_GOWS_KEEPALIVE_INTERVAL_MIN / _MAX` (Go durations; default whatsmeow 20s-30s). Lower them (e.g. 8s/12s) when residential/rotating proxies cause "Keepalive timed out -> reconnect loops" (session flapping). The max must be > min, otherwise max = min + 10s. (2026.8.1)
- Dev only: `WAHA_GOWS_PATH`, `WAHA_GOWS_SOCKET`. GOWS pprof listens on port 6060 when `WAHA_DEBUG_MODE=True` (and the port is exposed).

### 2.7 GOWS FAILED reasons (2026.10.1+): needed for a good session-status UI

When WhatsApp rejects the connection permanently, GOWS stops reconnecting and the session goes to `FAILED`. The `session.status` payload carries `payload.data.reason`:

```json
{ "event": "session.status", "session": "default",
  "payload": { "status": "FAILED",
    "data": { "reason": { "event": "TemporaryBan", "Code": 101, "Expire": 86400000000000 } } } }
```

`reason.event` is always set. The other fields are PascalCase and depend on the event:

| reason.event | Fields | Meaning | Action to suggest in UI |
|---|---|---|---|
| `LoggedOut` | `Reason` | Unpaired: logged out from the phone, account locked, or banned. Session data wiped. | **Logout + Start, re-pair** |
| `TemporaryBan` | `Code`, `Expire` | Account (not session) temporarily banned | **Wait out `Expire` (a duration counted from the event), then Restart.** Re-pairing does NOT help. |
| `ClientOutdated` | - | 405, client version rejected | **Update WAHA** |
| `StreamReplaced` | - | Another client uses the same keys (two WAHA instances share a store) | Make sure only one instance runs it, then Restart |
| `ConnectFailure` | `Reason`, `Message`, `Raw` | Other connect failure | Restart; if it repeats, Logout + Start |
| `CATRefreshError` | - | Meta crypto token refresh failed (413/414), rare | Restart |

`Reason` codes (LoggedOut/ConnectFailure): 400 generic; 401 logged out from another device; **402 temp ban; 403 locked/primary device gone; 406 banned** (WhatsApp treats 402/403/406 all as a ban); 405 client too old; 409 user agent rejected; 413/414 Meta token; 415 not found; 418 client unknown; 500/503 server errors (**auto-reconnect, does not FAIL**); 501 experimental.

TemporaryBan: `Expire` is **how long the ban lasts**, in **nanoseconds** (divide by 1e9 to get seconds; 0 = unknown). It is a duration, not a point in time: whatsmeow, which GOWS is built on, declares `TemporaryBan.Expire` as a Go `time.Duration` set from the `expire` attribute in seconds (`types/events/events.go` and `connectionevents.go`, checked at whatsmeow commit 3fe87b2), and Go serialises a `time.Duration` as nanoseconds. So the ban ends at the event's `timestamp` plus `Expire` (#181). `Code` values: 101 too many msgs to non-contacts; 102 too many blocks; 103 too many groups with non-contacts; 104 same message to too many people; 106 too many broadcast-list msgs; other = possible ToS violation. Repeated temp bans can lead to a permanent ban (406). See also the "Reachout Timelock" soft restriction (`me.reachoutTimelock`, `GET /api/sessions/{s}/timelock`, plus `me.messageCapping`, `GET /api/sessions/{s}/capping`).

Recoverable drops (503, 500, keepalive timeouts): the status goes `STARTING`, then back to `WORKING`. The UI should **not** alarm on a short STARTING.

---

## 3. Storage & Media

### 3.1 Session storage (auth + engine data)
| Option | Env | Notes |
|---|---|---|
| Local files (default) | mount `/app/.sessions`; `WAHA_LOCAL_STORE_BASE_DIR` (default `/app/.sessions`); `WAHA_SQLITE_ENGINE=sqlite3`(default) or `better-sqlite3` | "Well-tested even for production with multiple sessions". **Without a mounted volume, sessions are lost on container restart.** Layout: `.sessions/{namespace}/waha.sqlite3` (main DB), `.sessions/{session_namespace}/{session}/` (per session). NOWEB store: `.sessions/noweb/{session}/store.sqlite3` (do not open it while running). |
| PostgreSQL | `WHATSAPP_SESSIONS_POSTGRESQL_URL=postgres://...?...sslmode=disable` | Creates **multiple databases**: `waha_{namespace}` + `waha_{session_namespace}_{session}` per session. The DB user needs CREATE/DROP DATABASE. For >100 sessions raise `max_connections` (e.g. 3000). |
| MongoDB (**deprecated**) | `WHATSAPP_SESSIONS_MONGO_URL` | Not supported on GOWS. Same multi-DB layout. WEBJS+Mongo may need `WAHA_ZIPPER=ZIPUNZIP`. |

Multiple workers sharing one DB **must** each set a unique `WAHA_WORKER_ID`. Workers restore their own sessions on restart.

### 3.2 Media storage (received files)
| Option | Env | Notes |
|---|---|---|
| Local (default) | `WHATSAPP_FILES_FOLDER` (default `/tmp/whatsapp-files`), `WHATSAPP_FILES_LIFETIME` (**default 180 s**; `0` = keep forever) | By default **files are deleted 180 s after download**. Mount the folder to persist it. |
| PostgreSQL | `WAHA_MEDIA_STORAGE=POSTGRESQL`, `WAHA_MEDIA_POSTGRESQL_URL` | Adds a `media` table in each session DB |
| S3 (any compatible: AWS, MinIO, DO Spaces) | `WAHA_MEDIA_STORAGE=S3`, `WAHA_S3_REGION`, `WAHA_S3_BUCKET`, `WAHA_S3_ACCESS_KEY_ID`, `WAHA_S3_SECRET_ACCESS_KEY`, `WAHA_S3_ENDPOINT` (non-AWS), `WAHA_S3_FORCE_PATH_STYLE` (non-AWS), `WAHA_S3_PROXY_FILES` | `PROXY_FILES=False` (default): `media.url` is a **pre-signed S3 URL**. `True`: WAHA proxies it (served under `/api/s3/...`). S3 object metadata: `x-amz-meta-waha-session`, `-chat-id`, `-message-id`, `-created-at` (ms), `-media-filename` (**percent-encoded**, decode it; fixed for non-ASCII in 2026.10.1). |

`WAMedia` payload shape (in messages/events):
```json
"media": { "url": "http://host:3000/api/files/{messageId}.{ext}" | null,
           "mimetype": "image/jpeg", "filename": "x.pdf" | null,
           "s3": { "Bucket": "...", "Key": "default/false_...oga" } /* only with S3 */,
           "error": null /* object if download failed */ }
```

### 3.3 Media download control (2026.8.2)
- `WAHA_EVENTS_DOWNLOAD_MEDIA` (default true) and `WAHA_EVENTS_DOWNLOAD_MEDIA_MIMETYPES` (comma list, prefix match, e.g. `audio,image/png`): for webhooks and websockets.
- `WAHA_API_DOWNLOAD_MEDIA` (default true) and `WAHA_API_DOWNLOAD_MEDIA_MIMETYPES`: for API reads. **The per-request query params `downloadMedia=true|false` and `downloadMediaMimetypes=...` always win.** They exist on `GET /api/{session}/chats/{chatId}/messages`, `GET .../messages/{messageId}`, `GET /api/messages`, and `GET /api/{session}/channels/{id}/messages/preview` (default `false` there).
- Deprecated fallbacks: `WHATSAPP_DOWNLOAD_MEDIA`, `WHATSAPP_FILES_MIMETYPES`.
- When a file is not downloaded, the message still has `hasMedia: true` and `media.mimetype`/`filename`, but **`media.url = null`**.

### 3.4 Media file serving & auth
- Files are served at `GET /api/files/{file}` (and `/api/s3/...` when S3 proxying is on). These routes are **not in the OpenAPI spec** but are documented and counted in metrics.
- Auth: `X-Api-Key` header, **or** the query param `?x-api-key=...` (lowercase) for `<img src>` use. The docs warn: never put the admin key in a URL. Use a **media-only key** instead:
  - `POST /api/keys/media {session}` returns a key with all actions false that can only download that session's files. Idempotent (returns the same key on repeat calls). 422 if the session does not exist. (2026.7.1)
  - `POST /api/keys/control {session}` returns a control-only key ("can only open QR code and screenshot").
- `WHATSAPP_API_KEY_EXCLUDE_PATH=api/files/(.*)` disables auth for media. File names contain a random part and there is no list-files API.
- `media.url` host is built from `WAHA_BASE_URL` (default `{WHATSAPP_API_SCHEMA}://{WHATSAPP_API_HOSTNAME}:{WHATSAPP_API_PORT}`, i.e. often `http://localhost:3000`). **The desktop app must rewrite the URL origin to the server URL the user configured** when the origin is unreachable or differs.

### 3.5 Media conversion endpoints (tag `🖼️ Media`; all engines)
| Method | Path | Body | Response |
|---|---|---|---|
| POST | `/api/{session}/media/convert/voice` | `VoiceFileDTO { url?: string, data?: base64 }` | 200 `audio/ogg; codecs=opus` binary **or** JSON `Base64File {mimetype, data}` (content negotiation via `Accept`) |
| POST | `/api/{session}/media/convert/video` | `VideoFileDTO { url?: string, data?: base64 }` | 200 `video/mp4` binary or JSON `Base64File` |

Use: convert a recorded or picked file into the WhatsApp-native format before `sendVoice`/`sendVideo` (those also accept a `convert: true` flag, see the messaging slice). This lets the desktop app avoid bundling ffmpeg.

---

## 4. Proxy

Use cases: QR scan failures, long loading, instant logout or FAILED right after the scan, notably for **Indian numbers**. The fix is a proxy close to the phone number's country, or running WAHA on a home network and exposing it via ngrok ("Tunneling").

**Global (env, read-only from the app):**
- `WHATSAPP_PROXY_SERVER=host:port` (no scheme), `WHATSAPP_PROXY_SERVER_USERNAME`, `WHATSAPP_PROXY_SERVER_PASSWORD`
- `WHATSAPP_PROXY_SERVER_LIST=h1:p,h2:p,...`: round-robin across sessions
- `WHATSAPP_PROXY_SERVER_INDEX_PREFIX=proxy-`: session `proxy-3` gets the 3rd list entry (1-based, from the docs example)

**Per session (editable from the app):** `config.proxy = { server: "host:port", username?, password? }` in `POST /api/sessions` / `PUT /api/sessions/{session}`. **Per-session proxy overrides the env proxy.**

Notes:
- Only `host:port` is documented. There is no scheme and no SOCKS/HTTP selection in the docs. Whether SOCKS5 works is **not documented**.
- Proxy changes go into session config. Whether a running session picks them up without a restart is not documented. Assume a **restart is needed** (UI: "Save & restart").
- GOWS + residential/rotating proxies: suggest the `WAHA_GOWS_KEEPALIVE_INTERVAL_*` tweak if the session flaps. Geonode may cause reconnects (#751).
- `GET /api/sessions` returns `config.proxy` **including the password** in plain JSON (`proxy` is part of `SessionConfig`). The app must mask it in the UI and logs.

---

## 5. Server environment config the app should surface (read-only "Server Info / Doctor")

`GET /api/server/environment` (default `all=false`, which returns WAHA-related vars only) can drive a **Server Config inspector** with explanations and health warnings. Grouped list:

### 5.1 Common / networking
`WHATSAPP_API_PORT` (or `PORT`, default 3000), `WHATSAPP_API_HOSTNAME` (default localhost), `WHATSAPP_API_SCHEMA` (affects only the `media.url` scheme), `WAHA_BASE_URL` (media.url base), `WAHA_PUBLIC_URL` (public dashboard link), `TZ` (default UTC), `WAHA_DEBUG_MODE` (enables debug endpoints), `WAHA_HTTP_STRICT_MODE` (seen in dev docs, not explained).

### 5.2 Logging & tracing
`WAHA_LOG_FORMAT=PRETTY|JSON`, `WAHA_LOG_LEVEL=error|warn|info|debug|trace` (no debug/trace in prod), `WAHA_HTTP_LOG_LEVEL` (access log), `DEBUG=1` (shortcut for debug, overrides). OTEL defaults: `OTEL_SERVICE_NAME=waha`, `OTEL_TRACES_EXPORTER=none`, `OTEL_METRICS_EXPORTER=none`, `OTEL_LOGS_EXPORTER=none`, `OTEL_RESOURCE_ATTRIBUTES=service.version=..,service.engine=..,service.platform=..`. Set `OTEL_TRACES_EXPORTER=otlp` plus `OTEL_EXPORTER_OTLP_*` to export.

### 5.3 Sessions
`WHATSAPP_DEFAULT_ENGINE`, `WAHA_AUTO_START_DELAY_SECONDS` (0; suggest 5 for many WEBJS sessions), `WAHA_PRINT_QR` (True), `WAHA_WORKER_ID`, `WHATSAPP_RESTART_ALL_SESSIONS` (False), `WAHA_WORKER_RESTART_SESSIONS` (True), `WHATSAPP_START_SESSION=s1,s2`, `WAHA_ZIPPER`, `WAHA_NAMESPACE`, `WAHA_SESSION_NAMESPACE`, `WAHA_LOCAL_STORE_BASE_DIR`, `WAHA_SQLITE_ENGINE`, `WHATSAPP_SESSIONS_POSTGRESQL_URL`, `WHATSAPP_SESSIONS_MONGO_URL`.
- Device name: `WAHA_CLIENT_DEVICE_NAME`, `WAHA_CLIENT_BROWSER_NAME` (use a real browser name: Chrome/Firefox/IE/Opera/Safari/Edge; GOWS also accepts `Desktop`, which shows only the device name). An unknown browser shows "Other device". **Custom device names apply only to QR; pairing code is likely to fail with a custom device name.** Per-session equivalent: `config.client {deviceName, browserName}`.
- Ignore defaults: `WAHA_SESSION_CONFIG_IGNORE_STATUS|GROUPS|CHANNELS|BROADCAST` (used unless the session sets `config.ignore`).
- Presence: `WAHA_PRESENCE_AUTO_ONLINE` (default on), `WAHA_PRESENCE_AUTO_ONLINE_DURATION_SECONDS=90`. Any API call to WhatsApp marks the session online for 90 s. Typing is **not** sent automatically.

### 5.4 Apps / jobs (other slice; listed here for the inspector)
`WAHA_APPS_ENABLED`, `WAHA_APPS_ON`, `WAHA_APPS_OFF`, `REDIS_URL`, `WAHA_API_KEY_PLAIN`, `WAHA_APPS_CHATWOOT_*`, `WAHA_CHATWOOT_*`, `WAHA_APPS_JOBS_*` (concurrency 50, attempts 3, backoff exponential/1000 ms, retention...). Jobs dashboard at `/jobs`.

### 5.5 Webhooks (global)
`WHATSAPP_HOOK_URL`, `WHATSAPP_HOOK_EVENTS` (`*` not advised in prod), `WHATSAPP_HOOK_HMAC_KEY`, `WHATSAPP_HOOK_RETRIES_POLICY`, `WHATSAPP_HOOK_RETRIES_DELAY_SECONDS`, `WHATSAPP_HOOK_RETRIES_ATTEMPTS`, `WHATSAPP_HOOK_CUSTOM_HEADERS=H1:V;H2:V`. **A global webhook does NOT appear in `session.config`**, so the app should show it separately (from the environment) as "server-wide webhook".

### 5.6 Swagger / Dashboard / Security / HTTPS
`WHATSAPP_SWAGGER_ENABLED|USERNAME|PASSWORD|NO_PASSWORD|CONFIG_ADVANCED|TITLE|DESCRIPTION|EXTERNAL_DOC_URL|...`, `WAHA_DASHBOARD_ENABLED|USERNAME|PASSWORD|NO_PASSWORD`, `WAHA_API_KEY` (plain or `sha512:{hash}`), `WHATSAPP_API_KEY` (alias), `WAHA_NO_API_KEY`, `WHATSAPP_API_KEY_EXCLUDE_PATH` / `WAHA_API_KEY_EXCLUDE_PATH` (comma list, no leading `/`, regex allowed, e.g. `api/files/(.*),ping,health`), built-in HTTPS (**deprecated**; use nginx): `WAHA_HTTPS_ENABLED`, `WAHA_HTTPS_PATH_KEY|CERT|CA`.

### 5.7 Files / Media / Health / Metrics
See sections 3.2 and 3.3. Health: `WHATSAPP_HEALTH_MEDIA_FILES_THRESHOLD_MB=100`, `WHATSAPP_HEALTH_SESSIONS_FILES_THRESHOLD_MB=100`, `WHATSAPP_HEALTH_MONGODB_TIMEOUT=5000`. Prometheus: `WAHA_PROMETHEUS_ENABLED|PATH|METRIC_PREFIX|HTTP_DURATION_BUCKETS|TRACK_EVENTS|USERNAME|PASSWORD`.

### 5.8 Suggested "Doctor" checks (computed client-side from env + version + health)
| Check | Condition | Message |
|---|---|---|
| Media expires | `WAHA_MEDIA_STORAGE` unset/LOCAL and `WHATSAPP_FILES_LIFETIME` != 0 | "Media files are deleted after N s; the app caches media locally, but old media may need re-download." |
| No API key | `WAHA_NO_API_KEY=True` or the key-less request succeeded | Security warning |
| Engine switch risk | `WAHA_NAMESPACE` unset | "Switching engine will hide sessions/keys; set WAHA_NAMESPACE=all" |
| MongoDB | `WHATSAPP_SESSIONS_MONGO_URL` set | "Deprecated, migrate to PostgreSQL" |
| Debug logs in prod | `WAHA_LOG_LEVEL` in debug/trace or `DEBUG=1` | Perf warning |
| Old server | version < 2026.6.1 and tier CORE | "Limited features (sessions/media/storages); update" |
| NOWEB store off | engine NOWEB and session `config.noweb.store.enabled != true` | "Chats/contacts/history unavailable for this session" |
| GOWS full history | engine GOWS and no `WAHA_GOWS_DEVICE_HISTORY_SYNC_*_LIMIT` | Info: big initial sync |
| Disk space | `/health` `*.space` `free` close to `threshold` | Warning |
| Metrics off | `WAHA_PROMETHEUS_ENABLED` not true | Info: enable it for charts |

---

## 6. Observability endpoints (full table)

| Method | Path | Purpose | Params / body | Response (key fields) | Auth | Engine | Plus-only |
|---|---|---|---|---|---|---|---|
| GET | `/ping` | Liveness | - | `{ "message": "pong" }` | **No API key** (no `security` in spec) | all | no |
| GET | `/health` | Health indicators | - | 200 `{status:"ok", info:{}, error:{}, details:{}}`; **503** with `status:"error"`; `status` can be `shutting_down` | API key (unless excluded via `WAHA_API_KEY_EXCLUDE_PATH=health`) | all | no |
| GET | `/api/server/version` | Version, engine, tier | - | `WAHAEnvironment { version, engine, tier, browser, platform, worker:{id} }` | API key | all | no |
| GET | `/api/version` | **DEPRECATED** alias | - | same | API key | all | no |
| GET | `/api/server/status` | Start time + uptime | - | `{ startTimestamp (ms), uptime (ms), worker:{id} }` | API key | all | no |
| GET | `/api/server/environment` | WAHA env vars | `all` (bool, default false; true = **all** process env) | flat object `{VAR: "value"}` (untyped in spec) | API key | all | no |
| POST | `/api/server/stop` | Stop the server (Docker restarts it if `restart:` is set) | body `StopRequest { force?: bool=false }` | 201 `{ stopping: true }` | API key | all | no |
| GET | `/api/server/debug/cpu` | Node CPU profile (`.cpuprofile`) | `seconds` (default 30) | binary file | API key + **`WAHA_DEBUG_MODE=True`** | all | no |
| GET | `/api/server/debug/heapsnapshot` | Node heap snapshot | - | binary file | API key + debug mode | all | no |
| GET | `/api/server/debug/browser/trace/{session}` | Puppeteer trace.json (chrome://tracing, trace.cafe) | `seconds*` (30), `categories*` (array, default `['*']`) | binary file; takes `seconds` to return; **one trace per browser at a time** | API key + debug mode | **WEBJS only** (docs); WPP not stated | no |
| GET | `/api/screenshot` | Screenshot of the WhatsApp Web page | `session*` (query, default `default`) | `image/jpeg` binary, or with `Accept: application/json`: `{mimetype, data(base64)}` | API key (or scoped **control** key) | **WEBJS, WPP only** | no |
| GET | `/metrics` | Prometheus text | - | `waha_*` metrics (see below) | **Not** API-key protected; optional basic auth (`WAHA_PROMETHEUS_USERNAME/PASSWORD`); **404 when disabled**; path configurable (`WAHA_PROMETHEUS_PATH`) | all | no (2026.8.2+) |
| - | port `6060` `/debug/pprof/*` | GOWS Go pprof | - | pprof | Separate port, needs debug mode + port mapping | GOWS | no |

Related, not observability-tagged but useful here:

| Method | Path | Purpose | Notes |
|---|---|---|---|
| POST | `/api/keys/media` | Get or create a session media-download-only key | body `{session}`; returns `ApiKeyDTO {id,key,isActive,isAdmin,session,actions}`; idempotent; 422 if no session |
| POST | `/api/keys/control` | Get or create a session control-only key (QR + screenshot) | same shape |
| GET | `/api/sessions/{s}/capping` | New-chat quota `{cappingStatus: NONE/FIRST_WARNING/SECOND_WARNING/CAPPED (open set), totalQuota(-1=no cap), usedQuota, cycleStart, cycleEnd}` | also in `me.messageCapping`, pushed via `session.status` |
| GET | `/api/sessions/{s}/timelock` | Reachout timelock (cause of send error 463) `{enforcementType, ...}` | also in `me.reachoutTimelock`, pushed via `session.status` (`WORKING` + `data.reachoutTimelock`) |

### 6.1 Health payload details
Indicators: `mediaFiles.space` and `sessionsFiles.space` `{status:"up"|"down", path, diskPath, free (bytes), threshold (bytes)}`, plus `mongodb` `{status, message|error}` when Mongo is used. The spec's examples also mention `database`/`redis` keys, so treat indicator names as an **open set** and render them generically.

### 6.2 Prometheus metrics (prefix `waha_` by default; each has a `worker` label)
- `waha_up` (1), `waha_info{version,tier,engine,platform}` (1)
- `waha_http_requests_total{method,status}`, `waha_http_request_duration_seconds{method,status}` (histogram; covers `/api`, `/mcp`, `/api/files/`, `/api/s3/`, but not static routes)
- `waha_sessions{status,engine}`, `waha_session_status{session,status,engine}` (always 1, STOPPED included)
- `waha_session_status_change_timestamp_seconds{session}` (time in status = now - value)
- `waha_session_activity_timestamp_seconds{session}`
- `waha_events_total{session,event}` (tracks `WAHA_PROMETHEUS_TRACK_EVENTS`, default `message.any`; wildcards `*`, `message.*`). **Tracking events makes the server process them (incl. media downloads) even with no consumer.**
- Node process metrics (CPU, memory, event loop, GC), incl. `waha_process_start_time_seconds`.

### 6.3 Tracing
Every response carries a `traceparent: 00-{32hex}-{16hex}-01` header. Every log line for that request has `trace_id`/`span_id`. A client may send its own `traceparent` (validated; WAHA starts a new trace if it is invalid). Nothing is exported by default.

### 6.4 Events relevant to this slice
- `session.status`: payload `WASessionStatusBody { name, status, statuses: [{status, timestamp}], data? }`. `data`: PASSKEY_REQUIRED gives the WebAuthn challenge; PASSKEY_CONFIRMATION_REQUIRED gives `{code}`; WORKING gives `{reachoutTimelock}` when restricted; FAILED on GOWS gives `{reason}` (section 2.7).
- `engine.event`: raw engine event `{ event: "{{engine.EventName}}", data: {...} }`. **Not included in `events=*`** on the WebSocket; it must be requested explicitly (`/ws?session=*&events=*&events=engine.event`). Not filtered by `config.ignore`.
- `state.change`: **deprecated** internal engine state (not the session status).
- Every event envelope: `{ id (evt_ ULID), timestamp (ms), session, metadata, engine: "WEBJS"|"WPP"|"NOWEB"|"GOWS", event, payload, me, environment: {version, engine, tier, browser, platform, worker} }`. **The app can learn the engine and version from any event.**
- WebSocket: `ws(s)://host/ws?x-api-key=...&session=*&events=...`. Since 2026.10.1 the x-api-key is redacted from WS connection logs.

---

## 7. Plan / version limitations

- **2026.6.1+**: no Plus/Core split. Everything is free (unlimited sessions, multimedia, all storages, security). For each endpoint in this slice, `Plus-only` = **no** on current servers.
- **< 2026.6.1 with `tier: CORE`**: former Plus features were missing. The docs list "unlimited sessions, multimedia messages, all storages, built-in security, and more", but the exact per-endpoint list is **not in the docs read**. The app should detect `tier=CORE` with version < 2026.6.1, show an "upgrade recommended" banner, and rely on runtime errors.
- Feature version gates relevant here (from the changelog/blog): per-session API keys **2026.1**; WPP engine **2026.3**; scoped media/control keys, passkey pairing, reachout timelock **2026.7**; `WAHA_GOWS_LINK_PREVIEW_TIMEOUT` **2026.7.2**; GOWS keepalive env, GOWS storage.contacts/messageSecrets, NOWEB `auto-web` **2026.8.1**; Prometheus `/metrics`, OTEL traceparent, granular media download env **2026.8.2**; GOWS `FAILED` with `reason` **2026.10.1**.

---

## 8. UI/UX recommendations for the desktop app

### 8.1 Capability system (P0, foundational)
1. When connecting to a server, call `GET /api/server/version` and store `{version, engine, tier, browser, platform, worker.id}`. Re-check on reconnect and whenever an event's `environment.version` or `engine` differs.
2. Ship a **static capability table** (generated from section 2.4) keyed by `engine` and each `feature` (`chat.archive`, `chat.delete`, `msg.forward`, `msg.star`, `msg.pin`, `chat.clear`, `contact.block`, `contact.about`, `contact.update`, `status.delete`, `poll.vote`, `event.message`, `channel.create`, `channel.delete`, `channel.follow`, `channel.mute`, `channel.searchByView`, `group.delete`, `group.tags`, `group.shareHistory`, `presence.listAll`, `screenshot`, `debug.browserTrace`, `list.send`, `linkCustomPreview`, `buttons.reply`, ...). Also include version gates (section 7).
3. **Hide** actions that make no sense on the engine (e.g. screenshot on NOWEB/GOWS). **Disable with a tooltip** ("Not supported by GOWS engine") for features users expect (e.g. Archive on GOWS, Forward on GOWS), so users understand why.
4. **Runtime override:** if a call returns a "not implemented by engine" error (`NotImplementedByEngineError`, presumably a 501/4xx; the exact status is not documented), mark the feature unsupported for that `(server, engine, version)` in a local cache and update the UI. This keeps the app correct when WAHA changes faster than the static table.
5. NOWEB special case: per session, if `config.noweb.store.enabled !== true`, disable the chat list, history and contacts for that session and show a banner: "This NOWEB session has no store. History is unavailable. Store can only be set before pairing: recreate the session with store enabled."

### 8.2 Session creation wizard (P0)
- Shows the server engine read-only, with a badge (WEBJS/WPP = "Browser", GOWS/NOWEB = "Lightweight").
- **Engine-specific step**:
  - NOWEB: "Enable store" (default **ON** in our app, because a chat client needs it) and "Full sync (about 1 year)" toggle. Warn that these cannot be changed after pairing. "Mark online" toggle.
  - GOWS: storage toggles (all on by default), with warnings for contacts and messageSecrets.
  - WEBJS: "tagsEventsOn" toggle with a perf warning; recommend ON for read receipts (ACK).
- **Proxy** step (collapsible "Network"): server `host:port` (validated, scheme stripped), username, password (masked). Hint: "Use a proxy near the phone's country if the QR scan fails." Shows the inherited global proxy if `WHATSAPP_PROXY_SERVER` is set ("Inherited from server: host:port. Session proxy overrides it").
- **Device name** (`config.client`): browser dropdown limited to real names (+ `Desktop` on GOWS), with a warning that pairing code may fail with a custom device name.
- **Ignore** toggles (status/groups/channels/broadcast). **Debug** toggle. **Metadata** key/value editor.

### 8.3 Session status UX (P0)
- Status chips for all 7 statuses, including PASSKEY_*.
- On `FAILED` with `data.reason` (GOWS): a human-readable card per section 2.7, with **one-click recommended actions** (Restart / Logout & re-pair / "Update WAHA" link). TemporaryBan shows a **countdown** to the event `timestamp` plus `Expire` (a duration in ns), and the "re-pair" action is disabled with the explanation "re-pairing does not lift a ban".
- Debounce STARTING flaps (show "Reconnecting..." when the previous status was WORKING). Show a "flapping" warning if there are more than N WORKING to STARTING transitions in 10 min, and suggest the GOWS keepalive env or checking the proxy.
- Capping/timelock badges from `me.messageCapping` / `me.reachoutTimelock` (quota bar `usedQuota/totalQuota`, CAPPED = red).
- **Screenshot** button (WEBJS/WPP only) in the session detail. Use `Accept: application/json` to get base64 directly, or binary into the image cache. Optional auto-refresh every 5 s while STARTING/SCAN_QR_CODE is "stuck", to debug browser engines.

### 8.4 Server dashboard / Observability page (P0 basic, P1 advanced)
- **Server card** (P0): reachability (ping latency, polled), health status, version, engine, tier, platform, browser, worker id, uptime (computed from `startTimestamp`, ticking locally), "update available" (compare with the latest release; optional).
- **Health panel** (P0): render `details` generically; disk gauges for `*.space` (`free` vs `threshold`); red when `status != ok` or HTTP 503.
- **Environment inspector** (P1): grouped, searchable table from `/api/server/environment`, with docs tooltips (section 5). **Mask secrets** (`*PASSWORD*`, `*SECRET*`, `*KEY*`, URLs with credentials `user:pass@`) by default, with a reveal toggle. Default to `all=false`; `all=true` needs an explicit click. Include a "Doctor" tab with the checks in section 5.8.
- **Restart server** (P1): `POST /api/server/stop` with a confirm dialog ("Docker restarts WAHA only if a restart policy is set"), plus a "Force" checkbox. Then poll `/ping` until it is back and show the progress.
- **Metrics** (P1/P2): if `/metrics` returns 200, parse the Prometheus text in Rust (a few lines of parsing; no deps needed) and draw sparklines: req/s, p95 latency, sessions by status, events/sec per session, process memory and CPU. If it returns 404, show "Enable WAHA_PROMETHEUS_ENABLED=True" with a copyable snippet. Support optional basic auth credentials per server.
- **Debug tools** (P2): only shown when `WAHA_DEBUG_MODE` is true in the environment. Buttons: "CPU profile (N s)", "Heap snapshot", "Browser trace (WEBJS)". Save to a file with a progress spinner for N seconds. Show the GOWS pprof instructions (port 6060) as text.
- **Request inspector** (P1): record the `traceparent` from every response in the app's own request log, so users can copy the trace id and grep the WAHA logs. Optionally send our own `traceparent` per user action to correlate multi-call flows.

### 8.5 Media handling (P0)
- Media lives briefly by default (180 s local lifetime). The Rust backend should **download media eagerly on `message` events** (if `media.url` is present) into a local content cache (e.g. `~/.cache/waha-desktop/{server}/{session}/{messageId}`). For history, fetch lazily with `GET .../messages/{id}?downloadMedia=true` when the bubble becomes visible, and list messages with `downloadMedia=false` to keep pages fast.
- **Rewrite `media.url` origin** to the configured server base URL when it points to `localhost`/an internal host (WAHA_BASE_URL issue). Only attach `X-Api-Key` when the URL origin equals the WAHA server; **never send the key to S3 pre-signed URLs**.
- Prefer serving cached media to the webview via a custom protocol (e.g. Tauri `asset://` or `waha-media://`) over `<img src="...?x-api-key=">`. If direct URLs are needed, use a **scoped media key** (`POST /api/keys/media`), never the admin key.
- Handle `hasMedia:true && media.url==null` (download disabled by env/mimetype filter): show a placeholder with a "Download" button that calls get-message-by-id with `downloadMedia=true`. Show `media.error` when set.
- Voice notes: record locally, then call `media/convert/voice` (or `convert:true` on send) so the app doesn't need to bundle ffmpeg.

### 8.6 Engine and infra guidance inside the app (P1)
- "Choose an engine" helper (for users setting up a server): a comparison table (browser vs no-browser, RAM/CPU, feature gaps) and a recommendation (GOWS for lightweight with broad features; WEBJS for maximum compatibility; NOWEB only with store; WPP as an alternative browser engine).
- docker-compose generator (P2): engine, image tag (chrome for video receive, arm variants), storage (Local volume, Postgres, S3/MinIO), `WAHA_NAMESPACE=all`, `WHATSAPP_FILES_LIFETIME=0` + volume, API key (sha512), Prometheus enabled, sensible GOWS history-sync limits. Copy to clipboard or save a file. (The app cannot set env remotely.)

### 8.7 Performance notes for a Rust app
- All observability calls are small JSON. Poll `/ping` every 10-30 s per server, and `/health` + `/api/server/status` every 60 s or on demand. Prefer the WS `session.status` stream over polling sessions.
- Prometheus text can be large if `TRACK_EVENTS=*`, so parse it streaming and only on the Observability page.
- Debug endpoints return big binaries (heap snapshots can be hundreds of MB), so stream them to disk, never into memory or IPC.

---

## 9. Gotchas & unclear points

1. **Engine is server-wide.** No `engine` field on session create. Docs examples show `engine: { engine: "NOWEB" }` on session objects, but this is **not in the OpenAPI `SessionInfo` schema**. Since 2026.12.1 the document declares it on the detailed `GET /api/sessions/{session}` only (`SessionDetailedInfo`). Whether one server can run mixed engines is undocumented; assume no.
2. **Docs matrix vs OpenAPI method mismatches** (QR GET vs POST, session update PUT vs POST, reaction/star PUT vs POST). Trust OpenAPI 2026.10.1.
3. **Matrix column order varies between tables.** This doc normalizes it; re-verify when regenerating the capability table.
4. **Storage table WPP column is empty.** It is unclear whether WPP supports Local/Postgres/S3 (it probably does, since it shares the WEBJS-style browser approach and `WAHA_SESSION_NAMESPACE=webjs` sharing is documented). Verify at runtime.
5. **GOWS doc "Session Config" section** repeats the WEBJS `WAHA_WEBJS_PUPPETER_ARGS` text, which looks like a copy-paste error. Real GOWS per-session config is `config.gows.storage.*`.
6. **NOWEB doc typo:** it says `config.noweb.enabled.store` / `config.noweb.enabled.fullSync`, but the real fields are `config.noweb.store.enabled` / `config.noweb.store.fullSync` (schema). The schema also marks `NowebConfig.markOnline` as **required** when a `noweb` object is sent, so always send it.
7. **WEBJS `tagsEventsOn`:** the docs say it is required for `message.ack`, and the schema says for `presence.update` and `message.ack`. But the matrix shows `message.ack` / `presence.update` as supported on WEBJS without qualification. Treat it as "enable for reliable ticks".
8. **`/health` auth:** the spec requires an API key, but docs suggest excluding it via `WAHA_API_KEY_EXCLUDE_PATH`. `/ping` has no security in the spec. `/metrics` is never API-key protected (only optional basic auth).
9. **Scoped/session keys and `/api/server/*`:** whether non-admin keys can call server endpoints is undocumented. Expect 401/403 and degrade gracefully (hide server panels when the key is session-scoped).
10. **Debug endpoints without `WAHA_DEBUG_MODE`:** the exact error response is undocumented. Gate them on the env value.
11. **Browser trace on WPP:** the docs say "Works only with WEBJS engine", although WPP is also Puppeteer-based. Hide it on WPP unless verified.
12. **Screenshot content type:** the spec says binary `image/jpeg`, while the docs' base64 example shows `image/png`. Use the returned `mimetype` and do not assume one.
13. **`/api/server/environment?all=true`** returns all process env vars (may include DB URLs, S3 secrets, `WAHA_API_KEY_PLAIN`). Docs do not say whether values are masked; assume they are not.
14. **`GET /api/sessions` exposes `config.proxy.password`** (and webhook HMAC keys) in clear text. Mask them in the UI and never write them to app logs.
15. **Proxy format:** only `host:port` without a scheme is documented. SOCKS support and live-update behaviour (restart needed?) are undocumented.
16. **Media lifetime 180 s by default** with local storage. URLs in old events/history 404 after that. Re-request with `downloadMedia=true`.
17. **`media.url` uses `WAHA_BASE_URL`**, which is often `http://localhost:3000` or a Docker-internal host. Rewrite the origin client-side.
18. **Global webhook (env) is invisible in `session.config`.** Read it from the environment endpoint.
19. **Changing GOWS device props** requires a container restart **and re-pairing** each session.
20. **NOWEB store settings must not change after the QR scan** (risk of history loss). Do not open `store.sqlite3` while running. With Mongo, read-only access is safe.
21. **Switching engine with an unset `WAHA_NAMESPACE`** isolates apps, keys and sessions per engine; they appear "lost".
22. **PostgreSQL** creates one database per session. The DB user needs CREATE/DROP DATABASE, and `max_connections` must be raised for >100 sessions.
23. **Multiple workers on one DB** need a unique `WAHA_WORKER_ID` each. `worker.id` appears in `/api/server/version` and `/status`, and `assignedWorker` appears on `SessionInfo`. The app can show which worker hosts a session.
24. **GOWS 500/503/keepalive drops** cause STARTING then WORKING without FAILED. Do not raise alarms for short reconnects.
25. **`events=*` on the WS does not include `engine.event`.** It must be added explicitly.
26. **Prometheus `TRACK_EVENTS`** makes the server process those events (including media downloads) even with no consumer, which has a server-load impact.
27. **Old Core servers (< 2026.6.1)**: the exact feature limits are not listed in the docs read (historically only the `default` session, no media, local storage only). Unconfirmed, so rely on `tier` + version and runtime errors.
28. **ARM + Chrome image does not exist.** Browser engines on ARM run Chromium only (no video receive).
29. **WEBJS `call.rejected`** fires only when the call was rejected via the API.
30. **`WAHA_AUTO_START_DELAY_SECONDS`**: many WEBJS sessions should use about 5 s, otherwise startup storms happen.
