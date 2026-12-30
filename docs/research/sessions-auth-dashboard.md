# WAHA Research — Sessions, Auth & Dashboard

> Slice: `sessions-auth-dashboard` · Target WAHA version: **2026.10.1** (OpenAPI spec) · Researched: 2026-11-26
>
> Sources (all read in full): `docs/how-to/sessions`, `docs/how-to/dashboard`, `docs/how-to/swagger`,
> `docs/how-to/security`, `docs/how-to/waha-plus`, `docs/how-to/install`, `docs/overview/*` (introduction,
> quick-start, faq, how-to-avoid-blocking), `docs`, `docs/how-to` index pages, plus the OpenAPI spec
> (`openapi.json`, tags `🖥️ Sessions`, `📱 Pairing`, `🔑 Api Keys`, `🆔 Profile`).
> Cross-checked against: `docs/how-to/profile`, `docs/how-to/events` (session.status + WebSocket sections),
> `docs/engines/gows` (FAILED reasons), `docs/how-to/engines`, `docs/how-to/config`, `blog/waha-passkey`,
> dashboard-related blog posts and the changelog.
>
> **Checked against WAHA 2026.11.1** on 2026-12-16: the OpenAPI document and the changelog, plus `docs/how-to/proxy`.
> New for this slice: `config.proxy.scheme` (`http`, `https` or `socks5`), a `config.proxy.server` that can be a
> full URL (see `engines-config-infra.md`), and ten `POST …/proxy/…` endpoints that test a proxy. Nothing was removed.
>
> **Checked against WAHA 2026.12.1** on 2026-12-30: the OpenAPI document and the changelog. New for this slice, and nothing
> was removed: `GET /api/sessions/{session}` answers `SessionDetailedInfo`, which is `SessionInfo` plus a required
> `engine: { engine }` (§1, open question 2), and `WebhookConfig.events` is an enum of event names. The changelog adds
> `config.ignore.bots`, which the document doesn't have yet.
>
> Anything not stated by the docs is marked **(unverified)** or listed under [Open questions](#13-open-questions).

---

## 0. TL;DR for the implementation plan

1. **A session is one WhatsApp account (one phone number).** Its `name` works as its ID. One WAHA server can hold
   many sessions. **The engine (WEBJS / WPP / NOWEB / GOWS) is set for the whole server** with
   `WHATSAPP_DEFAULT_ENGINE`. The create-session API has no `engine` field.
2. **Lifecycle:** `create (start=true|false)` → `STARTING` → `SCAN_QR_CODE` → (`PASSKEY_REQUIRED` →
   `PASSKEY_CONFIRMATION_REQUIRED`)? → `WORKING`. `FAILED` and `STOPPED` can happen at any point. All of it
   arrives on the `session.status` event (WebSocket `/ws` or webhook).
3. **Auth is just one header: `X-Api-Key`.** Keys are either the env master key (`WAHA_API_KEY`), **admin keys**
   (all sessions) or **session keys** (one session, with optional `actions` scopes:
   read/send/control/setting/app/delete). Keys are managed via `/api/keys`.
4. **WAHA Plus no longer exists as a separate tier.** Since **2026.6.1** every former Plus feature is in the
   free `devlikeapro/waha` image. Older servers may still report `tier: "CORE"` with real limits, so the app
   should use version detection rather than tier gating.
5. **The built-in dashboard** is a Vue3 + PrimeVue web app served at `/dashboard`, behind a separate
   username/password. It is a decent admin console with a deliberately "simple" Chat UI. It has no unified
   multi-account inbox, no desktop integration and no visible anti-ban guidance. This is the gap the desktop
   app fills.
6. **Health signals the UI must surface:** Reachout Timelock (error 463), Message Capping (error 475) and GOWS
   `FAILED.data.reason` (bans, logged out, stream replaced, and so on). **Restarting or re-pairing never fixes
   these.** The UI must actively stop users from doing it.

---

## 1. Core concepts

| Concept | Facts from docs |
|---|---|
| Session | "Session represents a WhatsApp Account (Phone Number) connected to WAHA that you can use to send and receive messages." |
| Session name | Used "more like 'id'", called `name` for historical reasons. **Optional on create**: if omitted it is auto-generated (e.g. `session_123123123`). The allowed characters were limited in 2025.8.1 (#1163). **The exact allowed charset is not documented.** |
| Engine | Server-wide, via `WHATSAPP_DEFAULT_ENGINE` (`WEBJS` default; `WPP`, `NOWEB`, `GOWS`). Each engine has its own storage namespace (`WAHA_NAMESPACE`, `WAHA_SESSION_NAMESPACE`), so switching engines hides the old sessions and API keys unless `WAHA_NAMESPACE=all`. |
| Engine info in responses | Docs examples show `"engine": {"engine": "NOWEB"}` on session objects. The changelog (2024.9) says "Retrieve engine info only on detailed `GET /api/sessions/{name}`". The OpenAPI `SessionInfo` schema **does not declare `engine`**; since 2026.12.1 the detailed GET's `SessionDetailedInfo` does. Get it from `GET /api/server/version` (`WAHAEnvironment.engine`) and from event envelopes (`engine`, `environment.engine`). |
| Multi-session | "WAHA supports multiple sessions in one container." Resource needs per engine are in [§7.3](#73-resource-guidance-faq). |
| Workers | `assignedWorker` on `SessionInfo`; `WAHA_WORKER_ID`. Workers restore their own sessions after a restart (`WAHA_WORKER_RESTART_SESSIONS=True` by default). |
| Persistence | The session's auth state survives restarts if session storage is mounted (`/app/.sessions` volume, or PostgreSQL / MongoDB). Autostart restores previously running sessions. |
| Metadata | Free-form `config.metadata` key/value strings. Echoed in list/get responses and in **every event envelope** (`metadata`). WAHA itself never uses it. The current dashboard can search sessions by it. |

---

## 2. Session lifecycle & statuses

### 2.1 Status enum (OpenAPI `SessionInfo.status` / `SessionDTO.status`)

`STOPPED | STARTING | SCAN_QR_CODE | PASSKEY_REQUIRED | PASSKEY_CONFIRMATION_REQUIRED | WORKING | FAILED`

| Status | Meaning (docs) | `payload.data` on `session.status` | Desktop UI treatment | Sensible actions |
|---|---|---|---|---|
| `STOPPED` | Session is stopped. Stop does **not** log out or delete anything. | `null` | Grey chip. "Start" is the primary action. | Start, Edit config, Delete |
| `STARTING` | Session is starting. GOWS also goes here during recoverable reconnects (503/500/keepalive). | `null` | Spinner chip. Don't alarm the user. Show "Reconnecting…" if it was `WORKING` before. | Stop |
| `SCAN_QR_CODE` | Needs a QR scan **or** a phone-number pairing code. **Re-emitted every time the QR changes.** | `null` | "Needs action" badge. Open the pairing panel automatically. | Show QR, Request code, Stop, Restart |
| `PASSKEY_REQUIRED` | WhatsApp wants a WebAuthn assertion to finish pairing (**GOWS only**). | WebAuthn request options (`challenge`, `timeout`, `rpId`, `allowCredentials[]`, `userVerification`, `extensions?`) | "Needs action". Show the passkey step. | Sign passkey, Stop |
| `PASSKEY_CONFIRMATION_REQUIRED` | The user must check a code against the one on the phone. Rare. | `{ "code": "1234" }` | Large code display with "It matches" button. | Confirm, Stop |
| `WORKING` | Ready. May carry `reachoutTimelock` and/or `messageCapping` info. | `null`, `{reachoutTimelock}`, or `{messageCapping}` | Green chip. Overlay a warning badge if timelocked or capped. | Stop, Restart, Logout, Screenshot (WEBJS/WPP) |
| `FAILED` | "Likely either authorization is required again or device has been disconnected." On GOWS, `data.reason` explains why. | GOWS: `{ reason: { event, ...raw } }`; others: undocumented | Red chip. Map the reason to plain language and a recommended action ([§4.12](#412-gows-failed-reason-payloaddatareason)). | Restart, then Logout + Start. For a **TemporaryBan: wait, do not re-pair** |

### 2.2 Lifecycle diagram (from the docs' narrative; the image itself wasn't in the text dump)

```
                 POST /api/sessions (start=false)
   (none) ───────────────────────────────────────────▶ STOPPED
     │                                                   │  ▲
     │ POST /api/sessions (start=true, default)          │  │ POST …/stop  (idempotent, keeps auth)
     ▼                                                   ▼  │
  STARTING ◀──────────── POST …/start (idempotent) ── STOPPED
     │  ▲
     │  └──── (GOWS) recoverable reconnect ◀──────────┐
     ▼                                                │
  SCAN_QR_CODE  (re-emitted on every QR rotation;     │
     │           QR #1 60 s, then 20 s each, max 6 →  │
     │           FAILED)                              │
     ├─────────▶ PASSKEY_REQUIRED (GOWS) ─▶ PASSKEY_CONFIRMATION_REQUIRED (rare)
     │                    │                         │
     ▼                    ▼                         ▼
  WORKING ◀───────────────┴─────────────────────────┘
     │   (re-issued WORKING with data.reachoutTimelock / data.messageCapping)
     ▼
  FAILED  ── POST …/restart ──▶ STARTING …
          ── POST …/logout  ──▶ (auth wiped, restarted from scratch if it was running) ──▶ SCAN_QR_CODE
DELETE /api/sessions/{s}: stop + logout + remove config (idempotent) ──▶ (gone)
```

### 2.3 Action semantics (exact, from docs)

| Action | Endpoint | Semantics |
|---|---|---|
| Create | `POST /api/sessions` | Creates **and starts** by default (`start: true`). `start:false` → created in `STOPPED`. Returns `201 SessionDTO`, usually `status: "STARTING"`. |
| Update | `PUT /api/sessions/{session}` | Send the **full new configuration**: it replaces the old one rather than merging. ⚠️ "If the session not in STOPPED status, it'll be stopped and started with a new configuration" (an implicit restart). |
| Start | `POST /api/sessions/{session}/start` | Session must exist. Idempotent. |
| Stop | `POST /api/sessions/{session}/stop` | Idempotent. Doesn't log out or delete anything. |
| Restart | `POST /api/sessions/{session}/restart` | If running, stop then start. |
| Logout | `POST /api/sessions/{session}/logout` | Removes auth info and data, **keeps the config**. If running → logged out **and started from scratch** (so it goes back to QR). If `WORKING` → also removes the device from the phone's "Linked devices". Optional body `{ "apps": { "purge": true } }` also purges the Apps storage (messages, caches). |
| Delete | `DELETE /api/sessions/{session}` | Stops if running, logs out, removes config **and** data. Idempotent. |

---

## 3. Endpoint reference

Legend: **Eng** = engine support from the docs' feature tables (W=WEBJS, P=WPP, N=NOWEB, G=GOWS).
**Plus-only**: nothing in this slice is Plus-only on ≥ 2026.6.1 (see [§7.1](#71-waha-plus-vs-core)).
All endpoints use the `api_key` security scheme (header `X-Api-Key`) unless noted.

### 3.1 Sessions (`🖥️ Sessions`)

| Method | Path | Purpose | Key params / body | Response | Eng | Min version* |
|---|---|---|---|---|---|---|
| GET | `/api/sessions` | List sessions | `?all=true` (**include STOPPED, which the default omits**), `?expand=apps` (array, enum `apps`) | `200 SessionInfo[]` | WPNG | — |
| POST | `/api/sessions` | Create (and optionally start) | `SessionCreateRequest { name?, start?=true, config?: SessionConfig, apps?: App[] }` | `201 SessionDTO` | WPNG | — |
| GET | `/api/sessions/{session}` | Session details | `?expand=apps` | `200 SessionInfo` (+ `engine` per docs) | WPNG | — |
| PUT | `/api/sessions/{session}` | Replace config (restarts if not STOPPED) | `SessionUpdateRequest { config?: SessionConfig, apps?: App[] }` (docs examples also send `name`) | `200 SessionDTO` | WPNG | — |
| DELETE | `/api/sessions/{session}` | Stop + logout + delete | — | `200` (empty) | WPNG | — |
| GET | `/api/sessions/{session}/me` | Authenticated account | — | `200 MeInfo`, or **`null`** if stopped / not authenticated | WPNG | — |
| GET | `/api/sessions/{session}/timelock` | **Fresh** Reachout Timelock state from WhatsApp. Also updates `me.reachoutTimelock` and re-emits `session.status` if it changed. | — | `200 ReachoutTimelockData` (`isActive:false` straight away when there's no enforcement) | W N G (docs). WPP not listed | 2026.8.1 |
| GET | `/api/sessions/{session}/capping` | **Fresh** Message Capping quota from WhatsApp. Also updates `me.messageCapping` and re-emits `session.status` if it changed. | — | `200 MessageCappingData` | Not stated in docs (examples use GOWS) | 2026.8.1 |
| POST | `/api/sessions/{session}/start` | Start (idempotent) | — | `201 SessionDTO` | WPNG | — |
| POST | `/api/sessions/{session}/stop` | Stop (idempotent) | — | `201 SessionDTO` | WPNG | — |
| POST | `/api/sessions/{session}/restart` | Restart | — | `201 SessionDTO` | WPNG | — |
| POST | `/api/sessions/{session}/logout` | Logout (keeps config) | `SessionLogoutRequest { apps?: { purge?: false } }` | `201 SessionDTO` | WPNG | — |

\* "Min version" comes from changelog and blog entries, for feature detection against older servers. A dash means it has
existed long enough not to matter.

**Deprecated, don't use** (still in the spec):

| Method | Path | Old behaviour |
|---|---|---|
| POST | `/api/sessions/start` | Upsert (create or update) and start. Body `{ name*, config? }` |
| POST | `/api/sessions/stop` | Stop; `{ name*, logout?=false }` → with `logout:true` it stops, logs out **and deletes** |
| POST | `/api/sessions/logout` | `{ name* }` → stop, logout and **delete** |

### 3.2 Pairing / auth (`📱 Pairing`)

| Method | Path | Purpose | Key params / body | Response | Eng |
|---|---|---|---|---|---|
| GET | `/api/{session}/auth/qr` | Current QR | `?format=image` (default) \| `raw`. `Accept: image/png` → binary PNG. `Accept: application/json` → `{mimetype, data(base64)}`. `format=raw` → `{ value }` | `200` `Base64File` \| `QRCodeValue` \| PNG | WPNG |
| POST | `/api/{session}/auth/request-code` | Pairing code for "Link with phone number" | `RequestCodeRequest { phoneNumber*: "12132132130" (international, no +), method?: "sms"\|"voice" (leave empty for Web pairing) }` | Docs: `{ "code": "ABCD-ABCD" }` (the spec declares `201` with no schema) | WPNG |
| GET | `/api/{session}/auth/passkey/challenge` | Pending WebAuthn challenge (only while `PASSKEY_REQUIRED`) | — | `200 PasskeyChallenge`; **`422` if nothing pending** | G only |
| POST | `/api/{session}/auth/passkey` | Submit the WebAuthn assertion | `PasskeyAssertionRequest` (= `credential.toJSON()`) | `201` | G only |
| GET | `/api/{session}/auth/passkey/confirmation` | Pending confirmation code (only while `PASSKEY_CONFIRMATION_REQUIRED`) | — | `200 { code }`; **`422` if nothing pending** | G only |
| POST | `/api/{session}/auth/passkey/confirm` | User confirms that the code matches | — | `201` → session goes `WORKING` | G only |
| GET | `/api/screenshot` | Screenshot of the browser session | `?session=default` (required). `Accept: application/json` → `{mimetype, data}` | `200` image (spec: `image/jpeg`; docs: `image/png`) \| `Base64File` | **W P only** (➖ NOWEB/GOWS) |

Notes:
- The passkey challenge and code are dropped once the session is authorized or stopped. Both GETs return 422 again after that.
- The 2026.7 blog mentions `GET /api/{session}/auth/passkey`. The spec only has `/auth/passkey/challenge` (GET) and `/auth/passkey` (POST). **Use the spec paths.**

### 3.3 Profile (`🆔 Profile`) — the logged-in account's own profile

| Method | Path | Purpose | Body | Response | Eng |
|---|---|---|---|---|---|
| GET | `/api/{session}/profile` | Get my profile | — | `200 MyProfile { id*, name*, picture* (nullable URL) }` | WPNG |
| PUT | `/api/{session}/profile/name` | Set display name | `{ name* }` | `200 { success }` | WPNG |
| PUT | `/api/{session}/profile/status` | Set "About" text | `{ status* }` | `200 { success }` | WPNG |
| PUT | `/api/{session}/profile/picture` | Set avatar | `{ file*: RemoteFile{mimetype*, url*, filename?} \| BinaryFile{mimetype*, data*(base64), filename?} }` | `200 { success }` | WPNG |
| DELETE | `/api/{session}/profile/picture` | Remove avatar | — | `200 { success }` | WPNG |

(Picture update was Plus-only before the merge, per an old changelog entry.)

### 3.4 API keys (`🔑 Api Keys`)

| Method | Path | Purpose | Body | Response |
|---|---|---|---|---|
| GET | `/api/keys` | List all keys | — | `200 ApiKeyDTO[]`. **The plaintext `key` is included.** |
| POST | `/api/keys` | Create a key | `ApiKeyRequest { isAdmin*: bool=false, session*: string\|null, isActive*: bool=true, actions?: SessionActionsDTO\|null }` | `201 ApiKeyDTO` |
| PUT | `/api/keys/{id}` | Update a key (full body: the 3 required fields + actions) | `ApiKeyRequest` | `200 ApiKeyDTO` |
| DELETE | `/api/keys/{id}` | Delete | — | `200` |
| POST | `/api/keys/media` | **Idempotent** download-only key for one session (all actions false, media still works) | `{ session* }` | `201 ApiKeyDTO` (id like `key_id_media_default`). `422` if the session doesn't exist |
| POST | `/api/keys/control` | **Idempotent** control-only key (for opening the QR or screenshot in a browser) | `{ session* }` | `201 ApiKeyDTO` (id like `key_id_control_default`). `422` if the session doesn't exist |

Version timeline: per-session keys 2026.1.4 → `actions` scopes 2026.4.3 → media/control scoped keys 2026.7.1.
`x-api-key` query param: 2026.4.

### 3.5 Server endpoints the session manager also needs (owned by the observability slice)

| Method | Path | Use in the app | Auth |
|---|---|---|---|
| GET | `/ping` | Reachability check before asking for a key → `{ message: "pong" }` | **none** (no security in spec) |
| GET | `/health` | Server health (`status`, `info`, `error`, `details`). `503` when unhealthy | key |
| GET | `/api/server/version` | **Detect version, engine, tier, platform, browser, worker** → `WAHAEnvironment` | key |
| GET | `/api/server/status` | `startTimestamp`, `uptime` (ms), `worker.id` | key |
| GET | `/api/server/environment` | Env vars (`?all=true` for all) | key |
| POST | `/api/server/stop` | Stop or restart the server (`{force?}`); Docker restarts it | key |
| GET | `/-json` | The server's own OpenAPI document. Useful for **feature detection**, but Swagger may be disabled or behind basic auth | Swagger basic auth if set |
| WS | `/ws?x-api-key=…&session=*&events=…` | Live events (see [§5](#5-events)) | query param |

### 3.6 Discrepancies between docs and spec (trust the spec)

| Docs say | Spec (2026.10.1) says |
|---|---|
| Feature table: `POST /api/{session}/auth/qr` | `GET /api/{session}/auth/qr` (the docs' own detailed section also uses GET) |
| Feature table: Update = `POST /api/sessions/{name}/` | `PUT /api/sessions/{session}` |
| Feature table: Logout = `POST /api/sessions/logout` | That's the **deprecated** logout+delete. Per-session logout is `POST /api/sessions/{session}/logout` |
| Screenshot returns `image/png` | `image/jpeg` declared. Use `Accept: application/json` and read `mimetype` |
| `request-code` returns `{code}` | `201` with no schema declared |
| `SessionInfo` has `engine` | Not declared in the schema |
| `GET /api/sessions` security | Spec lists `api_key` **or** `oauth2 [read:items]`, but no oauth2 scheme exists in `components`. Looks like a spec artifact; ignore it |

---

## 4. Payload shapes the UI needs

### 4.1 `SessionInfo` (list / get)

```jsonc
{
  "name": "default",                       // required
  "status": "WORKING",                     // required, enum (§2.1)
  "me": {                                  // MeInfo | null
    "id": "11111111111@c.us",              // required
    "lid": "123123@lid",                   // GOWS/NOWEB since 2025.8.2
    "jid": "123123:123@s.whatsapp.net",    // id with device number
    "pushName": "WAHA",                    // required
    "reachoutTimelock": null,              // ReachoutTimelockData | null
    "messageCapping": null                 // MessageCappingData | null
  },
  "engine": { "engine": "NOWEB" },         // per docs; not in OpenAPI; maybe only on GET /{name}
  "assignedWorker": "waha",                // string
  "presence": {},                          // required, untyped object (semantics undocumented)
  "timestamps": { "activity": 1700000000000 }, // required; activity number|null (unit undocumented, likely ms)
  "config": { /* SessionConfig */ },
  "apps": [ /* App[] — only with ?expand=apps */ ]
}
```

`SessionDTO` (returned by create/update/start/stop/restart/logout) = `{ name, status, config }` only.

### 4.2 `SessionConfig` (full)

```jsonc
{
  "metadata": { "user.id": "123", "user.email": "email@example.com" }, // string map; echoed in every event
  "proxy":    { "server": "localhost:3128", "username": "u", "password": "p" }, // server* has no scheme prefix
  "debug": false,                                        // verbose logs for this session
  "ignore":   { "status": false, "groups": false, "channels": false, "broadcast": false },
  "client":   { "deviceName": "MacOS", "browserName": "Firefox" }, // "Browser (Device)" in Linked Devices
  "noweb":    { "markOnline": true, "store": { "enabled": true, "fullSync": false } }, // NOWEB only
  "gows":     { "storage": { "messages": true, "groups": true, "chats": true,
                             "labels": true, "contacts": true, "messageSecrets": true } }, // GOWS only; null/omitted = enabled
  "webjs":    { "tagsEventsOn": false },                 // WEBJS only; needed for message.ack / presence.update
  "webhooks": [{
    "url": "https://…", "events": ["message", "session.status"],
    "hmac": { "key": "secret" },
    "retries": { "policy": "constant|linear|exponential", "delaySeconds": 2, "attempts": 15 },
    "customHeaders": [{ "name": "X-My-Custom-Header", "value": "Value" }]
  }]
}
```

Field notes for forms:
- `ignore.*` filters **events and storage** (GOWS/NOWEB DB) for those chat types. It does **not** limit sending or `engine.event`. If `ignore` is omitted, the server env defaults apply (`WAHA_SESSION_CONFIG_IGNORE_*`). `broadcast` covers `*@broadcast` except `status@broadcast`.
- `client.browserName`: use a real browser (Chrome, Firefox, IE, Opera, Safari, Edge). On GOWS, `Desktop` is also allowed and shows only the device name. Any other value makes WhatsApp show a generic "Other device". **GOWS ignores the per-session `client` and only reads the env vars** (`WAHA_CLIENT_DEVICE_NAME`, `WAHA_CLIENT_BROWSER_NAME`). **A custom device name is applied only to the QR flow; pairing-code auth is "likely to fail" with a custom device name set.**
- `noweb.store.fullSync`: download all history on pairing. Otherwise only about 90 days are downloaded and some contacts may be missing. `store.enabled` is needed for the NOWEB chats/contacts/messages APIs (so the chat client depends on it).
- `gows.storage.contacts=false` means no contacts API data, no contact names in chats, no push-name updates, and status-to-all-contacts stops working. `messageSecrets=false` means poll votes, event responses and bot messages can't be decrypted.
- `webjs.tagsEventsOn` comes with a warning: it may hurt performance and stability.
- Global webhooks set through env do **not** appear in `session.config.webhooks`.

### 4.3 `App` (session apps, `?expand=apps` / `apps` in create/update)

`{ id*, session*, app*: "calls"|"chatwoot"|"mcp"|"phone-numbers"|"brazilian-phone-numbers"|"argentine-phone-numbers"|"mexican-phone-numbers", config*: object, enabled?: true }`.
Docs recommend the dedicated Apps API (`/api/apps`) over embedding apps in sessions. Use long random IDs for chatwoot (`app_<uuid-no-dashes>`).

### 4.4 `ReachoutTimelockData`

```json
{ "enforcementType": "RESTRICT_ALL_COMPANIONS", "isActive": true, "timeEnforcementEnds": 1784477333 }
```
- `timeEnforcementEnds`: **unix seconds**, nullable.
- `enforcementType` is informational and an **open set**. Spec enum: `DEFAULT, BIZ_QUALITY, BIZ_COMMERCE_VIOLATION_{ADULT, ALCOHOL, ANIMALS, BODY_PARTS_FLUIDS, DATING, DIGITAL_SERVICES_PRODUCTS, DRUGS, DRUGS_ONLY_OTC, GAMBLING, HEALTHCARE, REAL_FAKE_CURRENCY, SUPPLEMENTS, TOBACCO, VIOLENT_CONTENT, WEAPONS}, WEB_COMPANION_ONLY, RESTRICT_ALL_COMPANIONS`.
- `me.reachoutTimelock` stays `null` until an enforcement has been seen. `GET …/timelock` returns `isActive:false` straight away.

### 4.5 `MessageCappingData`

```json
{ "cappingStatus": "FIRST_WARNING", "totalQuota": 1000, "usedQuota": 640,
  "cycleStart": 1782874800, "cycleEnd": 1785553199, "mvStatus": "NOT_ELIGIBLE", "oteStatus": "NOT_ELIGIBLE" }
```
- `cappingStatus`: `NONE | FIRST_WARNING | SECOND_WARNING | CAPPED` (open set).
- `totalQuota = -1` means no cap. Cycle timestamps are **unix seconds** and nullable. `mvStatus`/`oteStatus` are informational (Meta Verified / one-time engagement).

### 4.6 QR responses

- `Accept: image/png` → raw PNG bytes.
- `Accept: application/json` → `{ "mimetype": "image/png", "data": "<base64>" }`.
- `?format=raw` → `{ "value": "<string to encode as QR>" }`. **Recommended for the desktop app:** render it locally (sharp at any DPI, themeable, no PNG decode).

### 4.7 Pairing code

Request `{ "phoneNumber": "12132132130" }` → response `{ "code": "ABCD-ABCD" }`. Docs: "Always add QR code auth flow in your application as a fallback, because the pairing code is not always available and works as expected."

### 4.8 Passkey

`PasskeyChallenge` (also the `data` of `PASSKEY_REQUIRED`):
```json
{ "challenge": "9WVUYm9AsQ...", "timeout": 60000, "rpId": "web.whatsapp.com",
  "allowCredentials": [{ "id": "AX8bTgH2...", "type": "public-key", "transports": ["internal","hybrid"] }],
  "userVerification": "required", "extensions": {} }
```
`PasskeyAssertionRequest` (POST body = `credential.toJSON()`):
```json
{ "id": "AX8bTgH2...", "rawId": "AX8bTgH2...", "type": "public-key",
  "response": { "clientDataJSON": "eyJ0eXBl...", "authenticatorData": "SZYN5YgO...",
                "signature": "MEUCIQD...", "userHandle": "MTIzNDU2" } }
```
`PasskeyConfirmationResponse`: `{ "code": "1234" }`.

### 4.9 API key

```json
{ "id": "key_id_00000000000000000000000000", "key": "key_11111111111AAAAAAAAAAAAAAAAAAAAA",
  "isActive": true, "isAdmin": false, "session": "default",
  "actions": { "read": true, "send": false, "control": false, "setting": false, "app": false, "delete": false } }
```
`actions: null` means the default permissions apply (see [§6.3](#63-session-key-scopes)). `actions` is only valid when `isAdmin:false`.

### 4.10 `WAHAEnvironment` (`GET /api/server/version`)

`{ version: "YYYY.MM.BUILD", engine: "WEBJS", tier: "PLUS"|"CORE", browser: "/usr/…/chrome", platform: "linux/x86", worker: { id } }`

### 4.11 Event envelope (webhook and WebSocket)

```jsonc
{
  "id": "evt_1111111111111111111111111111",  // lower-case ULID
  "timestamp": 1741249702485,                // ms
  "event": "session.status",
  "session": "default",
  "metadata": { "user.id": "123" },          // from session config
  "me": { "id": "71111111111@c.us", "pushName": "~" }, // if authenticated & WORKING
  "payload": { /* event specific */ },
  "environment": { "version": "2023.10.12", "engine": "WEBJS", "tier": "CORE" },
  "engine": "WEBJS"
}
```

`session.status` payload:
```jsonc
{
  "name": "default",          // present in some examples
  "status": "WORKING",
  "statuses": [ { "status": "STOPPED", "timestamp": 1700000001000 }, … ], // recent 3, ms
  "data": null                 // or passkey challenge / {code} / {reachoutTimelock} / {messageCapping} / GOWS {reason}
}
```

### 4.12 GOWS FAILED reason (`payload.data.reason`)

| `reason.event` | Extra fields | Meaning | Recommended action (docs) |
|---|---|---|---|
| `LoggedOut` | `Reason` (code) | Device unpaired: logged out from the phone, account locked or banned. Session data wiped. | Logout + Start, re-pair |
| `TemporaryBan` | `Code`, `Expire` (how long the ban lasts: a **duration** in nanoseconds, counted from the event; 0 = unknown; see engines §2.7) | The **account** is temporarily banned (the phone too) | **Wait** until it expires, then Restart. Re-pairing does not help |
| `ClientOutdated` | — | WhatsApp rejects the client version (405) | Update WAHA |
| `StreamReplaced` | — | Another client is using the same session keys (two WAHA instances sharing a store) | Ensure only one instance runs it, then Restart |
| `ConnectFailure` | `Reason`, `Message`, `Raw` | Other connect failure | Restart; if it repeats, Logout + Start |
| `CATRefreshError` | — | Meta crypto token refresh failed (413/414), practically never happens | Restart |

`Reason` codes: 400 generic · 401 logged out from another device · 402 temp-banned · 403 locked / primary device gone ·
405 client too old · 406 banned · 409 UA rejected · 413/414 token (not WhatsApp) · 415 not found · 418 client unknown ·
500/503 server issues (auto-reconnect, no FAILED). **402, 403 and 406 are all treated as banned.**

TemporaryBan `Code`: 101 too many messages to non-contacts · 102 too many people blocked you · 103 too many groups with
non-contacts · 104 same message to too many people · 106 too many broadcast-list messages · other = ToS violation.
"Repeated temporary bans may end in a permanent one (406)."

---

## 5. Events

| Event | Engines | Notes |
|---|---|---|
| `session.status` | WPNG | The single source of truth for lifecycle, QR rotation, passkey steps, timelock and capping hints, and GOWS failure reasons. A 2026.1.2 fix removed duplicated `session.status` emissions, so older servers may send duplicates. **Handlers must be idempotent.** |
| `engine.event` | WPNG | Low-level, internal. **Not included in `events=*`**; ask for it explicitly with `events=*&events=engine.event`. Only useful in an "Engine debug" view. |
| `state.change` | WPNG | **Deprecated.** Internal engine state. Don't use it. |

WebSocket subscription (docs):
```
ws(s)://<host>/ws?x-api-key=<key>&session=*&events=session.status&events=message&…
```
- `session`: a name or `*`. `events`: repeatable, `*` = all except `engine.event`.
- The key goes in the **query parameter** `x-api-key` (lower-case). Since 2026.10.1 the server redacts it from WS connection logs and rejects non-string values.
- Docs suggest pinging every about 10 s (`websocat --ping-interval=10`) to keep the connection alive.
- Timelock and capping changes arrive as **re-issued `WORKING`** events. WhatsApp doesn't always push them, so treat the event as a hint and call `GET …/timelock` or `GET …/capping` for the real value.

---

## 6. Authentication & security model

### 6.1 Server-side keys (what the user's server has configured)

| Env | Effect |
|---|---|
| `WAHA_API_KEY=<plain>` or `sha512:<hex>` | Master key. Clients send the **plain** key in `X-Api-Key`; the hash form only protects the env file. (`WHATSAPP_API_KEY` also works.) |
| `WAHA_API_KEY_PLAIN` | Plain copy needed by some Apps (Chatwoot) |
| `WAHA_NO_API_KEY=True` + empty key | Security off (not recommended) |
| `WAHA_API_KEY_EXCLUDE_PATH` / `WHATSAPP_API_KEY_EXCLUDE_PATH` | Comma-separated regex-ish paths without auth, e.g. `api/files/(.*),ping,health` |
| `WAHA_DASHBOARD_USERNAME/PASSWORD`, `WAHA_DASHBOARD_ENABLED`, `WAHA_DASHBOARD_NO_PASSWORD` | Dashboard login (separate from API keys) |
| `WHATSAPP_SWAGGER_USERNAME/PASSWORD`, `WHATSAPP_SWAGGER_ENABLED`, `WHATSAPP_SWAGGER_NO_PASSWORD` | Swagger basic auth (doesn't protect the API) |

Since **2025.10.3** WAHA auto-generates the API key, dashboard password and Swagger password when they're empty (printed in
logs; `init-waha` writes a `.env`), and rejects weak values (`0000`, `123`, `admin`, `waha`). The quick start prints:
"API key: … Use it in the Dashboard connection flow." That's exactly the value our app's "Add server" flow will ask for.

Unauthorized response: `401 {"message":"Unauthorized","statusCode":401}`.

### 6.2 Key types

| Type | Scope | Created via |
|---|---|---|
| Master (env) | Everything | `WAHA_API_KEY` |
| Admin key | All sessions, full access (`actions` not allowed) | `POST /api/keys {isAdmin:true, session:null}` |
| Session key | One session (`session` field) with optional `actions` | `POST /api/keys {isAdmin:false, session:"x", actions?}` |
| Media key | One session, all actions false, can still download media | `POST /api/keys/media` (idempotent) |
| Control key | One session, `control:true` only (QR / screenshot in a browser) | `POST /api/keys/control` (idempotent) |

### 6.3 Session key scopes

| Scope | Default | Grants |
|---|---|---|
| `read` | true | Messages, contacts, chats, groups, etc. |
| `send` | true | Send messages **and** manage groups, labels, channels, contacts, **profile** |
| `control` | true | start, stop, restart, logout, **authenticate** (QR / pairing) |
| `setting` | true | Update session settings (config) |
| `app` | true | Manage apps |
| `delete` | **false** | Delete the session |

### 6.4 Query-param key

`?x-api-key=` (lower-case) works for cases where headers can't be set (e.g. `<img src>`). Docs: **never put an
admin or full-session key in a URL** (browser history, logs, Referer). Use a media-only session key instead.

### 6.5 Transport

"Do not expose WhatsApp API on public networks." Use the key plus a firewall. HTTPS is "a must-have" in production.
Nginx termination is recommended; built-in HTTPS (`WAHA_HTTPS_*`) is deprecated. Plain HTTP is fine on a local network.

### 6.6 "Passkeys" disambiguation

WAHA has **no passkey or WebAuthn login for the API itself**. "Passkey" in WAHA only refers to WhatsApp asking for a
WebAuthn assertion while a **GOWS session is being paired** ([§3.2](#32-pairing--auth-pairing), [§11.4](#114-passkey-flow-for-a-desktop-app)).

---

## 7. Engines, plans & limits

### 7.1 WAHA Plus vs Core

- **Since 2026.6.1, WAHA Plus is part of WAHA Core.** One free, open-source image (`devlikeapro/waha`). Former Plus
  features (unlimited sessions, multimedia messages, all storages: PostgreSQL / S3 / MongoDB, built-in security,
  "and more") are free. There's no separate Plus image any more, and Patron-portal docker login isn't needed. Supporting
  the project is a perk-less "Community" donation tier.
- Before 2026.6.1: Core was "the basic version that meet almost 80% people's needs", and Plus had "advanced messages,
  security, and reliability features". The docs listed in this slice **do not enumerate** the old Core limits.
  Scattered changelog entries mark individual features as "Available only in Plus" (e.g. session persistence,
  `sendVideo`, profile picture update, Swagger hide, media download control). Security moved to Core in 2025.6.5.
- `environment.tier` (`"CORE"`/`"PLUS"`) still appears in `WAHAEnvironment` and event envelopes.
- **Implication:** don't build tier gating. Gate on **server version** (≥ 2026.6.1 means everything is available) and on
  **engine**. For older servers, handle `4xx` errors gracefully and show the server's message.

### 7.2 Engine support matrix (this slice)

| Feature | WEBJS | WPP | NOWEB | GOWS |
|---|:-:|:-:|:-:|:-:|
| Session CRUD / start / stop / restart / logout / me | ✔ | ✔ | ✔ | ✔ |
| QR (image / base64 / raw) | ✔ | ✔ | ✔ | ✔ |
| Pairing code (`request-code`) | ✔ | ✔ | ✔ | ✔ |
| Passkey pairing | — | — | — | ✔ |
| Screenshot | ✔ | ✔ | ➖ | ➖ |
| Reachout Timelock | ✔ | not listed | ✔ | ✔ (also re-fetched on 463) |
| Message Capping | not stated | not stated | not stated | ✔ (examples) |
| `FAILED` with `data.reason` | undocumented | undocumented | undocumented | ✔ |
| Per-session device name (`config.client`) | ✔ | ✔ (assumed) | ✔ | ✘ env only |
| Engine-specific config block | `webjs.tagsEventsOn` | — | `noweb.markOnline`, `noweb.store` | `gows.storage.*` |
| Profile get / set name / about / picture | ✔ | ✔ | ✔ | ✔ |
| Runs a browser (Chromium/Chrome) | ✔ | ✔ | — | — |

### 7.3 Resource guidance (FAQ)

| Sessions per container | WEBJS | NOWEB | GOWS |
|---|---|---|---|
| 1 | 0.3 CPU / 400 MB | 0.1 CPU / 200 MB | 0.1 CPU / 200 MB |
| 10 | 3 CPU / 2.5 GB | 1 CPU / 2 GB | 0.5 CPU / 1 GB |
| 50 | 15 CPU / 20 GB | 2 CPU / 4 GB | 1.5 CPU / 3 GB |
| 100 | — | 4 CPU / 8 GB | 3–5 CPU / 5 GB |
| 500 | — | — | 5–8 CPU / 25 GB |

Minimum recommended host: 2 CPU / 4 GB, even for one session. Above roughly 50 sessions, use horizontal scaling
(multiple servers or "sharding"). This is why **multi-server support** matters in the desktop app.

### 7.4 Feature detection by server version

| Feature | First version |
|---|---|
| `me.lid` (GOWS, NOWEB) | 2025.8.2 |
| `config.ignore` (status/groups/channels) | 2025.8.3 |
| sha512 API key env | 2025.6.5 |
| Auto-generated secrets / weak password block | 2025.10.3 |
| Per-session API keys | 2026.1.4 |
| Single `session.status` (dedupe fix) | 2026.1.2 |
| Session key `actions` scopes | 2026.4.3 |
| `x-api-key` query param | 2026.4 |
| Plus merged into Core | 2026.6.1 |
| Passkey pairing (GOWS), media/control scoped keys, timelock in events | 2026.7.1 |
| `GET …/timelock`, `GET …/capping`, `me.messageCapping` | 2026.8.1 |

---

## 8. The current built-in Dashboard

### 8.1 What it is

- A web UI served by WAHA at `http://<host>:3000/dashboard`, source on GitHub (**Vue3 + PrimeVue**).
- Separate login: `WAHA_DASHBOARD_USERNAME` / `WAHA_DASHBOARD_PASSWORD` (default `admin`/`admin` or `waha`/`waha`
  historically; now auto-generated). After login, the user "connects" to a server by entering its **API key**
  (the dashboard shows a warning if no key is set; 2025.9.2).
- Can connect **one dashboard to multiple servers**. The docs suggest running a dedicated WAHA just to host it.
  Duplicate sessions across servers are flagged (matched by `session.name + me.id`).

### 8.2 Documented features (docs, blog and changelog)

| Area | Features |
|---|---|
| Sessions | Count and status overview, highlights sessions "that require actions", start new session, view info, generate QR, **QR and pairing-code login flows**, adjust settings, start/stop/restart/logout, **bulk actions**, copy session name, search by name / phone / **metadata**, view and add metadata, `me` shown for STOPPED sessions, webhook custom headers editor, WEBJS E2E / disappearing-message settings |
| Passkey | Passkey pairing UI using the official "WhatsApp Browser Extension" (Chrome/Edge/Brave/Firefox) **with a manual DevTools-console fallback** (2026.7.1) |
| Server | Uptime, restart server, environment variables, **version comparison** against the latest release |
| Event Monitor | `/dashboard/event-monitor`, real-time events with a copy button |
| Chat UI | "Simple Chat UI … so you can see what is possible to implement": chats overview, history, media preview/thumbnails, labels management (2026.10.1), send messages |
| API keys | Create and manage admin / session keys and scopes |
| Apps | Create and manage Apps (Chatwoot, calls, MCP, …), Chatwoot job monitoring |
| i18n | Multiple languages incl. Simplified Chinese |

### 8.3 Gaps (opportunities for the desktop app)

These are inferred from what the docs **do not** describe and from the docs' own framing of the Chat UI as a demo:
- **Not a real messenger.** The Chat UI is explicitly a showcase. There's no unified inbox across sessions or servers, and nothing like WhatsApp Desktop's polish (keyboard navigation, drafts, search, reply/forward ergonomics, and so on).
- **Hosting overhead.** It needs a WAHA server (or a dedicated WAHA just for the dashboard) and a browser tab, plus a separate username/password on top of the API key.
- **No native integration.** No OS notifications, tray badge, auto-start, offline cache or global shortcuts.
- **Health signals.** The docs don't say whether the dashboard shows Reachout Timelock, Message Capping or GOWS failure reasons in a human-friendly way **(unverified)**. There's no anti-blocking coaching (rate hints, cold-contact warnings, profile completeness nudges).
- **Status-driven UX.** The quick start tells users "If instead of the QR you see *Click to reload QR*, stop the session and start it again". A better client would handle QR rotation, expiry and failure automatically.
- **Key hygiene.** Nothing documented about storing keys securely (OS keychain) or helping users rotate and scope keys.

---

## 9. Anti-blocking guidance → UI nudges

| Docs guidance | Concrete UI nudge |
|---|---|
| Only reply; never initiate. Use `wa.me/<number>?text=Hi` links so the user writes first. | When starting a **new chat** with a non-contact or no prior chat: an inline warning card plus a "Copy wa.me link" helper. |
| Don't spam; don't send many messages at once. Send one short message when starting a conversation. | Composer: soft-warn when sending a 2nd/3rd message to a cold chat before any reply. Warn on very long first messages. |
| Process flow: `sendSeen` → `startTyping` → wait (random, proportional to length) → `stopTyping` → `sendText`. | Option "Human-like sending" (on by default): auto-send seen when a chat is opened and show typing while composing. **(The chat slice owns these endpoints.)** |
| Random delays (30–60 s) between messages to different people; never fixed schedules. Send in "packages" with pauses (e.g. at most 4 messages per hour per replying contact, then pause an hour). | If bulk or broadcast features are ever added: enforce random jitter and rate caps by default, with a visible "safety budget". |
| Group contacts by area code (country/region of your number). | Cold-chat warning gets stronger when the number's country code differs from the session's own. |
| Have a profile picture, name and status (About). | **Session health checklist:** call `GET /api/{session}/profile`; if `picture == null` or name/about are empty, show "Complete your profile to reduce spam flags" with an inline editor. |
| Send "seen" confirmations. | Default read-receipt behaviour (see above). |
| Avoid links previously marked as spam, and non-HTTPS links. | Composer warns on `http://` links. |
| 5–10 spam reports means a ban. Engagement builds a "points" reputation. | Educational tooltip in the session health panel. |
| **Reachout Timelock** (463): the session stays WORKING. **Do not restart, logout or re-pair.** Lifts at `timeEnforcementEnds`. Existing chats still work. | Amber banner on the session and in the composer of **new** chats: "New-contact messaging is restricted until <local time> (in 3h 12m)." Disable or confirm-gate new-chat sends. **Hide or confirm-gate Restart and Logout with an explanation.** "Re-check" button → `GET …/timelock`. |
| **Message Capping** (475): `FIRST_WARNING`/`SECOND_WARNING` mean slow down; `CAPPED` means new chats are blocked until `cycleEnd`. Do not restart. | Quota meter `usedQuota / totalQuota` (hidden when `-1`) with colour by status and a cycle-end countdown. Same gating as above. "Re-check" → `GET …/capping`. |
| GOWS `TemporaryBan` / banned codes | Red panel with the reason text for codes 101–106, an expiry countdown (`Expire` is a duration in ns, counted from the event `timestamp`; see engines §2.7), and "Don't re-pair, wait" guidance. |

---

## 10. Gotchas

1. **`GET /api/sessions` hides STOPPED sessions unless you pass `?all=true`.** Always pass it.
2. **`PUT /api/sessions/{s}` replaces the full config and restarts a running session.** Always GET, modify, then PUT the full object, and warn "Saving will restart this session".
3. **The timelock and capping endpoints are not passive reads.** They query WhatsApp and may re-emit `session.status`. Don't poll them aggressively; use them on demand or on a slow timer.
4. **Docs vs spec mismatches** ([§3.6](#36-discrepancies-between-docs-and-spec-trust-the-spec)): QR is GET; update is PUT; per-session logout is `/{session}/logout`; deprecated `/api/sessions/logout` **deletes**.
5. **The engine is server-wide.** You can't pick one per session. GOWS ignores per-session device names (env only).
6. **Pairing code plus a custom device name "likely fails".** Always offer QR as the fallback (docs insist).
7. **QR expiry:** the first QR lasts 60 s, then each new one 20 s, up to 6 codes. After that the session goes `FAILED` and needs a restart. Every rotation re-emits `SCAN_QR_CODE`, and you must re-fetch the QR. (NOWEB marks FAILED if the QR isn't scanned in time.)
8. **Passkeys can't be signed by the app's backend.** WebAuthn assertions must be produced on the `https://web.whatsapp.com` origin. GOWS only.
9. **`GET /me` returns `null`** for stopped or unauthenticated sessions, yet the changelog says `me` is shown for STOPPED sessions in session info. Read `me` from `SessionInfo` and tolerate `null` everywhere.
10. **Three different time units:** timelock and capping use **unix seconds**; event `timestamp` and `statuses[].timestamp` use **milliseconds**; GOWS ban `Expire` is a **duration** in **nanoseconds**, counted from the event `timestamp` (engines §2.7). `timestamps.activity` has no documented unit.
11. **Enums are open sets** (`enforcementType`, `cappingStatus`, and in practice `status`). Deserialize with an `Unknown(String)` fallback.
12. **Duplicate `session.status` events** on servers older than 2026.1.2. Handlers must be idempotent; use the event `id` (ULID) and timestamps.
13. **WebSocket `events=*` excludes `engine.event`.** You must also miss nothing on reconnect: after any WS reconnect, resync with `GET /api/sessions?all=true`.
14. **No "who am I / what can this key do" endpoint.** Docs don't say what a session-scoped key sees on `GET /api/sessions` or `GET /api/keys` (probably filtered or 401/403) **(unverified)**. Detect capability by trying calls and handling 401/403 gracefully.
15. **`GET /api/keys` returns plaintext keys.** Any UI that lists keys exposes secrets. Mask them by default and reveal on click.
16. **Scoped media/control keys are idempotent per session.** "Rotating" means deleting `key_id_media_<session>` and re-minting. They return `422` if the session doesn't exist.
17. **`x-api-key` in URLs leaks** (history, logs, Referer). Never use an admin key in a URL.
18. **API keys and apps are stored per engine namespace.** Switching `WHATSAPP_DEFAULT_ENGINE` on the server makes keys and sessions "disappear" unless `WAHA_NAMESPACE=all`.
19. **Global (env) webhooks don't show in `session.config.webhooks`.** The UI should label them "session webhooks" only.
20. **The session name charset is restricted** (2025.8.1, #1163) but not documented. Validate conservatively (`[A-Za-z0-9_-]`, **(unverified)**) and show the server's 4xx message.
21. **Logout restarts a running session** into QR mode, so it isn't "turn off". Users wanting to pause should use Stop.
22. **Delete is irreversible** (config and auth). Logout keeps the config.
23. **Screenshot is WEBJS/WPP only.** The MIME type differs between docs (png) and spec (jpeg).
24. **Swagger `/-json` may be disabled or behind basic auth**, so OpenAPI-based feature detection needs a version-based fallback.
25. **CORS isn't documented.** If the desktop UI is a webview, make all HTTP and WS calls from the native (Rust) side so CORS doesn't matter and keys never touch the DOM.
26. **The `GET /api/sessions` oauth2 security entry is a spec artifact** (no such scheme). Ignore it in code generation.
27. **Unclear:** capping engine support; whether `PASSKEY_*` can occur with pairing-code auth as well as QR (docs say "on top of the QR code or the pairing code", so assume yes); the meaning of the `presence` object on `SessionInfo`; the response body of `DELETE /api/keys/{id}`.

---

## 11. UI/UX recommendations for the desktop app

### 11.1 Information architecture

```
┌ Servers rail ┐┌ Sessions / Inbox list ───────────┐┌ Main pane ──────────────────────────────┐
│ ● prod (GOWS)││ [All servers ▾] [Needs action 2] ││ Chat view  |  Session detail  |  …       │
│ ● eu-2 (NOWEB)││ ▣ sales-1  ● WORKING  ⚠ capped   ││                                          │
│ + Add server ││ ▣ support  ◐ SCAN_QR_CODE        ││                                          │
└──────────────┘└──────────────────────────────────┘└──────────────────────────────────────────┘
```
- **Servers rail:** each server shows a health dot (ping, WS connected), engine badge, version, and tier only if the server is older than 2026.6.1.
- **Session list:** colour and avatar per session (also used to tag chats in the unified inbox), status chip, `me.pushName` and phone number, plus warning badges (timelock, capping, failed reason). Filters: server, status, "Needs action" (`SCAN_QR_CODE`, `PASSKEY_*`, `FAILED`), metadata search (`key:value`).
- **Global tray/menu-bar badge:** count of sessions needing action plus unread count. OS notification when a session goes `FAILED`, needs a QR, or gets timelocked or capped.

### 11.2 Add server flow (P0)

1. URL input. Normalize the scheme and warn if it's `http://` and not localhost or LAN.
2. `GET /ping` (no auth) confirms reachability.
3. API key field (paste; hint: "from your `.env` `WAHA_API_KEY` or the server logs"), then `GET /api/server/version` with `X-Api-Key`. `401` means wrong key. Otherwise show version, engine and worker.
4. Probe: `GET /api/sessions?all=true` (works means admin or master key). On failure, treat it as a possible session-scoped key and ask which session.
5. Store the key in the **OS keychain**, never in plain config. Open one WS per server.

### 11.3 Session lifecycle UI (P0)

- **Create wizard:** name (optional, auto-generate checkbox, conservative validation), "Start now" toggle, device name and browser dropdown (only real browsers, plus `Desktop` on GOWS; on GOWS show "set via server env" read-only), metadata key/value editor, ignore toggles (status/groups/channels/broadcast with clear tooltips), proxy (server without scheme, user, pass), engine-specific advanced section shown only for the server's engine (NOWEB store enabled + fullSync + markOnline, which the chat client needs; GOWS storage toggles with the documented consequences; WEBJS tagsEventsOn with a stability warning), debug toggle. The webhooks editor is owned by the webhooks slice.
- **Pairing panel** (opens automatically on `SCAN_QR_CODE`):
  - Tab **QR**: fetch `?format=raw` and render locally; countdown ring (60 s, then 20 s), "QR n / 6" counter, auto-refresh on each `SCAN_QR_CODE` event (and on a timer as a fallback). On `FAILED`, one-click "Restart & get new QR".
  - Tab **Phone number**: country picker plus number (digits only, international, no `+`), then `request-code`; show `ABCD-ABCD` large with copy and the steps (WhatsApp → Linked devices → Link with phone number). Warn if `config.client.deviceName` is set. Keep a "Use QR instead" link.
  - **Passkey step** (GOWS): see [§11.4](#114-passkey-flow-for-a-desktop-app). **Confirmation step:** show `code`, "Matches my phone" → `POST …/passkey/confirm`.
- **Actions bar** with distinct semantics and confirmations:
  - Start / Stop (safe, "keeps login").
  - Restart.
  - Logout (destructive: "unlinks this device from the phone; you will need to scan again", optional "also purge app data" checkbox).
  - Delete (type the session name to confirm).
  - **Bulk select** for start, stop and restart.
- **Health-aware guards:** while timelocked or capped, Restart and Logout show a modal explaining that they don't help. On GOWS `TemporaryBan`, hide "re-pair" and show a countdown.
- **Detail view:** me (id, lid, jid, pushName, avatar from profile), engine, worker, status timeline (from `statuses[]` plus locally recorded transitions), last activity, config (JSON view with "copy as curl"), apps (`?expand=apps`), screenshot button (WEBJS/WPP only) using `Accept: application/json`.

### 11.4 Passkey flow for a desktop app

WebAuthn must run on the `web.whatsapp.com` origin. Options, in order of preference:
1. **Loopback plus the official extension.** The app starts a short-lived `127.0.0.1:<random>` HTTP server and opens the user's default browser to a local page. The page detects the "WhatsApp Browser Extension" (Chrome ID `ghpdcgnjffaaekflfpcgkgpbafmjldcp`; Firefox via the `window.postMessage` bridge, see the passkey blog), sends `waha-passkey-sign` with the challenge, receives `credential.toJSON()`, and POSTs it back to the loopback server. The app then calls `POST /api/{s}/auth/passkey`. Use a generous timeout (minutes) because the user has to act. The key never reaches the browser. This relies on the extension accepting messages from any page via `externally_connectable` (the blog says it does).
2. **Manual fallback (always available).** Show a copyable DevTools snippet. The user pastes it into the console on web.whatsapp.com; it renders a button (a user gesture is required), runs `navigator.credentials.get({publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(challenge)})` and copies `credential.toJSON()` to the clipboard. The user pastes it into an app textarea. (The dashboard ships the same fallback. The snippet is not published in the docs, so we write our own.)
3. Embedded webview pointing at web.whatsapp.com and calling WebAuthn: **not recommended / unverified**. Platform webviews (WKWebView, WebView2, WebKitGTK) have uneven or entitlement-gated WebAuthn support.

### 11.5 Health and anti-ban panel (P0 for banners, P1 for the coaching layer)

See [§9](#9-anti-blocking-guidance--ui-nudges). Data sources: `me.reachoutTimelock` and `me.messageCapping` from `SessionInfo` (initial load), `session.status` WORKING re-issues (live), and on-demand refresh buttons. Show times in local time with relative countdowns.

### 11.6 Profile editor (P1)

Per session: avatar (drag-drop → base64 `BinaryFile`, or URL), name, about, delete avatar, and a completeness checklist tied to the anti-ban nudges. Requires the `send` scope on session keys.

### 11.7 API key manager (P1)

Table: id, masked key (reveal + copy), type (Admin / Session / Media / Control), session, active toggle, scope chips. Create dialog: Admin vs Session; for Session, scope checkboxes pre-filled with the defaults (read/send/control/setting/app on, delete off) plus presets ("Read-only", "Send-only bot", "Media only"). Buttons "Mint media key" and "Mint control key" per session. Warnings: listing exposes plaintext keys; never put admin keys in URLs.

### 11.8 Rust implementation notes (for the plan)

- HTTP: `reqwest` (rustls) with a per-server client that adds a default `X-Api-Key` header. WS: `tokio-tungstenite` with the key in the query, ping every 10 s, exponential reconnect, and a full resync after reconnect.
- Models: `serde` with `#[serde(other)]` / `Unknown` variants for status, cappingStatus and enforcementType; `Option<…>` for all nullable fields; `serde_json::Value` for `presence`, `App.config` and GOWS `reason` raw fields.
- QR: generate from `format=raw` with the `qrcode` crate.
- Secrets: `keyring` crate (macOS Keychain, Windows Credential Manager, Secret Service).
- Passkey loopback: a tiny `axum`/`hyper` server bound to 127.0.0.1 with a one-time token; open the browser with the `open`/`webbrowser` crate.
- Feature flags per server: from `/api/server/version` (`version`, `engine`) plus the optional `/-json` path probe.
- Desktop notifications and tray: e.g. Tauri plugins (if Tauri is chosen) or `notify-rust` / `tray-icon` for a native GUI.

---

## 12. Prioritized feature list (this slice)

| Priority | Feature |
|---|---|
| **P0** | Multi-server connection (URL + key, ping/version probe, keychain storage, per-server WS) |
| **P0** | Session list across servers with live status (WS `session.status`, `?all=true` resync), "needs action" filter, tray badge and notifications |
| **P0** | Create / start / stop / restart / logout / delete with correct semantics and confirmations, plus bulk start/stop/restart |
| **P0** | Pairing: local-rendered QR with rotation and expiry handling; phone-number pairing code |
| **P0** | Session detail: me, engine, config view/edit (GET→PUT full, restart warning), metadata |
| **P0** | Health banners: Reachout Timelock, Message Capping, GOWS FAILED reasons, with restart/logout guards |
| **P1** | Passkey pairing (loopback + extension, DevTools fallback) and confirmation-code step |
| **P1** | Profile editor (name, about, avatar) with completeness nudge |
| **P1** | API key manager (admin/session keys, scopes, media/control keys) |
| **P1** | Anti-ban coaching in the composer (cold-contact warnings, wa.me helper, http link warning, human-like typing/seen) |
| **P1** | Server info panel (version, engine, uptime, health, restart server) and a version "update available" hint |
| **P2** | Screenshot viewer (WEBJS/WPP), engine.event debug stream, metadata-based grouping/tagging, session config import/export, deprecated-API compatibility for very old servers |

---

## 13. Open questions

1. What exactly does a session-scoped (or scope-limited) key get from `GET /api/sessions`, `GET /api/server/version` and `/ws`? Is the result filtered, or 401/403?
2. Is `engine` returned in the list response, or only on `GET /api/sessions/{name}` (changelog 2024.9)?
3. What are the allowed session-name characters (#1163)?
4. Which engines support `GET …/capping`, and is WPP covered by the timelock?
5. Is `request-code` response really `{code}` with status 201 (docs) even though the spec declares no schema?
6. What are the unit and meaning of `timestamps.activity`, and what's inside `presence` on `SessionInfo`?
7. Can the WebSocket accept `X-Api-Key` as a header (a native client could use it), or only the query param (documented)?
8. Does the "WhatsApp Browser Extension" accept `chrome.runtime.sendMessage` from `http://127.0.0.1` pages? Its `externally_connectable` match list isn't documented beyond "any page".
9. How does the dashboard's "version comparison" find the latest version (GitHub releases? Docker Hub?) That's needed if we copy the feature.
