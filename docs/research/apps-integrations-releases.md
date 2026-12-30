# WAHA Research: Apps, Integrations & Releases

> Slice: **apps-integrations-releases**. This covers the built-in 🧩 Apps system (Chatwoot, Reject Calls, MCP, the Phone Numbers family) and how a desktop client can manage it. It also covers the 🔌 Integrations landscape and the release history (CHANGELOG + 2024–2026 release posts): newest features, API changes and deprecations, version detection, and how the official dashboard evolved.
>
> Sources (all read in full): `docs/apps/*` (about, chatwoot, mcp, phone-numbers, phone-numbers-brazil/-mexico/-argentina, reject-calls), `docs/integrations/*` (about, chatwoot, n8n, typebot, uptime-kuma, live-helper-chat, go, python), `docs/overview/changelog`, all blog release posts 2024.4 → 2026.10, `blog/waha-passkey`, `blog/waha-scaling-how-to-handle-500-sessions`. Cross-checked against OpenAPI **WAHA 2026.10.1** (`openapi.json`), plus short targeted reads of `how-to/sessions` (Apps section), `how-to/development` (Apps SDK), `how-to/calls`, `how-to/security` (scoped keys), `how-to/observability` (version), `how-to/engines` (namespaces), `how-to/swagger` (OpenAPI URL), `how-to/dashboard`.
>
> **Checked against WAHA 2026.11.1** on 2026-12-16: the OpenAPI document and the changelog. New for this slice: `conversations.markAsReadOnPhoneReply` (default `true`) in the Chatwoot config. Nothing was removed. The release history below still ends at 2026.10.1.
>
> **Checked against WAHA 2026.12.1** on 2026-12-30: the OpenAPI document and the changelog. New for this slice, and nothing was removed: in the Chatwoot config, `conversations.emojiReplyAsReaction` (default `true`: an agent's reply that is one emoji goes to WhatsApp as a reaction) and `conversations.highDefinitionMediaMode` (`private-note` by default, `message` or `skip`: what to do with the HD copy WhatsApp sends after a photo or video). The MCP app supports the 2026-07-28 MCP protocol. The release history below still ends at 2026.10.1.
>
> Conventions: **[DOC]** = stated in docs; **[SPEC]** = from OpenAPI 2026.10.1; **[INFER]** = my inference, verify before relying on it; **[UNCLEAR]** = docs are ambiguous or silent.

---

## 0. TL;DR for the implementation plan

1. **Apps** are per-session server-side plugins, stored as rows `{id, session, app, enabled, config}`. One generic CRUD API (`/api/apps`) covers all 7 app types. Each app's config is a typed DTO, but the OpenAPI schema leaves `App.config` as an untyped `object`. The typed config schemas exist in `components.schemas` (`ChatWootAppConfig`, `CallsAppConfig`, `McpAppConfig`, `PhoneNumbersAppConfig`, `Brazilian…`, `Argentine…`, `Mexican…`).
2. App types (enum, 2026.10.1): `chatwoot`, `calls`, `mcp`, `phone-numbers`, `brazilian-phone-numbers`, `argentine-phone-numbers`, `mexican-phone-numbers`.
3. Since **2026.3.1** apps are **on by default** and run in memory with no Redis, **except Chatwoot**. Chatwoot needs `REDIS_URL` + `WAHA_API_KEY_PLAIN` and must be enabled explicitly. The desktop app can't change server env vars. It can only detect what's enabled and explain it.
4. **MCP app** = one scoped API key per session plus a `POST /mcp` Streamable-HTTP endpoint for AI agents. Creating the app returns the generated key in `config.key`. This is a cheap, high-value desktop feature: a scope picker plus copy-ready config snippets for Claude Code, Claude Desktop, Goose and OpenClaw.
5. **Phone Numbers apps** rewrite `chatId` in send requests and mentions on the server. A desktop chat client gets them "for free" once they're enabled. The UI only needs a config form, a rule tester and a cache inspector.
6. **Since 2026.6.1 WAHA Plus = WAHA Core** (everything free in `devlikeapro/waha`). For servers ≥ 2026.6.1, "Plus-only" no longer matters. Older servers can still report `tier: "CORE"` and lack former Plus features.
7. **Version detection**: `GET /api/server/version` returns `{version:"YYYY.M.BUILD", engine, tier, browser, platform, worker:{id}}`. `GET /api/version` is deprecated. Versions are CalVer and the month isn't zero-padded (`2026.10.1`, `2026.9.2`). Gate features by version (matrix in §8.3) and handle `501 Not Implemented` for engine gaps.
8. **Integrations** (n8n, Typebot, Live Helper Chat, Uptime Kuma, SDK examples) are all external. To the desktop app they only matter as "webhook presets" or docs links (P2).

---

## 1. The Apps system

### 1.1 What an App is [DOC]

- "🧩 Apps are built-in connections that integrate WAHA with other services in a few steps. WAHA Team fully supports 🧩 Apps."
- **Apps vs Integrations**: Apps are built-in WAHA connections supported by the WAHA team. Integrations are external ecosystem tools that may or may not be supported by the WAHA team.
- From the dev guide: "An app instance is a row in the `apps` table with its own validated config, attached to one session." There are three ways to manage apps: the Apps API (`POST /api/apps`), `apps[]` in the session create/update payload, or the Dashboard.

### 1.2 App catalog (as of 2026.10.1)

| `app` value | Name | Purpose | Since | Unique per session? | Needs Redis/queue? | Own extra API |
|---|---|---|---|---|---|---|
| `chatwoot` | ChatWoot | Use WhatsApp inside the Chatwoot CRM (two-way sync) | 2025.7.5 | **Yes** (2026.8.2) | **Yes**, plus `WAHA_API_KEY_PLAIN` | Public webhook receiver under `/webhooks/…` (path not fully documented); Jobs UI at `/jobs` |
| `calls` | Reject Calls | Auto-reject incoming calls (DM/group), optionally auto-reply | 2025.12.1 | **Yes** (2026.8.2) | No | None |
| `mcp` | MCP | Model Context Protocol server for AI agents, with a scoped API key | 2026.4.3 | "one MCP app per WhatsApp session" [DOC]; uniqueness not stated explicitly [UNCLEAR] | No | `POST /mcp` |
| `phone-numbers` | Phone Numbers | Resolve any number to the chatId WhatsApp knows, with optional regexp rules | 2026.9.1 | Not stated [UNCLEAR]; cache API is keyed by session, so effectively one per session [INFER] | No | `/api/apps/phone-numbers/{session}/cache/*` |
| `brazilian-phone-numbers` | Phone Numbers: Brazil | 9th-digit resolution for 🇧🇷 (+ static rules: DDD<31, 0800) | 2026.8.2 | **Yes** (2026.8.2) | No | `/api/apps/brazilian-phone-numbers/{session}/cache/*` |
| `argentine-phone-numbers` | Phone Numbers: Argentina | Mobile "9" after +54 | 2026.9.1 | Not stated [UNCLEAR] | No | `/api/apps/argentine-phone-numbers/{session}/cache/*` |
| `mexican-phone-numbers` | Phone Numbers: Mexico | Old "1" after +52 | 2026.9.1 | Not stated [UNCLEAR] | No | `/api/apps/mexican-phone-numbers/{session}/cache/*` |

OpenAPI tag descriptions [SPEC]:
- `🧩 Apps` – "Applications (built-in integrations)"
- `🧩 Apps: Calls` – "Handle incoming calls - reject, message back" (tag exists, no operations)
- `🧩 Apps: Chatwoot` – **"DISABLED - Chatwoot integration"** (tag exists, no operations). [INFER] The spec was generated on an instance with Chatwoot disabled, and the server marks disabled apps this way in its own OpenAPI. That could be used as a capability signal (see §8.2), but it isn't documented.
- `🧩 Apps: MCP` – "Model Context Protocol (MCP) server for AI clients"
- `🧩 Apps: Phone Numbers[: Brazil|Argentina|Mexico]` – resolve numbers…

### 1.3 Server configuration (env vars; read-only to the desktop app) [DOC]

These are server env vars. The desktop app can't set them. It can show them via `GET /api/server/environment` (§2.6) and explain what's missing.

**Apps core**
- `WAHA_APPS_ENABLED=True` enables Apps.
- `WAHA_APPS_ON=calls,chatwoot` enables only the listed apps. If unset, all available apps are enabled (Chatwoot additionally needs `REDIS_URL` and `WAHA_API_KEY_PLAIN`).
- `WAHA_APPS_OFF=chatwoot` disables the listed apps.
- `WAHA_PUBLIC_URL=https://w.example.com` is the public link to the dashboard. Use it when `WAHA_BASE_URL` is an internal Docker address.
- `REDIS_URL=redis://:redis@redis:6379` is used by background jobs (BullMQ).
- `WHATSAPP_DEFAULT_ENGINE=GOWS` is the engine the docs recommend for reliable automation.
- `WAHA_API_KEY_PLAIN=…` is the plain key some apps need (they call WAHA's own API). The docs say "It's a quick solution, we're working on removing it so you can use sha512 version as in WAHA_API_KEY".

**Default-on behaviour (2026.3.1+)** [DOC, dev guide]: "When neither `WAHA_APPS_ENABLED` nor `WAHA_APPS_ON` is set (and sessions aren't stored in MongoDB), apps are on with every `queue: false` app enabled – the 'in-memory apps'… Apps with `queue: true` need Redis and have to be enabled explicitly." The changelog entry is "2026.3.1 – Apps enabled by default, allow in-memory apps (no queue required)". Earlier, 2025.12.1 added `WAHA_APPS_ON/OFF` "so it doesn't require redis for chatwoot".

**Chatwoot – WAHA side**
- `WAHA_APPS_CHATWOOT_LANGUAGES_FOLDER=/app/.languages` is an extra languages folder that overrides templates.
- `WAHA_CHATWOOT_COMMAND_PREFIX` sets the prefix for commands sent from Chatwoot (default `wa/`).
- `WAHA_CHATWOOT_MESSAGE_CALENDAR_THRESHOLD_SECONDS=600` sets when the calendar icon shows.

**Chatwoot – Chatwoot side** (on the Chatwoot server, not WAHA)
- `RACK_TIMEOUT_SERVICE_TIMEOUT=60` (default 15s).
- `CONVERSATION_MESSAGE_PER_MINUTE_LIMIT=3000` and `RACK_ATTACK_LIMIT=30000` are "important to increase if you're using `wa/messages pull`". Alternatively, set `RACK_ATTACK_ALLOWED_IPS={waha ip}`.

**Jobs (BullMQ)**, with the Jobs UI at `http://<waha>/jobs`
- `WAHA_APPS_JOBS_CONCURRENCY=50`, `WAHA_APPS_JOBS_ATTEMPTS=3`, `WAHA_APPS_JOBS_DELAY=0` (ms), `WAHA_APPS_JOBS_BACKOFF_TYPE=exponential`, `WAHA_APPS_JOBS_BACKOFF_DELAY=1000` (ms).
- `WAHA_APPS_JOBS_REMOVE_ON_COMPLETE_AGE=259200` (3 days, seconds), `…_REMOVE_ON_COMPLETE_COUNT=1000`, `…_REMOVE_ON_FAIL_AGE=2678400` (31 days), `…_REMOVE_ON_FAIL_COUNT=1000`.

**Engine namespace** [DOC, how-to/engines]: `WAHA_NAMESPACE` controls the main storage (**apps, API keys**, shared config) and **defaults to the current engine name**. If an operator switches `WHATSAPP_DEFAULT_ENGINE`, previously created apps and keys "disappear" unless `WAHA_NAMESPACE=all`.

### 1.4 Architecture (relevant to UX) [DOC]

- Components: the WAHA HTTP API, a Worker and the Session on the WAHA side. Redis is the broker. The external service is e.g. Chatwoot.
- WhatsApp → Chatwoot: the session emits `message.any` → Redis job → Worker → Chatwoot API → job marked processed.
- Chatwoot → WhatsApp: Chatwoot calls the WAHA webhook → API enqueues `message_created` → Worker → `/api/sendText` → WhatsApp ACK → job processed.
- On errors WAHA retries a few times and then records detailed error info. Monitor it in the **Jobs Dashboard** at `http://<waha>/jobs`. That's a server-rendered page, not a REST API, so the desktop app should link out to it.
- Apps SDK lifecycle (dev guide), for UX expectations:
  - `restartOnChange: true` in an app manifest means **adding, updating or removing the app restarts the session**. Which built-in apps set it isn't documented [UNCLEAR]. The UI should warn that saving may briefly restart the session.
  - `unique: true` rejects a second instance for the same session. On update, **the app type and session can't change**.
  - MCP issues its API key in `afterCreated`. The `enrich` hook fills transient secrets on read (that's how `config.key` comes back on GET).
  - `purge` hook: invoked by `POST /api/apps/{id}/purge` or by logout with `apps.purge`. It "wipe[s] the app's own tables and caches, keep[s] the config".
  - `beforeSessionDeleted` cleans external resources when the whole session is deleted.
  - Access control: "`/api/apps` is already guarded per session". A session-scoped API key needs the `app` scope to manage apps (see §4.3 scopes).

---

## 2. Endpoint reference

All endpoints need `X-Api-Key` (security scheme `api_key`, header). The exception is `POST /mcp`, where the spec lists no security but the docs require the `X-Api-Key` header (§4.3). **No response schemas are declared in the spec for the Apps endpoints**. Response shapes below come from the docs.

### 2.1 Generic Apps API (`🧩 Apps`)

| Method | Path | Purpose | Key params / body | Response | Since | Engine | Plus-only |
|---|---|---|---|---|---|---|---|
| GET | `/api/apps?session={session}` | List apps for a session | query `session` **required** | `App[]` (shape §3.1) | 2025.12.1 | all (WEBJS 403 bug fixed 2026.3.1) | No |
| POST | `/api/apps` | Create app | body `App` (`id`*, `session`*, `app`*, `config`*, `enabled` default `true`) | 201, App (MCP: includes generated `config.key_id`, `config.key`) | 2025.12.1 | all | No |
| GET | `/api/apps/{id}` | Get app by id | path `id` | App (MCP `config.key` populated on read) | 2025.12.1 | all | No |
| PUT | `/api/apps/{id}` | Update app | path `id`, body full `App` (type and session can't change) | 200, App | 2025.12.1 | all | No |
| DELETE | `/api/apps/{id}` | Delete app | path `id` | 200 | 2025.12.1 | all | No |
| POST | `/api/apps/{id}/purge` | Delete app's stored data (DB rows, caches), keep config | path `id` | 201 | 2026.8.2 | all | No |
| POST | `/api/apps/{app}/{session}/purge` | Purge a **unique** app by name+session. "The app must be enabled." | path `app` ∈ app enum, `session` | 201 | 2026.8.2 | all | No |

Enable/disable at runtime: `PUT /api/apps/{id}` with `enabled:false` ("2026.4.1 – Apps – allow disabling an app at runtime"). The schema says `enabled` is "Enable or disable this app without deleting it. If omitted, treated as enabled (true)."

### 2.2 Apps via Sessions API (`🖥️ Sessions`)

| Method | Path | Apps-related part |
|---|---|---|
| GET | `/api/sessions?expand=apps[&all=true]` | `expand` is an array enum `["apps"]`. Each `SessionInfo` then carries `apps: App[] \| null` ("Apps configured for the session") |
| GET | `/api/sessions/{session}?expand=apps` | Same for one session |
| POST | `/api/sessions` | `SessionCreateRequest.apps: App[] \| null`, "Apps to be synchronized for this session." |
| PUT | `/api/sessions/{session}` | `SessionUpdateRequest.apps: App[] \| null`, "Apps to be synchronized for this session." |
| POST | `/api/sessions/{session}/logout` | Body `SessionLogoutRequest` (optional): `{ "apps": { "purge": true } }` purges apps' storage (messages, caches) during logout. Default `false`. Since 2026.8.2 |

[UNCLEAR] Whether `apps` in PUT `/api/sessions/{session}` is a **full sync** (apps missing from the list get deleted) or an upsert. "Synchronized" suggests full sync. The docs recommend the dedicated Apps API: "We'd recommend using 🧩 Apps API to manage apps." **Desktop recommendation:** never send `apps` in session PUT. Use `/api/apps` only, so a session-settings save can't wipe apps by accident.

The doc example for session create with apps uses `"session": ""` inside the app object (the server fills it from the session) and `"id": "app_default"`.

### 2.3 Phone Numbers cache API (4 identical families)

`{prefix}` ∈ `phone-numbers`, `brazilian-phone-numbers`, `argentine-phone-numbers`, `mexican-phone-numbers`. "All endpoints require the app to be enabled for the session."

| Method | Path | Purpose | Params | Response | Errors |
|---|---|---|---|---|---|
| GET | `/api/apps/{prefix}/{session}/cache/stats` | Stats for both tiers | path `session` | `{ memory: {total} \| null, db: {total, verified} \| null }`. `memory` is null when the session isn't running, `db` is null when the persistent cache is disabled | – |
| GET | `/api/apps/{prefix}/{session}/cache/memory` | In-memory entries, sorted by key | query `limit`, `offset` (numbers) | `[{ key, chatId, expiresAt \| null }]`. `chatId: ""` means **confirmed negative** (not on WhatsApp) | **422** if the session isn't running |
| GET | `/api/apps/{prefix}/{session}/cache/db` | Persistent entries, sorted by id. Works when the session is stopped | query `limit`, `offset` | `[{ id, key, chatId, verified, resolvedAt }]` | **422** if `cache.persistent` is disabled |
| DELETE | `/api/apps/{prefix}/{session}/cache/purge` | Remove ALL persistent entries and clear memory (memory only if running) | – | `{ deleted: number }` | – |

Since: `brazilian-phone-numbers` 2026.8.2, the other three 2026.9.1. All engines (no engine restriction documented). Not Plus-only.

### 2.4 MCP

| Method | Path | Purpose | Auth |
|---|---|---|---|
| POST | `/mcp` | MCP server endpoint (Streamable HTTP transport, per the client configs in the docs) | Header `X-Api-Key: <MCP app key or WAHA_API_KEY>` [DOC]. The spec declares no security for this op |

There's no REST endpoint to list MCP tools. Tool names seen in the doc examples: `chats-get-messages` (with a `downloadMedia=true` option) and `chats-delete-message`. The full tool list isn't documented [UNCLEAR]. Prometheus metrics track `/mcp` requests too [DOC, observability].

### 2.5 Related endpoints the Apps UI needs (owned by other slices; listed for completeness)

| Method | Path | Why it matters here |
|---|---|---|
| POST | `/api/keys` | Create session/admin key with `actions` scopes (MCP keys use the same scopes) |
| GET | `/api/keys` | List keys. Find the MCP app's key by `config.key_id` |
| PUT | `/api/keys/{id}` | Revoke/disable the MCP key (`isActive:false`) without deleting the app [INFER from docs advice "Revoke or disable the app's API key when the agent is not in use"] |
| DELETE | `/api/keys/{id}` | Delete a key |
| POST | `/api/keys/media` / `/api/keys/control` | Idempotent scoped keys (media-download-only / QR+screenshot-only). Since 2026.7.1. MCP uses these internally so the real key never leaks into AI transcripts |
| POST | `/api/{session}/calls/reject` | Manual reject: body `{ from, id }` from `call.received` (since 2025.12.1) |
| GET | `/api/server/version` | Version and capability detection (§8) |
| GET | `/api/server/environment?all=false` | Read WAHA env vars (to show `WAHA_APPS_*`, `REDIS_URL` presence, etc.) |
| GET | `/-json` | The server's own OpenAPI document (may be behind Swagger basic auth) |

### 2.6 Observability endpoints used for detection [SPEC]

| Method | Path | Response |
|---|---|---|
| GET | `/api/server/version` | `WAHAEnvironment { version*: "YYYY.MM.BUILD", engine*: "WEBJS", tier*: "PLUS"\|"CORE", browser*, platform*: "linux/x86", worker*: { id: string\|null } }` |
| GET | `/api/version` | **Deprecated** ("Use 'GET /api/server/version' instead"). Same schema |
| GET | `/api/server/status` | `{ startTimestamp (ms), uptime (ms), worker: { id } }` |
| GET | `/ping` | `{ message: "pong" }`. No checks. Can be excluded from auth (`WAHA_API_KEY_EXCLUDE_PATH`) |
| GET | `/health` | `{ status: "ok"\|"error"\|"shutting_down", info, error, details }`. 503 on failure |
| GET | `/api/server/environment?all=bool` | object of env vars |
| POST | `/api/server/stop` | `{ force:false }` → `{ stopping:true }`. Docker restarts the container |

---

## 3. Payload shapes the UI needs

### 3.1 `App` [SPEC]

```jsonc
{
  "id": "app_2e1005a40ef74edda01ffb1ade877fd3", // required
  "session": "default",                         // required
  "app": "chatwoot",                            // required; enum (7 values)
  "enabled": true,                              // default true
  "config": { /* per-app DTO */ }               // required (send {} for zero-config apps)
}
```

**ID guidance [DOC]:**
- apps/about: "use random long string for `app: chatwoot` or session name for `app: calls`".
- Sessions doc: "Use long, random string for app: chatwoot id field!" (`uuidgen | tr -d '-'` → `app_<32hex>`).
- Examples use `app_{session}` for calls and phone-numbers, and `app_mcp_default` for MCP.
- The Dashboard generates UUIDs (2025.11.3 "app id is UUID now").
- **Desktop:** always generate `app_<uuid-v4 hex>` locally (Rust `uuid` crate).

### 3.2 `ChatWootAppConfig` [SPEC + DOC]

```jsonc
{
  "url": "http://localhost:3009",           // required – Chatwoot base URL (reachable from the WAHA server)
  "accountId": 1,                           // required number
  "accountToken": "CHATWOOT_ACCOUNT_TOKEN", // required – secret
  "inboxId": 1,                             // required number
  "inboxIdentifier": "CHATWOOT_INBOX_IDENTIFIER", // required
  "locale": "en-US",                        // required, default "en-US"
  "linkPreview": "OFF",                     // enum OFF | LG | HG (no / low / high quality), default OFF
  "templates": {},                          // object – language/template overrides (Dashboard "Language Overrides") [INFER: key→YAML string map]
  "commands": {
    "server": true,                         // required, default true – allow "server" commands from Chatwoot
    "queue": false                          // default false (doc example uses true) – allow queue commands (e.g. wa/messages pull)
  },
  "conversations": {
    "sort": "created_newest",               // required enum: activity_newest | created_newest | created_oldest | activity_oldest
    "status": ["open","pending","snoozed"], // required, nullable; items enum open|pending|snoozed|resolved
    "markAsRead": true,                     // default true – process message.ack to mark Chatwoot conversations read
    "syncMessageStatus": false,             // default false via API (Dashboard default true) – delivered/read ticks on agent messages (2026.9.1)
    "outgoing": "private-note"              // enum private-note | message – how to show messages sent from WhatsApp app/API (2026.9.1)
  }
}
```

The changelog mentions config features that aren't in the 2026.10.1 schema: "2026.1.4 – ChatWoot – add delay config – #1828" [UNCLEAR: field name], "2025.9.3 – temporally disable app" (now covered by `enabled`), and "2025.10.5 – Chatwoot queues via dashboard commands". The UI should keep unknown config keys intact on round-trips (see §10.2).

**Conversation modes [DOC]**. The Chatwoot and WAHA settings must match:

| Mode | Chatwoot inbox "Lock to single conversation" | WAHA `conversations.sort` | WAHA `conversations.status` |
|---|---|---|---|
| Single Conversation (WhatsApp-like; reopens resolved) | Enabled | `created_newest` ("Created: Newest") | Any status. [INFER] Likely `["open","pending","snoozed","resolved"]` or `null`; the docs say "Use Any Status" |
| Multiple Conversations (Chatwoot philosophy) | Disabled | `activity_newest` ("Activity: Newest") | `["open","pending","snoozed"]` |

Note: with `activity_newest`, Chatwoot treats status changes as activity.

**Message status [DOC]:** "Direct chats only, a message with attachments is updated once every part is delivered or read."

### 3.3 `CallsAppConfig` [SPEC + DOC]

```jsonc
{
  "dm":    { "reject": true, "message": "📞❌ We don't take calls right now…", "waitBeforeDecline": 0, "waitBeforeResponse": 0 },
  "group": { "reject": true, "message": "…", "waitBeforeDecline": 0, "waitBeforeResponse": 0 }
}
```

- `dm`, `group` are both required (default `{reject:true}`).
- `reject` is required, boolean, default true.
- `message`: "Optional auto-reply message sent after the call is rejected. If empty, no message is sent."
- `waitBeforeDecline` (number ≥0, seconds; unset = immediate) and `waitBeforeResponse` (number ≥0, seconds) were added in 2026.4.1.

### 3.4 `McpAppConfig` [SPEC + DOC]

Request:
```json
{ "enabled": true, "id": "app_mcp_default", "session": "default", "app": "mcp",
  "config": { "actions": { "read": true, "send": true, "control": false, "setting": false, "app": false, "delete": false } } }
```
Response (create and read):
```json
{ "id": "app_mcp_default", "session": "default", "app": "mcp", "enabled": true,
  "config": { "key_id": "key_id_000…", "key": "key_111…AAA", "actions": { … } } }
```
- `actions` is required (`SessionActionsDTO`).
- `key_id` is "ID of the API key created for this app. Read-only."
- `key` is "The API key value. **Populated on read; not persisted in this record.**"
- Don't send `key`/`key_id` back on PUT. [INFER] They're read-only. Strip them before PUT.

Scopes (`SessionActionsDTO`):

| Scope | Meaning | Default for generic session keys (POST /api/keys) |
|---|---|---|
| `read` | Read chats, messages, contacts, groups, etc. | true |
| `send` | Send messages, manage groups, labels, channels, contacts, profile | true |
| `control` | Start, stop, restart, logout, authenticate the session | true |
| `setting` | Update session settings | true |
| `app` | Manage apps | true |
| `delete` | Delete the session | false |

"Media files are accessible with any key, regardless of scopes. All session keys can download media from `/api/files/`."

### 3.5 Phone Numbers configs [SPEC + DOC]

```jsonc
// phone-numbers (generic)
{
  "rules": [ { "regexp": "^52(\\d{10})$", "replace": "521$1" } ], // optional; [] or omitted = handle EVERY number
  "strict": false,   // false: warn in logs + send best guess; true: reject send with 422 when confirmed NOT on WhatsApp
  "lookup": true,    // allow asking WhatsApp servers; false: unresolved numbers are sent as provided
  "cache": { "memoryTtl": "24h", "persistent": true, "persistentTtl": "31d" } // durations like 30m, 24h, 7d
}
// brazilian- / argentine- / mexican-phone-numbers: same minus "rules" (country logic is built in)
{ "strict": false, "lookup": true, "cache": { "memoryTtl": "24h", "persistent": true, "persistentTtl": "31d" } }
```

- Rule semantics: `regexp` "matched against the digits only (no +, no @c.us)". `replace` is optional and means "also check the replaced form (regexp + replace work like String.replace)". **The first matching rule wins.** The regex runs on the server (Node.js/JS regex flavour).
- The spec warns that strict mode "trades delivery for certainty and can block valid sends on lookup false-negatives (throttling)".
- Persistent cache: "Unverified guesses and negatives are never saved."

Documented rule presets:
- Mexico: `^52([2-9]\d{9})$ → 521$1` and `^521(\d{10})$ → 52$1`
- Argentina: `^54([1-3]\d{9})$ → 549$1` and `^549([1-3]\d{9})$ → 54$1`
- Only some countries: `[{ "regexp": "^(52|54)" }]`
- Everything: `{ "rules": [] }`

### 3.6 Other shapes

- `SessionLogoutRequest`: `{ "apps": { "purge": false } }`
- Session with apps (`GET /api/sessions/{s}?expand=apps`): `{ "name": "default", …, "apps": [ App, … ] }`
- `call.received` / `call.accepted` / `call.rejected` payload: `{ id, from, timestamp, isVideo, isGroup, _data }`

---

## 4. Per-app deep dives

### 4.1 Chatwoot (`chatwoot`)

- **What it does:** WhatsApp ↔ Chatwoot inbox sync. It replaced the older n8n-based Chatwoot integration ("Use built-in ChatWoot App instead!").
- **Prereqs:** `REDIS_URL`, `WAHA_API_KEY_PLAIN`, and apps enabled explicitly (queue app). GOWS is recommended. Install/config is spread over an external article series that isn't in this dump. Bundled Chatwoot versions: 4.7.0 (2025.10.5), then 4.12.1 (2026.4.1).
- **Inbound path:** Chatwoot calls a WAHA webhook. The dev guide mentions "Chatwoot's `/webhooks/`" as an HTTP path outside `/api`. The exact URL to paste into Chatwoot isn't in the pages read [UNCLEAR]. The app must be reachable from Chatwoot, and `WAHA_PUBLIC_URL` matters when `WAHA_BASE_URL` is internal.
- **Commands from Chatwoot** (prefix `wa/`, configurable):
  - `wa/messages pull` (history import with time range, media, close conversations) – 2025.10.5
  - `wa/contacts pull` (names, numbers, avatars, groups, LIDs) – 2025.10.5. It gained `--update-names no|if-raw|always` in 2026.9.1
  - "queue stop check.version" disables new-version messages (2026.4.2)
  - Server commands can be disabled (`commands.server`, 2025.9.3)
- **Features added over time:** read sync (2025.10.1); CSAT (2025.9.8); conversation control (2025.9.6); share contact/location/broadcast/list/album/event/poll/PIX/FB-ads messages; @mention and @all in groups (2026.1.2); status replies (2026.4.1); member tags in group messages (2026.10.1); delivered/read ticks (2026.9.1); outgoing as message vs private note (2026.9.1); typing while sending (2026.7.2); LID contact matching and naming (2026.8.x); languages incl. Simplified Chinese, Urdu, Italian.
- **Language templates (Mustache):** override keys per app (Dashboard "Language Overrides", probably `config.templates`) or globally through a mounted folder plus `WAHA_APPS_CHATWOOT_LANGUAGES_FOLDER`. Known keys:
  - `chatwoot.to.whatsapp.message.text` (vars `content`, `chatwoot` = webhook payload)
  - `chatwoot.to.whatsapp.message.media.caption` (+ `singleAttachment`)
  - `app.inbox.contact.name`, `app.inbox.contact.avatar.url`
  - `whatsapp.group.message` (`text`, `participant`, `tag`)
  - `message.from.whatsapp`, `message.from.api`, `whatsapp.group.message.from.me`
  - The full list is in `src/apps/chatwoot/i18n/locales/en-US.yaml` in the WAHA repo.
  - Doc recipes: "Add Agent Name" prefix, "Group Participant At The Bottom", custom integration-contact name/avatar (only applies when the first WAHA inbox is created).
- **Contact attributes WAHA writes in Chatwoot:** `waha_whatsapp_jid`, `waha_whatsapp_lid`, `waha_whatsapp_chat_id`.
- **Error handling:** retries, then the error is visible in the Jobs Dashboard (`/jobs`).

### 4.2 Reject Calls (`calls`)

- Rejects incoming DM and/or group calls automatically and optionally sends a reply message, with optional delays.
- Zero dependencies (in-memory app). Unique per session.
- Engine support depends on call events and the reject API. `how-to/calls`:
  - `call.received`: WEBJS, WPP, GOWS, NOWEB ✔
  - `call.accepted`: GOWS, NOWEB only
  - `call.rejected`: GOWS, NOWEB, and WEBJS only when rejected via API
  - Reject API: the table shows all four engines ✔, but the text says "Available on WEBJS, GOWS, NOWEB" [UNCLEAR for WPP]

### 4.3 MCP (`mcp`)

- **Setup:** create the app with scopes. The response includes `config.key` (a scoped session API key). AI clients connect to `http://<waha>/mcp` with the `X-Api-Key` header.
- **Which key to use:** the MCP App key is recommended (scoped). `WAHA_API_KEY` gives the agent full access with no way to limit it.
- **Client snippets (from the docs, exact):**
  - Claude Code: `claude mcp add --transport http whatsapp http://localhost:3000/mcp --header "X-Api-Key: YOUR_KEY"`
  - Claude Desktop `claude_desktop_config.json`: `{"mcpServers":{"whatsapp":{"command":"npx","args":["mcp-remote","http://localhost:3000/mcp","--header","X-Api-Key:YOUR_KEY"]}}}`
  - Goose: `goose configure` → Add Extension → Remote Extension (Streamable HTTP) → URI `http://localhost:3000/mcp`, timeout 300, header `X-Api-Key` (stored in `~/.config/goose/config.yaml`)
  - OpenClaw `~/.openclaw/openclaw.json`: `{"mcp":{"servers":{"whatsapp":{"url":"http://localhost:3000/mcp","transport":"streamable-http","connectionTimeoutMs":10000,"headers":{"X-Api-Key":"YOUR_KEY"}}}}}`
- **Security guidance (docs):**
  - Tool-poisoning and exfiltration risk (Docker "MCP Horror Stories", Nov 2025).
  - Use a dedicated MCP app per session and never your admin key.
  - Grant minimal scopes.
  - Revoke or disable the key when it's not in use.
  - Run WAHA on a private network.
  - Since 2026.7.1 MCP no longer exposes the real API key in media/auth tool output.

### 4.4 Phone Numbers family

- **Problem:** WhatsApp may know a number in a different form: 🇦🇷 54 vs 549, 🇲🇽 52 vs 521, 🇧🇷 9th digit, or LID-only accounts. Sending to the wrong form fails or goes nowhere.
- **Where it applies:** `chatId` of send APIs and mentions. "Other APIs (typing, mark as read, group operations, etc.) resolve using local tiers only – they never call WhatsApp lookup and never fail."
- **Resolution tiers, cheapest first:**
  1. in-memory cache
  2. (Brazil only) static rules: DDD < 31 always uses the 9-digit form; 0800 numbers (`08000464636` → `558000464636`)
  3. persistent DB cache
  4. local contacts and LID store
  5. WhatsApp lookup (disable with `lookup:false`)
- Mexico and Argentina check the supplied form first, then the other form.
- Country apps "need no config at all" (blog), but `config` is required by the `App` schema, so send `{}` or the defaults.
- History: 2023.12 `check-exists` gained `chatId` for Brazilian numbers. 2025.9.6/2025.9.7 Chatwoot handled the Brazil 9. 2026.3.3 fixed BR landline normalization. 2026.8.2 shipped the Brazil app. 2026.9.1 generalized it.

---

## 5. Events relevant to this slice

The docs don't define app-specific webhook events. Apps consume session events internally (Chatwoot listens to `message.any` and `message.ack`; Calls listens to `call.received`). The full event enum in the 2026.10.1 spec (33):

`call.accepted, call.received, call.rejected, chat.archive, engine.event, event.response, event.response.failed, group.join, group.leave, group.v2.join, group.v2.leave, group.v2.participants, group.v2.participants.join-request, group.v2.participants.tag, group.v2.update, label.chat.added, label.chat.deleted, label.deleted, label.upsert, message, message.ack, message.ack.group, message.any, message.edited, message.reaction, message.revoked, message.waiting, poll.vote, poll.vote.failed, presence.update, session.status, state.change`

Recent event changes worth tracking (from changelog and blogs):

| Version | Event change |
|---|---|
| 2026.10.1 | **new** `group.v2.participants.tag` `{group:{id}, participant:{id,pn}, tag\|null, timestamp}` |
| 2026.8.2 | **new** `group.v2.participants.join-request` `{group:{id}, action:"created"\|"rejected"\|"revoked", requesterId, requesterPn, requestMethod:"invite_link"…, timestamp}` |
| 2026.8.1 | `session.status` carries message-capping changes (`me.messageCapping`) |
| 2026.7.1 | `session.status.payload.data` carries the passkey challenge (`PASSKEY_REQUIRED`), `{code}` (`PASSKEY_CONFIRMATION_REQUIRED`), and `{reachoutTimelock}` (`WORKING`) |
| 2026.1.4 | webhook payload gains `worker.id` |
| 2025.12.2 | **new** `message.ack.group` (group message acks separated) |
| 2025.12.1 | `call.rejected` (WEBJS when rejected via API), GOWS call events |
| 2025.9.4 | `session.status` includes the 3 most recent statuses with timestamps |
| 2025.6.3 | **new** `message.edited` (NOWEB: edits removed from `message`/`message.any`) and `message.revoked` (GOWS), plus `revokedMessageId` |
| 2025.3.1 | `event.timestamp` on all events; `source: api\|app` on `message.any` |
| 2025.2.4 | `group.v2.*` events (join/leave/participants/update), unified across engines |
| 2024.11.5 | `engine.event` (debug); WebSockets support all events |

---

## 6. Engine & plan limitations

### 6.1 Plus vs Core (critical for version-aware UI)

- **2026.6.1: "WAHA Plus features are now part of the WAHA Core image."** Everything is free in `devlikeapro/waha`, and `devlikeapro/waha-plus` is still published "for a while". The Patreon/Boosty tiers were replaced by a $5 "Community" tier with no perks.
- Features the 2026.6 post lists as formerly Plus-only: unlimited sessions, sending media messages, storages (PostgreSQL, MongoDB, S3), security (API key, Swagger auth; note security already came to Core in 2025.6.5), observability (health checks, metrics).
- Other items historically marked "Available in WAHA Plus" in the changelog:
  - Send List Message (2025.8.2)
  - Search public channels and channel message preview (2025.2.2)
  - Group picture update (2025.2.7)
  - Swagger white-label (2024.5)
  - Media convert (2025.6, "WAHA Plus now supports built-in media conversion")
  - PostgreSQL storage (2025.1)
  - `WHATSAPP_SWAGGER_ENABLED`, `WHATSAPP_DOWNLOAD_MEDIA`, `/api/sendVideo` (2023.11)
  - Session persistence without re-scan (2022.11)
- **Apps were never documented as Plus-only** in the pages read.
- **Desktop rule:** if `version ≥ 2026.6.1`, treat everything as available (`plusOnly` irrelevant). If older and `tier == "CORE"`, expect the above limits and show a soft "upgrade server" hint instead of failing.

### 6.2 Engine support for apps

- Apps are engine-agnostic at the API level. There's no per-engine matrix for apps in the docs [UNCLEAR]. Known engine-specific facts:
  - WEBJS: Apps GET/PUT/DELETE returned 403 until 2026.3.1.
  - Calls: call events vary by engine (§4.2).
  - Chatwoot: GOWS recommended (`WHATSAPP_DEFAULT_ENGINE=GOWS`).
  - MCP: inherits whatever the underlying API supports for that engine.
- Engines in 2026: WEBJS, WPP (new in 2026.3.1, wppconnect-based, browser), NOWEB, GOWS. VENOM was removed in 2024.9.5.
- Unsupported API on an engine returns **501 Not Implemented** (since 2025.6.6). The UI should map 501 to "Not supported by this engine".

---

## 7. Integrations landscape (external, 🔌)

| Integration | How it works | Supported by WAHA team? | Desktop relevance |
|---|---|---|---|
| **n8n** | Community node `@devlikeapro/n8n-nodes-waha` (generated from Swagger): "WAHA Actions" (all API calls) + "WAHA Trigger" (requires configuring the session webhook with the trigger's URL and events). Templates: waha-n8n-workflows.devlike.pro. Known issue: credential can't be saved without some Api Key value | Yes (node repo `devlikeapro/n8n-nodes-waha`) | P2: "Connect to n8n" helper that adds a webhook to a session (URL + events) |
| **Typebot** | Via n8n workflow template + PostgreSQL | Template | P2: docs link only |
| **Chatwoot (legacy n8n)** | n8n templates + PostgreSQL. **Superseded by the built-in Chatwoot App** | Deprecated in favour of the app | Show "use the built-in app" |
| **Live Helper Chat** | Third-party docs on the LHC side | External | Link only |
| **Uptime Kuma** | Built-in "WhatsApp (WAHA)" notification type in Kuma (Settings → Notifications) | External (Kuma upstream) | Link only |
| **Language examples** | C#, Go, Java, JS/TS, Kotlin, PHP, Python examples (sendText + webhook receiver). Python examples live in `waha/examples/python` (Flask echo bot, download-files bot) | Docs | None. Note: the Go/Python snippets omit `X-Api-Key`, which has been required by default since 2025.10.3 |
| **MCP clients** | Claude Code / Claude Desktop / Goose / OpenClaw via the MCP App | Yes (app) | P1: snippet generator |

Extensibility roadmap [DOC, 2026.8 blog]: four extension layers (Apps, Modules, Plugins, Engines). Extending WAHA today means a PR to the main repo. "Later we're planning… you publish a `@{scope}/waha-app-{name}` or `waha-module-{name}` npm package, and WAHA discovers and enables it automatically." **Implication:** the set of app types will grow and may include third-party apps. The desktop app needs a **generic JSON-config fallback** for unknown `app` values.

---

## 8. Releases, API changes & version detection

### 8.1 Versioning scheme

- CalVer `YEAR.MONTH.BUILD`, with the month **not zero-padded**: `2026.10.1`, `2026.9.2`, `2025.12.3`. The spec example is `"YYYY.MM.BUILD"`.
- Monthly release posts ("WAHA 2026.10 – …"). Patch builds within the month (e.g. 2026.8.1, 2026.8.2).
- Docker images can be pinned: `devlikeapro/waha:{browser}-{version}` (e.g. `…:chrome-2024.6.1`). `latest` is the newest.
- Latest observed in this dump: **2026.10.1** (blog dated Oct 28, 2026).
- Release notifications: GitHub "Watch → Releases" on `devlikeapro/waha`, plus monthly Patreon/Boosty summaries.

### 8.2 Detection algorithm (recommended)

1. `GET /api/server/version`. On 404, fall back to `GET /api/version` (deprecated; `/api/server/version` was added in 2024.9.1). Parse `version` → `(year, month, build)` as integers and compare as a tuple. Keep `engine` (the server default engine), `tier`, `platform` and `worker.id`.
2. Per-session engine comes from `GET /api/sessions/{s}` (detailed). Engine info is "only on detailed GET" since 2024.9.6.
3. Combine the version gate (matrix below) with runtime probing: 501 means unsupported by the engine, 404 means route absent (older server), 422 usually means the session isn't running or a precondition failed.
4. **Apps availability probe [INFER]:** `GET /api/apps?session=<s>`. 200 means the API is present. To learn which app types are enabled, the server's OpenAPI at `/-json` shows tag descriptions prefixed `DISABLED -` for disabled apps (observed for Chatwoot in the spec). `/-json` may be behind Swagger basic auth (`WHATSAPP_SWAGGER_USERNAME/PASSWORD`, auto-generated since 2025.10.3). Fallback: `GET /api/server/environment` to read `WAHA_APPS_*` / `REDIS_URL` if exposed [UNCLEAR whether it's redacted].
5. Optional "update available" badge (the 2024.4 dashboard had "Version Comparison"). Compare with the latest GitHub release of `devlikeapro/waha` [INFER: public GitHub API]. Make it opt-in for privacy.
6. Optional: the response header `traceparent` (since 2026.8.2) lets the app correlate a failed request with server logs. Show it in error details.

### 8.3 Feature → minimum server version matrix (for gating UI)

| Feature (desktop surface) | Min version | Notes |
|---|---|---|
| Dashboard exists at `/dashboard` | 2024.4 (Plus), 2024.6.3 (Core) | |
| WebSockets `/ws` | 2024.6.7. All events 2024.11.5 | Query `x-api-key`, `session=*`, `events=` |
| Granular Sessions API (create/update/start/stop/logout/restart) + metadata | 2024.9.1 | Old API deprecated but kept |
| `GET /api/server/version`, `/environment`, `/status`, `POST /api/server/stop` | 2024.9.1 | |
| Pairing code `POST /api/{s}/auth/request-code` (WEBJS) | 2024.9.6 | NOWEB had it earlier (2023.9) |
| Chat messages pagination/filters, get message by id, unread chat | 2024.10.9 | |
| Labels create/update/delete | 2024.11.1 | Labels read 2024.8.1 |
| Pin/unpin message | 2024.11.5 | |
| Chats overview + chat picture | 2024.12.6 | **Pagination required since 2026.5.1** for `POST …/chats/overview` |
| Profile API | 2025.2.3 | |
| group.v2.* events | 2025.2.4 | |
| Disappearing messages, `source` on message.any, `event.timestamp` | 2025.3.1 | |
| Read messages API, `filter.ack`, bulk sendSeen (`messageIds`) | 2025.4.2 | |
| Lids API (@lid ↔ @c.us) | 2025.5.4 | |
| Security in Core; `sha512:` API key hash | 2025.6.5 | |
| `message.edited` event; media convert API; `convert:true` | 2025.6.2–6.3 | |
| 501 for unsupported engine API | 2025.6.6 | |
| ChatWoot App (first app) | 2025.7.5 | |
| Update contact `PUT /api/{s}/contacts/{chatId}` | 2025.7.8 | |
| Session "ignore" (status/groups/channels) | 2025.8.3. Ignore broadcast 2025.9.3 | |
| `me.lid` | 2025.8.2 (GOWS/NOWEB), 2026.7.1 (WEBJS) | |
| **Secure defaults (API key mandatory)** | **2025.10.3** | Breaking |
| `/messages` `sortBy`/`sortOrder` | 2025.10.5 | |
| Auto-online presence; mentions `["all"]`; `/groups/{id}/participants/v2` | 2025.11.1–11.2 | |
| **Apps API (`/api/apps`) + Calls App + Reject Call API** | **2025.12.1** | `WAHA_APPS_ON/OFF` |
| Device/browser name config | 2025.12.3 | |
| **Per-session API keys** (Dashboard API Keys page) | **2026.1.4** | |
| GOWS storage disable | 2026.1.5 | |
| WPP engine; LID merge flag; `GET /api/{s}/contacts/{id}`; storage namespaces | 2026.3.1 | |
| **Apps on by default (in-memory)** | **2026.3.1** | |
| App enable/disable at runtime; Calls wait-before | 2026.4.1 | |
| **MCP app; key scopes (`actions`); `?x-api-key=` query auth; `GET /api/{s}/new-message-id`; custom message id on send (NOWEB/GOWS)** | **2026.4.3** | |
| **Plus merged into Core** | **2026.6.1** | |
| **Passkey pairing (GOWS)**; scoped keys `/api/keys/media` and `/control`; `me.reachoutTimelock` | **2026.7.1** | Passkey UI in Dashboard needs the browser extension |
| Group member-add-mode setting | 2026.7.2 | |
| Message capping `GET /api/sessions/{s}/capping`; timelock `GET …/timelock` | 2026.8.1 | |
| **Apps purge API + logout purge; unique apps; Brazil phone app**; stickers `POST /api/sendSticker`; group join requests + membership approval; Prometheus `/metrics`; tracing; media download control | **2026.8.2** | |
| **Phone Numbers / Argentina / Mexico apps**; Chatwoot ticks + outgoing mode | **2026.9.1** | |
| Group member-share-history-mode | 2026.9.2 | Not on WPP |
| **Group member tags API + event; Labels `type`/`isActive`; Dashboard labels in Chat UI** | **2026.10.1** | |

### 8.4 Breaking changes & deprecations (most relevant first)

- **2026.5.1** – `POST /api/{session}/chats/overview` **requires pagination** ("was silently hanging for accounts with many chats"). Always send `limit`/`offset`.
- **2026.10.1** – Non-string `x-api-key` values (arrays, objects) in header/query are rejected. `x-api-key` is redacted from WS logs. `POST /api/{session}/events` validates the `event` field.
- **2026.6.1** – Image `devlikeapro/waha-plus` → `devlikeapro/waha` (the old one is still published for now).
- **2026.3.1** – NOWEB/GOWS merge `@lid` and `@c.us` messages and chats by default (disable with the `merge` flag). Chat IDs in lists may change form.
- **2025.10.3** – **Secure by default**: requires `WAHA_API_KEY`, `WAHA_DASHBOARD_PASSWORD`, `WHATSAPP_SWAGGER_PASSWORD` and generates them if missing. Weak values ("00..00", "123", "admin", "waha") are treated as insecure. The desktop app must always send a key and should explain where to find the generated one.
- **2025.6.3** – NOWEB: edited messages are no longer in `message`/`message.any`; listen to `message.edited`.
- **2025.2.3** – `hasMedia` semantics: with `downloadMedia=false`, `hasMedia:true` if the message has media. Since 2026.8.2 `media.url` is `null` when not downloaded, while `mimetype`/`filename` are always set.
- **2024.9.5** – VENOM engine removed.
- **2024.9.1** – Old session endpoints (`POST /api/sessions/start`, `/stop`, `/logout`) **deprecated** in favour of granular ones. Stricter validation on `/api/sessions/*`.
- **2024.6** – Docker image renamed to `devlikeapro/waha` / `devlikeapro/waha-plus`.
- **2024.3** – NOWEB reactions only in `message.reaction`. `PUT …/settings/security/info-admin-only` requires a body.
- `GET /api/version` is **deprecated** → `GET /api/server/version`.
- Chatwoot via n8n is **superseded** by the Chatwoot App.
- `WAHA_API_KEY_PLAIN` is flagged as a temporary measure ("we're working on removing it").

### 8.5 2026 release highlights (month by month)

| Release (date) | Headline features |
|---|---|
| 2026.1 (Jan 31) | Per-session API keys (+ Dashboard API Keys); GOWS storage toggle; Chatwoot @lid/@c.us, delay config, mentions; GOWS video notes |
| 2026.2 (Feb 28) | Fixes pack: NOWEB channel edits/captions/templates/community; WEBJS LID and groups; auth middleware + WS guard hardening; `chatId` on presence; Dashboard app-creation fix |
| 2026.3 (Mar 31) | **WPP engine**; LID merge control; GOWS image sizes, `WAHA_GOWS_DEVICE_*` history depth; NOWEB view-once; storage namespaces; `GET contacts/{id}`; **apps without Redis**; Chatwoot de-duplication |
| 2026.4 (Apr 30) | **MCP server**; **API key scopes**; **`?x-api-key=` query auth**; `new-message-id`; `replyTo.media`; Calls app waits; app runtime disable; Chatwoot status replies; Chat UI media preview |
| 2026.5 (Jun 17) | GOWS animated Lottie→WebP stickers; status batch size env; fixes; **overview pagination required** |
| 2026.6 (Jun 21) | **WAHA Community: Plus → Core, all free**; GOWS `WAHA_CLIENT_BROWSER_NAME=Desktop` |
| 2026.7 (Jul 29) | **Passkey pairing (GOWS)**; **Reachout Timelock**; **scoped media/control keys**; member-add-mode; channel link-preview fixes; Dashboard Passkey UI and session info |
| 2026.8 (Sep 1) | **Extend WAHA guide** (Apps/Modules/Plugins/Engines); **Brazil phone app**; **group join requests**; **stickers**; **Prometheus**; **OpenTelemetry trace context**; **message capping + timelock endpoints**; **media download control**; **Apps purge + unique apps** |
| 2026.9 (Oct 2) | **Phone Numbers family** (generic/AR/MX); Chatwoot delivered/read ticks, outgoing mode, `--update-names`; group share-history mode; many WEBJS/NOWEB/GOWS fixes |
| 2026.10 (Oct 28) | **Group member tags** (API + event; Chatwoot shows tags); **Labels** consistency across engines + `type`/`isActive` (built-in lists Unread/Favourites/Groups vs user labels); Dashboard labels in Chat UI; CVE fixes (Node Brotli, file-type, shell-quote, sharp) |

### 8.6 2024–2025 highlights (not covered elsewhere)

- **2025.12:** custom device name (Linked Devices); Calls App; Reject Call API; WEBJS Polls; `message.ack.group`.
- **2025.11:** auto-online presence; leaner GOWS (gRPC client reuse, memory leak fixes, 128 MB response cap); mentions `["all"]`; participants v2; voice convertor (opustags).
- **2025.10:** Chatwoot pull commands; secure defaults.
- **2025.9:** Chatwoot 1.1 (conversation control, CSAT, templates); NOWEB 7.0-rc; session ignore broadcast; `session.status` recent statuses.
- **2025.8:** ignore chats (status/groups/channels); GOWS poll vote, sendLocation, unread chat; Send List (Plus then); WEBJS `tagsEventsOn`.
- **2025.7:** Chatwoot App (first app); Update Contact on phone; Dashboard i18n.
- **2025.6:** Security in Core; `sha512:` hashed key; `message.edited`; media convert.
- **2025.5:** WEBJS presence; GOWS polls + labels; Lids API; filter overview by ids.
- **2025.4:** Read Messages API; WEBJS group/status acks + receipts; bulk sendSeen; `filter.ack`.
- **2025.3:** GOWS 1.0 (link previews, delete/edit/reply); status to 50K contacts; disappearing messages; Dashboard search by name and phone.
- **2025.2:** Profile API; search channels (Plus then); group picture; Groups API on NOWEB/GOWS; `group.v2.*`.
- **2025.1:** GOWS engine (Go, WebSocket, "future replacement for NOWEB"); PostgreSQL session and media storage; local storage in Core.
- **2024.12:** Chats Overview API + Dashboard Chat UI; join group by link.
- **2024.11:** Event Monitor; WebSockets for all events; labels CRUD; pin message.
- **2024.10:** receive media in Core; n8n node; Typebot/Chatwoot via n8n.
- **2024.9:** S3; granular Session API; metadata; Dashboard bulk actions, env, uptime/restart; `reply_to`; server endpoints.
- **2024.8:** Labels, chat archive, call events.
- **2024.7:** Channels API, JSON logs.
- **2024.6:** NOWEB store; Dashboard in Core; HTTPS; WebSockets.
- **2024.5:** Swagger white-label.
- **2024.4:** Dashboard (Plus).

### 8.7 Scaling facts (from the "500+ sessions" post) that affect the desktop design

- Vertical guidance:
  - WEBJS: 10 sessions ≈ 270% CPU / 2.5 GB; 50 ≈ 1500% / 20 GB
  - NOWEB: 50 ≈ 150% / 4 GB; 500 ≈ 300% / 30 GB
  - "Not safe" beyond that on one server.
- Horizontal scaling means **sharding across many WAHA instances**. Each instance is stateful (sticky sessions). Each worker needs its own DB or `WAHA_WORKER_ID`. Auto-scaling ("WAHA Hub") is **not available**.
- One dashboard can connect to many servers. Since 2024.9.6 the dashboard **hides duplicated sessions across servers, matched by `session.name + me.id`**.
- **Desktop implication:** a multi-server model is first-class (url, api key, label, optional capacity). Show `worker.id`. De-duplicate sessions across servers by `name + me.id`.

### 8.8 How the official dashboard evolved (and what users miss)

| Version | Dashboard change |
|---|---|
| 2024.4 | Introduced (Plus-only): session monitor with "requires action" highlighting, start/stop/logout, QR, settings, API-key server connection, **version comparison**. Default `waha/waha` |
| 2024.6.3 | Available in Core; **connects to multiple WAHA instances** |
| 2024.9 | Bulk actions, env vars view, webhook custom headers, metadata view/search, server uptime + restart; QR and pairing-code login flows; hide duplicate sessions across servers; show `me` for STOPPED sessions |
| 2024.11.5 | **Event Monitor** (`/dashboard/event-monitor`) |
| 2024.12.6 | **Chat UI** ("as an example for Get chats overview API") |
| 2025.3.2 | Search by name and phone number |
| 2025.7.11 / 2025.8.2 / 2025.12.2 | i18n, Simplified Chinese, Italian |
| 2025.8.3 | Copy session name button |
| 2025.9.2 | `WAHA_API_KEY` warning |
| 2025.10.4–10.5 | Refreshed headers, agent name; Chatwoot queue commands via dashboard |
| 2025.11.3 | App id is a UUID |
| 2026.1.4 | **API Keys page** |
| 2026.2.2 | Fix "creating apps – `crypto.randomUUID` is undefined" (insecure-context browser bug) |
| 2026.3.1 / 2026.4.1 | Chat UI improvements: media preview, message history, more chats in overview |
| 2026.5.1 | WEBJS e2e / disappearing-messages settings |
| 2026.7.1–7.2 | **Passkey UI** (extension-assisted, DevTools fallback); session info in details; copy button in Event Monitor |
| 2026.8.x | "up dashboard" (unspecified) |
| 2026.9.x | NOWEB thumbnails in Chat UI; chat refresh fix for @lid vs @c.us |
| 2026.10.1 | **Labels in Chat UI** |

- Tech: Nuxt + PrimeVue (`devlikeapro/waha-hub/ui`), built and shipped inside the WAHA image, pinned by SHA. App config forms live in `ui/components/apps/AppConfig*.vue`.
- The docs themselves call the Chat UI "a simple Chat UI… so you can see what is possible". It's a demo, not a full client. That's the gap the desktop app fills: unified multi-session inbox, native notifications, speed, offline cache, keyboard-first UX.

---

## 9. Gotchas (consolidated)

1. **`App.config` is untyped in the spec.** Use the named config schemas (`ChatWootAppConfig`, etc.) for typed forms, and keep unknown keys on round-trip, because the docs reference Chatwoot fields (`delay`) that aren't in the schema.
2. **No response schemas** for any Apps endpoint in the spec. Treat responses defensively (serde `#[serde(default)]`, `Option`, flatten extra fields).
3. **`id` is required** by the schema, but the 2026.9 blog shows `POST /api/apps` without `id`. Always send one (`app_<uuid hex>`).
4. **Chatwoot needs Redis + `WAHA_API_KEY_PLAIN` + explicit enable.** Without them, the app type may be listed in the enum but disabled (spec tag "DISABLED – Chatwoot integration"). Behaviour of POST for a disabled app type isn't documented.
5. **Defaults differ by creation path:** Chatwoot `syncMessageStatus` is true from the Dashboard, false via API. The desktop app should send explicit values matching dashboard defaults.
6. **Unique apps** (Chatwoot, Calls, Brazil) reject a second instance per session. Uniqueness of `mcp`, `phone-numbers`, `argentine-…`, `mexican-…` isn't documented. Mixing the generic and country phone apps on one session isn't documented either.
7. **App type and session are immutable on update.** To "move" an app, delete it and recreate it.
8. **Saving an app may restart the session** (`restartOnChange` in the SDK; per-app value undocumented).
9. **Purge by name** (`POST /api/apps/{app}/{session}/purge`) only works for unique apps that are **enabled**. Purge by id works for any app.
10. **Phone-number cache endpoints return 422** when the session isn't running (memory list) or the persistent cache is off (db list). `memory`/`db` in stats can be `null`. `chatId: ""` is a confirmed negative, not an error.
11. **Phone-number regexps are JS regexes run on the server.** Rust's `regex` crate has no look-around or backreferences, so a client-side "rule tester" may disagree with the server for advanced patterns. `replace` uses JS `String.replace` `$1` semantics.
12. **`strict: true`** makes sends to non-WhatsApp numbers fail with **422**, and can block valid sends on lookup false negatives (throttling). Surface it as a clear send error in chat.
13. **MCP key exposure:** `config.key` is returned on every GET of the MCP app (`enrich`). Treat it as a secret: mask it in the UI, never log it, store it only in the OS keychain if cached. Don't send `key`/`key_id` back on PUT.
14. **Media is downloadable with any session key, regardless of scopes**, including MCP keys.
15. **`WAHA_NAMESPACE` defaults to the engine name**, so apps and API keys are per-engine unless `WAHA_NAMESPACE=all`. After an engine switch, apps "vanish".
16. **`apps` in `PUT /api/sessions/{s}`** is described as "synchronized". It may delete apps not listed. Avoid it and use `/api/apps`.
17. **Jobs Dashboard (`/jobs`)** is server HTML, not an API. Its auth model changed several times (2025.9.6 fix, 2026.4.1 "Exclude /jobs from global Swagger basic auth") [UNCLEAR how it's protected now]. Open it in the system browser.
18. **Chatwoot webhook URL format** (what to paste into Chatwoot) isn't in the docs read [UNCLEAR]. It lives under `/webhooks/` and depends on `WAHA_PUBLIC_URL`.
19. **Reject Call on WPP**: the table says ✔, the text says WEBJS/GOWS/NOWEB only [UNCLEAR].
20. **OpenAPI `/-json` may need Swagger basic auth** (credentials auto-generated since 2025.10.3), so it isn't a reliable capability source. Prefer the version matrix plus probing.
21. **`tier`** still exists in `/api/server/version` (`CORE`/`PLUS`), but after 2026.6.1 it carries no feature meaning. The Plus image may still report `PLUS`.
22. **Old integration examples** (Go/Python) send no `X-Api-Key`. Since 2025.10.3 servers require one by default.
23. **Passkey (2026.7.1, GOWS):** WebAuthn must run on the `web.whatsapp.com` origin. A native app can't do it alone. The official route is a browser extension (Chrome ID `ghpdcgnjffaaekflfpcgkgpbafmjldcp`, plus a Firefox add-on) or a DevTools console script fallback. Platform webviews (WKWebView/WebView2/WebKitGTK) are unlikely to allow WebAuthn for that RP ID [INFER; untested].
24. **`POST …/chats/overview` requires pagination since 2026.5.1.** Older clients that didn't paginate can hang.
25. **CalVer parsing:** don't compare versions as strings (`2026.9.2` > `2026.10.1` lexically). Parse integers.

---

## 10. UI/UX recommendations for the desktop app

### 10.1 Placement & navigation

- **Per-session "Apps" tab** (mirrors the official Dashboard). Also a **server-level "Apps overview"** listing all apps across sessions via `GET /api/sessions?expand=apps&all=true` (one request per server; cheap).
- **App catalog cards** ("Add app"): icon, name, one-line purpose, badges (`Needs Redis`, `Unique`, `Since 2026.9`, `Disabled on server`). Grey out types the server version doesn't support (version matrix §8.3) or that are disabled (detection §8.2).
- **Enable/disable toggle** on each app row (`PUT` with `enabled`). **Purge data** action (`POST /api/apps/{id}/purge`) with a confirm dialog. **Delete** with a confirm dialog. Show a non-blocking toast: "Session may restart to apply changes".

### 10.2 Config editing strategy (Rust-friendly)

- Typed forms for the 7 known apps, generated from the config structs (§3), **plus a raw JSON editor tab** for every app (unknown future/community apps, undocumented fields like Chatwoot `delay`).
- Round-trip safety: deserialize into `serde_json::Value`, edit known fields in place, never drop unknown keys. Strip read-only fields (`key`, `key_id`) on PUT.
- Generate IDs locally: `app_` + uuid v4 hex.

### 10.3 Per-app UX

- **Reject Calls (P1):** two cards (Direct calls / Group calls), each with a "Reject" toggle, an auto-reply textarea (with emoji and WhatsApp-markdown preview), and "wait before decline" / "wait before reply" seconds steppers. Show an engine note when `call.accepted`/`call.rejected` events are limited.
- **MCP (P1):** a wizard.
  1. Show a risk banner (paraphrase the docs' warning).
  2. Scope toggles with least-privilege presets: "Read-only assistant" (read), "Messaging assistant" (read+send, the docs' default), "Custom". Default `delete:false`.
  3. Create, then show the key **once, masked**, with a copy button.
  4. Copy-ready config tabs for Claude Code / Claude Desktop / Goose / OpenClaw with the server URL + `/mcp` and the key filled in. Warn if the server URL is `localhost` but the AI client runs elsewhere.
  5. "Pause agent" = disable the app or set key `isActive:false` via `PUT /api/keys/{key_id}`.
  6. "Rotate key" = delete and recreate the app [INFER; no rotate API documented].
- **Phone Numbers (P1 config, P2 inspector):**
  - Country quick-picks (🇧🇷 🇦🇷 🇲🇽 = dedicated apps, zero config) and "Custom rules" (generic app) with a rules table (regexp, replace), drag to reorder ("first match wins"), presets (Mexico, Argentina, "only 52|54", "all numbers").
  - **Rule tester:** type a number and see which rule matches and the candidate forms (client-side, flagged "approximate – evaluated on server with JS regex").
  - Toggles: strict (with a warning), lookup; TTL inputs with duration validation (`30m`, `24h`, `7d`, `31d`).
  - **Cache inspector:** stats header (memory/db/verified), virtualized paged tables for memory (only when running) and DB, "confirmed negative" badge for `chatId:""`, Purge button.
  - **Chat integration:** when a send fails with 422 and a phone app is strict, show "Number not on WhatsApp (verified by Phone Numbers app)".
- **Chatwoot (P2):** a sectioned form.
  - Connection: url, accountId, accountToken (secret), inboxId, inboxIdentifier, plus a "Test" button [INFER: the client could call Chatwoot's API directly; optional].
  - Behaviour: **conversation-mode preset** (Single vs Multiple) that sets `sort` + `status`, with a reminder of the matching Chatwoot inbox setting.
  - Message status: syncMessageStatus default ON like the Dashboard; outgoing mode; markAsRead.
  - Commands: server/queue toggles.
  - Locale, link-preview quality.
  - Language overrides: a YAML editor with the documented recipes as snippets.
  - Prerequisite checker: Redis present? `WAHA_API_KEY_PLAIN` set? Apps enabled? (from `/api/server/environment` when available). Link-outs to the Jobs Dashboard `/jobs` and the docs article series.

### 10.4 Session lifecycle hooks

- **Logout dialog:** a checkbox "Also delete app data (Chatwoot sync data, phone-number caches…)" → `{"apps":{"purge":true}}` (≥ 2026.8.2 only).
- **Create session wizard:** optional step "Add apps" (Reject Calls / Phone Numbers / MCP). Implement it as separate `POST /api/apps` calls after the session is created, not via `apps[]`, to keep error handling per app.

### 10.5 Server / version panel (P0)

- On connect: call `/api/server/version` + `/api/server/status` + `/health`. Show version, engine, tier, platform, worker id, uptime, health.
- Build a `Capabilities` struct from version + engine. Hide or disable UI features below their minimum version (with a tooltip "Requires WAHA ≥ 2026.8.2"). Map 501 to "Not supported by <ENGINE>".
- "What's new on this server" drawer: a bundled static table of release highlights keyed by version (from §8.5/8.6), so users see features unlocked by upgrading. Optional opt-in check of the latest GitHub release.
- If `version < 2026.6.1 && tier == CORE`: show the "Your server is pre-Community; upgrade to unlock media, multi-session…" hint.

### 10.6 Integrations (P2)

- "Connect n8n" helper: paste the WAHA Trigger webhook URL, pick events, and it updates the session webhooks (handled in the webhooks slice).
- Static "Integrations" page with links (n8n node + templates, Typebot, Live Helper Chat, Uptime Kuma, MCP clients). Nothing to call on the server.

### 10.7 Performance notes for a Rust client

- One `GET /api/sessions?expand=apps` per server per refresh instead of N `GET /api/apps?session=` calls.
- Cache app lists per session in local storage (SQLite) and invalidate on user edits. There are no app events to subscribe to, so refresh on focus or a slow poll.
- Cache inspector tables must be virtualized and paginated (`limit`/`offset`). DB cache can be large (TTL 31d).
