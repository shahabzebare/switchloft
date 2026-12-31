# WAHA research: receiving messages, chats, events, presence, calls

Slice: `receiving-chats-events`. Target server: WAHA **2026.10.1** (OpenAPI `info.version`).

**Checked against WAHA 2026.11.1** on 2026-12-16: the OpenAPI document and the changelog. New for this slice, and nothing was removed:
- `isGroupStatus` on `WAMessage` and `WAMessageEditedBody`: a status posted to a group. It arrives as a `message` event of that group, but isn't a regular group message.
- `_data` on `message.reaction` (§4.4).

**Checked against WAHA 2026.12.1** on 2026-12-30: the OpenAPI document and the changelog. The document only adds a `WebhookEvent` enum of event names. The changelog has more that the document doesn't declare yet, so don't rely on it until it does:
- `addressing=lid|pn` on `GET /api/{session}/chats` and `/chats/overview` (GOWS, NOWEB). **`lid` becomes the default in 2027.6**; set `addressing=pn` to keep `@c.us` ids. See #245.
- `mentions: ["all"]` marks an `@all` mention in a group.
- GOWS: archive and unarchive a chat, receiving scheduled messages; GOWS and NOWEB: poll messages v1 to v6; WEBJS and NOWEB: a `message.reaction` sent through the API has `source: api`.

Sources read in full:

- `docs/how-to/receive-messages`
- `docs/how-to/events`
- `docs/how-to/chats`
- `docs/how-to/presence`
- `docs/how-to/calls`

Also used:

- the OpenAPI spec, including its top-level `webhooks` section, which defines 31 event payload schemas;
- targeted lookups in `engines/webjs`, `how-to/config`, `how-to/security`, `how-to/engines`, `how-to/event-message`, `engines/noweb`, `engines/gows`, `how-to/waha-plus` and the changelog, where they change how this slice behaves.

Engine columns in this document are always written in the order **W = WEBJS, P = WPP, N = NOWEB, G = GOWS**. Some upstream tables use a different column order, and every row here has been converted to this order.

---

## 0. TL;DR for the desktop app

1. **Use the WebSocket `/ws`, not webhooks, as the desktop app's real-time channel.** WAHA POSTs webhooks to a URL, so the WAHA server would have to reach the user's PC, and a desktop behind NAT cannot accept them. One WS connection per WAHA server with `session=*` covers every session on that server.
2. **`/ws` has no replay, resume or cursor.** Any reconnect must be followed by a REST backfill:
   - `GET /api/{session}/chats/overview`
   - `GET /api/{session}/chats/{chatId}/messages?filter.timestamp.gte=…`
3. **Treat WAHA as a delta feed into a local store such as SQLite.** Messages should be keyed by `(server, session, chatId, messageId)`, plus an index on the **bare** WhatsApp message id. Edits, revokes and reactions refer to messages by the bare id.
4. **Subscribe to `message.any`, not `message` plus `message.any`.** `message.any` includes your own messages from the phone, other linked devices and the API (`source: app|api`). Deduplicate by message `id` and by envelope `id` (`evt_…` ULID).
5. **Download media immediately and cache it locally.** Local-storage files expire after `WHATSAPP_FILES_LIFETIME`, which defaults to 180 s. `media.url` may point at `localhost:3000`, so rewrite its host to the server base URL the user configured. If `hasMedia: true` and `media.url: null`, call `GET …/messages/{id}?downloadMedia=true`.
6. **Avoid polling.** Every request that reaches WhatsApp marks the account *online* for 90 s, and while it is online the user's phone stops getting push notifications.
7. **The engine decides what works.** On WEBJS, `message.ack` and `presence.update` need `config.webjs.tagsEventsOn=true`, which is off by default. On NOWEB, chats and messages APIs need `config.noweb.store.enabled=true`. GOWS has no archive API. Only WEBJS emits `chat.archive`.
8. **There is no Plus-only feature in this slice on current servers.** Plus was merged into Core in **2026.6.1**. On older servers, multimedia and multiple sessions were Plus-only, so detect the server version and degrade.

---

## 1. Delivery channels

### 1.1 WebSocket `/ws` (recommended for the desktop app)

The `/ws` endpoint is not part of the OpenAPI paths. It is documented only in `how-to/events`.

```
ws(s)://HOST:PORT/ws?x-api-key=KEY&session=*&events=session.status&events=message.any&...
```

| Query param | Meaning |
|---|---|
| `session` | Session name, or `*` for all sessions. |
| `events` | Repeatable. Use `*` for all events. **`events=*` does NOT include `engine.event`**: add `&events=engine.event` explicitly if you want it. |
| `x-api-key` | API key. It must be lowercase `x-api-key` when passed in the query string. |

Notes:

- **Auth.** The only documented method is the `x-api-key` query param. Sending an `X-Api-Key` header on the upgrade request is **not documented**, so test it before relying on it. Rust `tokio-tungstenite` can set headers, while browsers cannot.
  - Changelog 2026.10.1: "Redact x-api-key from websocket connection logs". Older servers will log the key in plain text.
  - Changelog 2026.2.2: "harden auth middleware, WebSocket guard".
- **Scoped keys.** The docs say nothing about whether a session-scoped key works with `session=*`. Assume that an admin key, or a key scoped to one session together with `session=<that one>`, is needed, and verify.
- **Keepalive.** The docs suggest `websocat -v --ping-interval=10`, so the client should send WS pings every 10 s. No server heartbeat is documented.
- **Delivery guarantees.** None are documented: no replay, no acknowledgements and no backpressure. On close, reconnect with backoff and then run a REST backfill (§7.3).
- **Frames.** Each frame is one JSON event using the same envelope as webhooks (§2).
- **Multiple sessions.** One socket with `session=*` receives events from every session on that server. The `session` field in the envelope routes each event.
- Since 2024.11.5 (changelog), "Websockets supports all events now". The same release added the Dashboard Event Monitor and `engine.event`.
- The WAHA Dashboard's own Chat UI uses the Chats API plus WebSockets. Its source (Vue3 + PrimeVue) is referenced from `how-to/dashboard` as a reference implementation.

### 1.2 Webhooks (configure them, don't consume them)

**Per-session webhooks** live in `config.webhooks[]` and are set with `POST /api/sessions` or `PUT /api/sessions/{session}`. Schema `WebhookConfig`:

| Field | Type | Notes |
|---|---|---|
| `url`* | string | Endpoint WAHA POSTs to. |
| `events`* | string[] | Event names. `*` means all (not recommended for production). |
| `hmac.key` | string | Enables HMAC signing. |
| `retries.policy` | `constant` \| `linear` \| `exponential` | `constant` gives 2,2,2,2. `linear` gives 2,4,6,8. `exponential` gives 2, 4.1, 8.4, 16.3 (20 % jitter). |
| `retries.delaySeconds` | number | Example: 2. |
| `retries.attempts` | number | Example: 15. |
| `customHeaders[]` | `{name, value}` | Extra headers sent with every webhook. |

**Global webhooks** are set with environment variables and apply to all sessions:

- `WHATSAPP_HOOK_URL`
- `WHATSAPP_HOOK_EVENTS`: comma list, or `*`
- `WHATSAPP_HOOK_HMAC_KEY`
- `WHATSAPP_HOOK_RETRIES_POLICY`
- `WHATSAPP_HOOK_RETRIES_DELAY_SECONDS`
- `WHATSAPP_HOOK_RETRIES_ATTEMPTS`
- `WHATSAPP_HOOK_CUSTOM_HEADERS=Name:Value;Name2:Value2`

⚠️ Global webhooks **do not appear** in `session.config` from `GET /api/sessions`, so the app cannot discover them through the API.

**Headers WAHA sends with each webhook:**

- `X-Webhook-Request-Id`: unique per webhook request.
- `X-Webhook-Timestamp`: Unix time in **ms**.
- With HMAC enabled, also:
  - `X-Webhook-Hmac`: HMAC of the **raw body**.
  - `X-Webhook-Hmac-Algorithm: sha512`.

**HMAC algorithm:** lowercase hex of `HMAC-SHA512(key, rawBody)`. I checked this against the documented example and it matches:

- body `{"event":"message","session":"default","engine":"WEBJS"}`
- key `my-secret-key`
- expected `208f8a55…153fa89`

**Session `ignore` config** (`config.ignore`): `status`, `groups`, `channels` and `broadcast` booleans suppress the events of those chat types. The app should show these settings, because they explain events that seem to be missing.

**Changelog notes:**

- Webhook payloads have carried `worker.id` since 2026.1.4 (`environment.worker`).
- Webhooks ignore SSL errors since 2025.12.2.
- In WAHA Core, webhooks gained retries, HMAC and custom headers in 2024.11.5.

**Desktop app use of webhooks:** an editor in session settings for CRUD of `config.webhooks` (url, events multi-select, HMAC key, retry policy, custom headers). Optional P2 extras: a "test endpoint" button and an HMAC verifier.

---

## 2. Event envelope (identical for webhooks and WebSocket)

```jsonc
{
  "id": "evt_01aaaaaaaaaaaaaaaaaaaaaaaa", // lower-case ULID, unique per event -> dedupe key
  "timestamp": 1741249702485,            // ms
  "event": "message",                    // event name
  "session": "default",
  "metadata": { "user.id": "123" },      // config.metadata of the session, echoed back
  "me": {                                 // MeInfo, present if authenticated & WORKING
    "id": "71111111111@c.us", "lid": "123@lid", "jid": "123:12@s.whatsapp.net",
    "pushName": "~",
    "reachoutTimelock": null | {...},     // see session.status
    "messageCapping": null | {...}
  },
  "payload": { /* event-specific */ },
  "engine": "WEBJS" | "WPP" | "NOWEB" | "GOWS",
  "environment": { "version": "2026.10.1", "engine": "GOWS", "tier": "CORE", "browser": "...", "platform": "linux/x86", "worker": {...} }
}
```

How the app should use the envelope:

- Use `engine` to pick per-engine behaviour at runtime, so the app doesn't need a separate session lookup.
- Use `me.id` to label which account an event belongs to in the unified inbox.
- `metadata` is useful for tagging a session with a desktop-app-side id, for example `{"waha-desktop.color":"#…"}`.

---

## 3. Event catalogue

The OpenAPI event enum has 32 names. 31 of them have payload schemas under `webhooks`; `message.waiting` is the one without a schema.

| Event | W | P | N | G | Payload schema | What the UI does | Prio |
|---|---|---|---|---|---|---|---|
| `session.status` | ✔ | ✔ | ✔ | ✔ | `WASessionStatusBody` | Session badge/state machine, QR or passkey flow, restriction banners | P0 |
| `message` | ✔ | ✔ | ✔ | ✔ | `WAMessage` | Incoming message. A subset of `message.any`; subscribe to only one of the two | P0 |
| `message.any` | ✔ | ✔ | ✔ | ✔ | `WAMessage` | **All** message creations incl. own (`source: app\|api`). Primary feed | P0 |
| `message.ack` | ✔¹ | ✔ | ✔ | ✔ | `WAMessageAckBody` | Ticks (sent/delivered/read/played), direct chats | P0 |
| `message.ack.group` | ? | ? | ? | ? | `WAMessageAckBody` | Per-participant group read receipts. Added 2025.12.2; engine support not listed in feature tables | P1 |
| `message.reaction` | ✔ | ✔ | ✔ | ✔ | `WAMessageReaction` | Reaction chips on a message (empty `text` = removed) | P0 |
| `message.edited` | ✔ | ✔ | ✔ | ✔ | `WAMessageEditedBody` | Replace body, show "edited" | P0 |
| `message.revoked` | ✔ | ✔ | ✔ | ✔ | `WAMessageRevokedBody` | "This message was deleted" tombstone | P0 |
| `message.waiting` | ✔ | – | – | – | (none) | "Waiting for this message…" placeholder | P2 |
| `chat.archive` | ✔ | – | – | – | `ChatArchiveEvent` | Move chat to/from Archived | P1 |
| `presence.update` | ✔¹ | ✔ | ✔ | ✔ | `WAHAChatPresences` | Typing/recording/online/last seen in chat header and list | P1 |
| `group.v2.join` | ✔ | ✔ | ✔ | ✔ | `GroupV2JoinEvent` | Add group to chat list | P1 |
| `group.v2.leave` | ✔ | ✔ | ✔ | ✔ | `GroupV2LeaveEvent` | Mark group read-only / "you left" | P1 |
| `group.v2.update` | ✔ | ✔ | ✔ | ✔ | `GroupV2UpdateEvent` | Update subject/description/settings | P1 |
| `group.v2.participants` | ✔ | ✔ | ✔ | ✔ | `GroupV2ParticipantsEvent` | Update member list; system line in chat | P1 |
| `group.v2.participants.join-request` | ✔² | ✔² | ✔ | ✔ | `GroupV2ParticipantsJoinRequestEvent` | Admin badge "N pending requests" | P2 |
| `group.v2.participants.tag` | ✔ | – | ✔ | ✔ | `GroupV2ParticipantsTagEvent` | Member tag next to sender name | P2 |
| `poll.vote` | ✔ | ✔ | ✔ | ✔ | `PollVotePayload` | Live poll results | P2 |
| `poll.vote.failed` | ✔ | – | ✔ | ✔ | `PollVotePayload` | Vote couldn't be decrypted | P2 |
| `event.response` | – | – | – | ✔ | `EventResponsePayload` | RSVP counts on event messages | P2 |
| `event.response.failed` | – | – | – | ✔ | `EventResponsePayload` (`eventResponse: null`) | Decryption failed → resend | P2 |
| `label.upsert` | – | – | ✔ | ✔ | `Label` | Label list | P2 |
| `label.deleted` | – | – | ✔ | ✔ | `Label` | Label list | P2 |
| `label.chat.added` | – | ✔ | ✔ | ✔ | `LabelChatAssociation` | Label chips on chat rows | P2 |
| `label.chat.deleted` | – | ✔ | ✔ | ✔ | `LabelChatAssociation` | Label chips on chat rows | P2 |
| `call.received` | ✔ | ✔ | ✔ | ✔ | `CallData` | Incoming call toast with **Reject** | P1 |
| `call.accepted` | – | – | ✔ | ✔ | `CallData` | Dismiss toast ("answered on another device") | P1 |
| `call.rejected` | ✔³ | – | ✔ | ✔ | `CallData` | Dismiss toast, "missed/declined call" line | P1 |
| `engine.event` | ✔ | ✔ | ✔ | ✔ | `EnginePayload {event, data}` | Debug only (Event Monitor). Not included in `events=*` | P2 |
| `group.join` (deprecated) | ✔ | – | ✔ | – | object | Ignore; use `group.v2.join` | – |
| `group.leave` (deprecated) | ✔ | – | – | – | object | Ignore; use `group.v2.leave` | – |
| `state.change` (deprecated) | ✔ | ✔ | ✔ | ✔ | object | Ignore; use `session.status` | – |

Footnotes:

1. WEBJS emits `message.ack` and `presence.update` only when `config.webjs.tagsEventsOn=true`. The OpenAPI `WebjsConfig` says the setting is "required for presence.update and message.ack". The WEBJS engine page mentions only `message.ack`. It is off by default and comes with a warning about performance and stability. Changelog 2026.9.1 fixed "WEBJS - presence.update events were missing on current WhatsApp Web".
2. WEBJS and WPP emit only `action: created`. Use NOWEB or GOWS to see `rejected` and `revoked`.
3. On WEBJS, `call.rejected` fires only when the call was rejected via the API.

---

## 4. Payload shapes the UI needs

### 4.1 `session.status`: `WASessionStatusBody`

```jsonc
{
  "name": "default",
  "status": "STOPPED|STARTING|SCAN_QR_CODE|PASSKEY_REQUIRED|PASSKEY_CONFIRMATION_REQUIRED|WORKING|FAILED",
  "statuses": [{ "status": "STARTING", "timestamp": 1700000002000 }, ...], // last 3, ms
  "data": null | {...}
}
```

| Status | Meaning | `data` | UI |
|---|---|---|---|
| `STOPPED` | Session not running | null | Grey dot, Start button |
| `STARTING` | Booting | null | Spinner |
| `SCAN_QR_CODE` | Needs QR scan or pairing code. **Re-emitted every time the QR rotates.** | null | Refetch `GET /api/{session}/auth/qr` on each event; show the pairing-code option |
| `PASSKEY_REQUIRED` | WebAuthn challenge | WebAuthn request options (`challenge`, `rpId: web.whatsapp.com`, `allowCredentials`, `timeout`, `userVerification`) | Passkey flow (see pairing slice) |
| `PASSKEY_CONFIRMATION_REQUIRED` | Compare code with phone | `{code}` | Show code big |
| `WORKING` | Ready | `null`, or `{reachoutTimelock}` or `{messageCapping}` | Green dot; restriction banners (below) |
| `FAILED` | Auth lost / device unlinked / error | GOWS: `data.reason` (see GOWS docs) | Red dot; suggest *Restart*, then *Logout and re-pair* |

`WORKING.data.reachoutTimelock` has these fields:

- `enforcementType`: an open enum, e.g. `RESTRICT_ALL_COMPANIONS`, `DEFAULT` or `BIZ_*`.
- `isActive`
- `timeEnforcementEnds`: Unix **seconds**.

While the lock is active, sends to **new** contacts fail with "server returned error 463". **Do NOT restart, logout or re-pair**, because none of them lifts the lock. WAHA re-emits `WORKING` with `isActive: false` when it lifts. Supported on GOWS, NOWEB and WEBJS.

`WORKING.data.messageCapping` has these fields:

- `cappingStatus`: `NONE`, `FIRST_WARNING`, `SECOND_WARNING` or `CAPPED`. This is an open set.
- `totalQuota`: −1 means no cap.
- `usedQuota`
- `cycleStart`, `cycleEnd`: Unix seconds.
- `mvStatus`, `oteStatus`

Once `CAPPED`, sends to new contacts fail with error 475 until `cycleEnd`. Again, don't restart. The same objects also appear in `me` on every event. The REST equivalents are `GET /api/sessions/{session}/timelock` and `GET /api/sessions/{session}/capping`, which belong to the sessions slice.

**UI:**

- Show a yellow banner on the session ("New-contact messaging restricted until 14:05", or a quota bar "640/1000 new chats this cycle").
- **Never** treat `WORKING → WORKING` as a reconnect.

### 4.2 `message` / `message.any`: `WAMessage`

```jsonc
{
  "id": "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA",  // {fromMe}_{chatId}_{msgId}[_{participant}]
  "timestamp": 1666943582,          // Unix SECONDS
  "from": "11111111111@c.us",       // chat id (or me, if sent by me)
  "fromMe": false,
  "source": "app" | "api",          // events only, only meaningful for fromMe:true
  "to": "11111111111@c.us",
  "participant": "…@c.us|@lid",     // groups: sender
  "author": "…",                    // groups: sender (alt field)
  "body": "Hi there!",              // text or media caption
  "hasMedia": true,
  "media": { "url": "http://HOST/api/files/<file>.jpg" | null,   // docs show /api/files/{fullMessageId}.{ext}; treat path as opaque

             "mimetype": "image/jpeg", "filename": "doc.pdf" | null,
             "s3": { "Bucket": "...", "Key": "..." },   // only with S3 storage
             "error": null | {...} },                    // download error
  "mediaUrl": "...",                // DEPRECATED, use media.url
  "ack": -1|0|1|2|3|4, "ackName": "ERROR|PENDING|SERVER|DEVICE|READ|PLAYED",
  "location": { "latitude": "...", "longitude": "...", "live": false, "name", "address", "url", "description", "thumbnail" },
  "vCards": ["BEGIN:VCARD..."],
  "replyTo": { "id": "AAAA…" /*may be absent*/, "participant": "…" /*may be absent*/,
               "body": "Check this out!", "hasMedia": true, "media": {…}|null, "_data": {} } | null,
  "_data": { /* raw engine data – unstable, engine-specific */ }
}
```

What each field means for the client:

- **Message type.** There is no normalized `type` field. Infer the type from `hasMedia` plus `media.mimetype` (image, video, audio/ogg for voice, application/*), from `location`, and from `vCards`. Use `_data` only as an engine-specific fallback, for example for stickers, polls or events.
- **`replyTo.id` is the bare id** (`AAAA…`), not the full serialized id. Use it to jump to the quoted message.
- **`source`** lets the client match its own optimistic sends. A `message.any` with `fromMe: true, source: "api"` is the echo of an API send. `source: "app"` is a message sent from the phone or another device.
- **The `message` example** in the receive-messages doc shows `fromMe: true` even though the docs describe the event as "Incoming message". Its exact semantics are unclear, so subscribe to `message.any` and filter on `fromMe` yourself.

### 4.3 `message.ack` / `message.ack.group`: `WAMessageAckBody`

```jsonc
{ "id": "true_11111111111@c.us_4CC5…", "from": "11111111111@c.us", "to": "…", "participant": null,
  "fromMe": true, "ack": 3, "ackName": "READ", "_data": {} }
```

Group form: `id` = `true_…@g.us_4CC5…_9999@lid`, `from` = the group, `participant` = the reader.

The doc section headed `message.ack.group` shows `"event": "message.ack"` in its example. The OpenAPI defines a separate `message.ack.group` webhook, which arrived in changelog 2025.12.2. **Subscribe to both.**

**Client rule:** ack levels only go up (`max(old, new)`), except that `ERROR` (−1) should be shown as failed. Acks can arrive before the message itself is in the store, so buffer them.

### 4.4 `message.reaction`: `WAMessageReaction`

```jsonc
{ "id": "false_79111111@c.us_1111…", "from": "79111111@c.us", "fromMe": false, "participant": "79111111@c.us",
  "to": "…", "timestamp": 1710481111.853,  // float seconds!
  "reaction": { "text": "🙏", "messageId": "true_79111111@c.us_1111…" } }
```

- `reaction.text === ""` means the reaction was removed.
- Store one reaction per `(messageId, reactor)`, where the reactor is `participant ?? from`.
- NOWEB used to deliver reactions inside `message`/`message.any`. They now arrive only in `message.reaction`.

### 4.5 `message.edited`: `WAMessageEditedBody`

This has all the `WAMessage` fields plus `editedMessageId` (the bare id) and the new `body`. ⚠️ `payload.id` is the id of the **edit action** (`false_{chatId}_{editActionId}[_{participant}]`), **not** the edited message. It can coincide with the edited message's id on WEBJS. Look the message up by `chatId` plus `editedMessageId`.

### 4.6 `message.revoked`: `WAMessageRevokedBody`

```jsonc
{ "after": { "id": "false_1231243123@c.us_BBBB…[_participant]", ... }, "revokedMessageId": "AAAA…", "before": null, "_data": {} }
```

- `after.id` is the revoke-action id, not the original id.
- `revokedMessageId` is the bare id of the revoked message.
- `before` is null in most cases.
- The older doc example in `receive-messages` shows `before`/`after` with bodies and no `revokedMessageId`. Rely on `revokedMessageId` and fall back to `after.id` parsing.

### 4.7 `chat.archive` (WEBJS only)

```jsonc
{ "id": "123123123@c.us", "timestamp": 1667561485, "archived": true }
```

### 4.8 `presence.update`: `WAHAChatPresences`

```jsonc
{ "id": "111111111111111111@g.us",     // chat (direct or group)
  "presences": [ { "participant": "11111111111@c.us", "lastKnownPresence": "typing", "lastSeen": null } ] }
```

- `lastKnownPresence` is one of `online`, `offline`, `typing`, `recording`, `paused`.
- `lastSeen` is in Unix seconds, or null.
- A direct chat has a single participant.

### 4.9 Calls: `CallData`

```jsonc
{ "id": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "from": "22222222222@c.us", "timestamp": 1721374000,
  "isVideo": false, "isGroup": false, "_data": {} }
```

`from` is optional in the schema.

### 4.10 Group v2

| Event | Payload |
|---|---|
| `join` | `{timestamp, group: GroupInfo, _data}`. `GroupInfo` = `{id, subject, description, invite?, membersCanAddNewMember, membersCanSendMessages, newMembersApprovalRequired, participants[]}` |
| `leave` | `{timestamp, group:{id}, _data}` |
| `update` | `{timestamp, group: {id, …changed fields (may be all in some engines)}, _data}` |
| `participants` | `{type: join\|leave\|promote\|demote, timestamp, group:{id}, participants:[{id (@c.us\|@lid), pn?, role: left\|participant\|admin\|superadmin}], _data}`. May duplicate join/leave for your own id |
| `participants.join-request` | `{group:{id}, action: created\|rejected\|revoked, requesterId, requesterPn?, requestMethod?: invite_link\|linked_group_join\|non_admin_add, timestamp, _data}`. There is no "accepted" action; approval shows up as `participants` with `type: join` |
| `participants.tag` | `{group:{id}, participant:{id, pn}, tag: string\|null, timestamp, _data}`. Tags set before linking arrive via history sync with no event; read them with `GET /api/{session}/groups/{id}/participants/v2/tags` |

### 4.11 Polls / event responses / labels

**`poll.vote` / `poll.vote.failed`:** `{vote: {id, selectedOptions[], timestamp, to, from, fromMe, participant?}, poll: {id, to, from, fromMe, participant?}, _data}`.

- The schema says `vote.timestamp` is in ms, but the doc example (1692861427) is in seconds. Normalize by magnitude.
- `failed` means the vote could not be decrypted.

**`event.response` (GOWS only):**

- Has the message-like fields plus `eventCreationKey {id, to, from, fromMe}` and `eventResponse {response: UNKNOWN|GOING|NOT_GOING|MAYBE, timestampMs, extraGuestCount}`.
- `ack` is null and `ackName` is `UNKNOWN`.
- On `event.response.failed`, `eventResponse` is null and the docs say to resend the event message.

**Labels:**

- `Label` = `{id, name, color (index), colorHex, type?, isActive?}`. `type` values: 5 CUSTOM, 4 PREDEFINED, 16 LEAD, 1 UNREAD, 2 GROUPS, 3 FAVORITES.
- `label.chat.*` = `{labelId, chatId, label: Label | null}`. `label` can be null right after the QR scan.

### 4.12 `engine.event`

`{event: "<raw engine event, e.g. messages.upsert>", data: {...}}` is for debugging only.

---

## 5. REST endpoints in this slice

All endpoints need `X-Api-Key`. In path params, **URL-encode `@` as `%40`** in `chatId` and `messageId`, for example `/chats/123%40c.us/messages/true_123%40c.us_AAA`.

### 5.1 💬 Chats (tag `💬 Chats`)

| Method | Path | Purpose | Key params / body | W | P | N | G |
|---|---|---|---|---|---|---|---|
| GET | `/api/{session}/chats` | All chats (raw, engine-shaped) | `limit` (default 20), `offset`, `sortBy` (**spec enum: `conversationTimestamp`\|`id`\|`name`**; docs say `messageTimestamp`), `sortOrder` `desc`\|`asc`, `merge` (bool, default true: merge @lid and @c.us chats) | ✔ | ✔ | ✔ⁿ | ✔ |
| GET | `/api/{session}/chats/overview` | **Chat list for UIs**: id, name, picture, lastMessage, `_chat`. Sorted by last message timestamp | `limit` (default 20), `offset`, `ids` (repeatable; chat ids or phone numbers), `merge` | ✔ | ✔ | ✔ⁿ | ✔ |
| POST | `/api/{session}/chats/overview` | Same, for a large `ids` filter (>400) | Body `{pagination:{limit, offset, merge}, filter:{ids:[]}}`. Response **201** | ✔ᵃ | ✔ᵃ | ✔ᵃ | ✔ᵃ |
| GET | `/api/{session}/chats/{chatId}/picture` | Avatar (contact, group) | `refresh` (bool, default false). 24 h cache; refreshing often can hit rate limits. Response `{url: string\|null}` | ✔ | ✔ | ✔ⁿ | ✔ |
| POST | `/api/{session}/chats/{chatId}/archive` | Archive chat | (none) | ✔ | ✔ | ✔ⁿ | – |
| POST | `/api/{session}/chats/{chatId}/unarchive` | Unarchive chat | (none) | ✔ | ✔ | ✔ⁿ | – |
| POST | `/api/{session}/chats/{chatId}/unread` | Mark chat as unread | (none) | ✔ | ✔ | ✔ⁿ | ✔ |
| DELETE | `/api/{session}/chats/{chatId}` | Delete chat | (none) | ✔ | ✔ | – | – |
| POST | `/api/{session}/chats/{chatId}/messages/read` | Mark all unread messages as read (blue ticks). Response `{ids:[…]}` (201) | `messages` (count, latest first; default 30 direct / 100 groups), `days` (default 7). **Spec: query params; docs: JSON body.** | ✔ | ✔ | ✔ⁿ | ✔ |
| GET | `/api/{session}/chats/{chatId}/messages` | Message history | `limit`* (default 10), `offset`, `sortBy` `timestamp`\|`messageTimestamp` (default `timestamp`), `sortOrder`, `downloadMedia` (bool; default env `WAHA_API_DOWNLOAD_MEDIA`=true), `downloadMediaMimetypes` (prefix match), `merge`, `filter.timestamp.lte`, `filter.timestamp.gte` (inclusive, seconds), `filter.fromMe`, `filter.ack` (`ERROR`…`PLAYED`). `chatId=all` on N/G only | ✔ | ✔ | ✔ⁿ | ✔ |
| GET | `/api/{session}/chats/{chatId}/messages/{messageId}` | Single message: latest ack, or download its media | `downloadMedia`, `downloadMediaMimetypes`, `merge`. `messageId` can be the full id (any engine) or the plain id `3EB0…` (N/G). `/chats/all/messages/{plainId}` works on N/G | ✔ | ✔ | ✔ⁿ | ✔ |
| PUT | `/api/{session}/chats/{chatId}/messages/{messageId}` | Edit text or caption | Body `EditMessageRequest {text*, mentions?[] ("all" for everyone in group), linkPreview (default true), linkPreviewHighQuality}` | ✔ | ✔ | ✔ | ✔ |
| DELETE | `/api/{session}/chats/{chatId}/messages/{messageId}` | Delete (revoke) message | `messageId` = `{fromMe}_{chat}_{id}[_{participant}]` | ✔ | ✔ | ✔ | ✔ |
| DELETE | `/api/{session}/chats/{chatId}/messages` | Clear all messages in chat | (none) | ✔ | – | – | – |
| POST | `/api/{session}/chats/{chatId}/messages/{messageId}/pin` | Pin message | Body `{duration*}` in seconds: 86400 / 604800 / 2592000. Response `{success:true}` | ✔ | – | ✔ | – |
| POST | `/api/{session}/chats/{chatId}/messages/{messageId}/unpin` | Unpin message | Response `{success:true}` | ✔ | – | ✔ | – |

- ⁿ NOWEB requires the store: `config.noweb.store.enabled=true`. With `fullSync=false` you get about 3 months of history; with `fullSync=true`, about 1 year and at most 100K messages per chat.
- ᵃ The POST overview endpoint is not in the engine table. I assume it matches GET overview.

**Not available anywhere in the API** (checked against every path and schema):

- chat **mute**/unmute. Only channels have `POST /api/{session}/channels/{id}/mute|unmute`.
- chat **pin**.
- an explicit **unread count**, **archived** flag or **pinned** flag on `ChatSummary`. These exist only inside the engine-specific `_chat` object, if at all.

### 5.2 Related endpoints from 📤 Chatting that a chat client needs

| Method | Path | Purpose | Body / params | W | P | N | G |
|---|---|---|---|---|---|---|---|
| POST | `/api/sendSeen` | Granular "seen" for specific messages | `{session*, chatId*, messageIds?[], messageId? (deprecated)}` | ✔ | ✔ | ✔ | ✔ |
| POST | `/api/startTyping` | Typing on | `{session*, chatId*}` | ✔ | ✔ | ✔ | ✔ |
| POST | `/api/stopTyping` | Typing off | `{session*, chatId*}` | ✔ | ✔ | ✔ | ✔ |
| PUT | `/api/reaction` | React / un-react (empty string) | `{session*, messageId*, reaction*}`. The engines page says POST; the spec says PUT | ✔ | ✔ | ✔ | ✔ |
| PUT | `/api/star` | Star / unstar | `{session*, chatId*, messageId*, star*}`. The engines page says POST; the spec says PUT | ✔ | ✔ | ✔ | – |
| GET | `/api/messages` | **DEPRECATED** history (same params as chat messages, plus `session`, `chatId` in query) | Use `/api/{session}/chats/{chatId}/messages` | – | – | – | – |

### 5.3 ✅ Presence

| Method | Path | Purpose | Body / params | W | P | N | G |
|---|---|---|---|---|---|---|---|
| POST | `/api/{session}/presence` | Set presence | `{presence*: online\|offline\|typing\|recording\|paused, chatId?}`. `chatId` is required for typing, recording and paused, and must be omitted for online/offline | ✔ | ✔ | ✔ | ✔ |
| GET | `/api/{session}/presence/{chatId}` | Presence of one chat (group → all participants). **Auto-subscribes** | Response `WAHAChatPresences` | ✔ | ✔ | ✔ | ✔ |
| POST | `/api/{session}/presence/{chatId}/subscribe` | Subscribe to `presence.update` for a chat | (no body) | ✔ | ✔ | ✔ | ✔ |
| GET | `/api/{session}/presence` | All subscribed presences (direct and group) | Response `WAHAChatPresences[]` | – | ✔ | ✔ | ✔ |

**Server configuration that affects presence:**

- `WAHA_PRESENCE_AUTO_ONLINE` (default on): any request that reaches WhatsApp marks the session online.
- `WAHA_PRESENCE_AUTO_ONLINE_DURATION_SECONDS=90`: how long it stays online afterwards.
- WAHA does **not** send typing automatically.
- NOWEB: `config.noweb.markOnline` (default true). Set it to false if the user wants phone notifications.

### 5.4 📞 Calls

| Method | Path | Purpose | Body | W | P | N | G |
|---|---|---|---|---|---|---|---|
| POST | `/api/{session}/calls/reject` | Decline an incoming call. WAHA then emits `call.rejected` | `{from*, id*}` from `call.received` | ✔ | ✔ᵇ | ✔ | ✔ |

ᵇ The feature table ticks WPP, but the prose says "Available on WEBJS, GOWS, NOWEB". Treat WPP as unverified.

There is **no** API to accept or answer a call, and no media for calls.

### 5.5 📅 Events (tag `📅 Events`): event *messages*, not the event stream

| Method | Path | Purpose | Body | Engines |
|---|---|---|---|---|
| POST | `/api/{session}/events` | Send a WhatsApp **Event Message** (calendar invite) | `{chatId*, reply_to?, event*: {name*, description?, startTime* (unix s), endTime?, location?, extraGuestsAllowed?}}` → `WAMessage` (201). Since 2026.10.1 the `event` field is validated | GOWS only |

### 5.6 Media files and keys

| Method | Path | Purpose |
|---|---|---|
| GET | `/api/files/…` | Download media at `media.url`. Needs the `X-Api-Key` header, or the `?x-api-key=` query param (lowercase). There is no "list files" API; file names contain random parts |
| POST | `/api/keys/media` | **Idempotent.** Mints or returns a **media-download-only** key for a session (`{session}` → `ApiKeyDTO`, with all actions false). Returns 422 if the session doesn't exist. Safe to embed in `<img src>` URLs |

Media can also be left unauthenticated with `WHATSAPP_API_KEY_EXCLUDE_PATH=api/files/(.*)`.

**Media-related server configuration:**

- `WAHA_EVENTS_DOWNLOAD_MEDIA` (default true) and `WAHA_EVENTS_DOWNLOAD_MEDIA_MIMETYPES` control media in events.
- `WAHA_API_DOWNLOAD_MEDIA` (default true) and `WAHA_API_DOWNLOAD_MEDIA_MIMETYPES` control media in API responses. The per-request `downloadMedia` and `downloadMediaMimetypes` params always win.
- Deprecated fallbacks: `WHATSAPP_DOWNLOAD_MEDIA`, `WHATSAPP_FILES_MIMETYPES`.
- `WHATSAPP_FILES_LIFETIME` (local storage) **defaults to 180 s**; 0 disables expiry.
- `WHATSAPP_FILES_FOLDER` defaults to `/tmp/whatsapp-files`.
- The `media.url` host comes from `WAHA_BASE_URL`, or from `WHATSAPP_API_SCHEMA` + `WHATSAPP_API_HOSTNAME` + `WHATSAPP_API_PORT`.
- With S3 storage, `media.s3 {Bucket, Key}` is present.
- Changelog 2026.9.1: NOWEB and GOWS ask the phone to re-upload media that has expired on WhatsApp's servers instead of failing. NOWEB history-sync messages now include `jpegThumbnail`, available in `_data`.

---

## 6. Identifiers

**Chat ids:**

| Format | Meaning |
|---|---|
| `<intl number>@c.us` | Users |
| `@lid` | Hidden or "linked" ids, common for group participants and communities |
| `@g.us` | Groups |
| `@newsletter` | Channels |
| `status@broadcast` | Status |

`@s.whatsapp.net` can appear in `_data` (GOWS/NOWEB). Convert it to `@c.us` and never send it.

**Message id:** `{fromMe true|false}_{chatId}_{waMessageId}[_{participant}]`.

- Edits, revokes, `replyTo.id` and `editedMessageId`/`revokedMessageId` use the bare `waMessageId`.
- Index both forms.
- GOWS and NOWEB also accept the plain id in `GET …/messages/{id}`.

**LID merge:** `merge=true` is the default on chats, overview and messages (NOWEB/GOWS since 2026.3.1). It merges `@lid` and `@c.us` chats that belong to the same person. The same person can still appear under either id in events, for example `participant` in group acks is `…@lid`. The app needs an id-alias table. The contacts slice owns `GET /api/{session}/lids/*` for LID↔PN mapping.

---

## 7. Recommended client algorithms

### 7.1 Startup per server

1. `GET /api/sessions` to list sessions (sessions slice).
2. Open the WS: `/ws?x-api-key=…&session=*&events=session.status&events=message.any&events=message.ack&events=message.ack.group&events=message.reaction&events=message.edited&events=message.revoked&events=chat.archive&events=presence.update&events=call.received&events=call.accepted&events=call.rejected&events=group.v2.join&events=group.v2.leave&events=group.v2.update&events=group.v2.participants`. Add `label.*`, `poll.*` and `event.response*` when those features ship. Open the socket **before** the REST fetch, so that no event falls between fetch and subscribe; buffer events until the initial load finishes.
3. For each `WORKING` session, page through `GET /api/{session}/chats/overview?limit=50&offset=N` until a short page comes back. Upsert into the local DB.
4. Resolve avatars lazily with `ChatSummary.picture`, falling back to `GET …/chats/{id}/picture` without refresh, and cache them on disk.

### 7.2 Opening a chat

1. Read the last N messages from the local DB.
2. Call `GET …/chats/{chatId}/messages?limit=50&sortOrder=desc&downloadMedia=false`.
3. Scroll back with a **timestamp cursor**: `filter.timestamp.lte=<oldest ts>`. This is inclusive, so dedupe by id. Prefer it to `offset`, because offsets shift as new messages arrive. If `offset` is used, the docs say: "increase it always for limit amount, even if you get less messages".
4. Load media on demand with `GET …/messages/{id}?downloadMedia=true`, then fetch `media.url` with the header.
5. `POST …/chats/{chatId}/messages/read` when the chat is focused and the window is active. Rate-limit this, because it triggers online presence.
6. Optionally call `POST /api/{session}/presence/{chatId}/subscribe` (or `GET`) to get typing and last seen.

### 7.3 Reconnect / backfill

- On WS close: retry with exponential backoff and jitter. On reopen:
  1. Re-run `overview` for each session.
  2. For chats whose `lastMessage.timestamp` is newer than the local copy, fetch `messages?filter.timestamp.gte=<last local ts>`.
  3. Re-fetch acks for recent outgoing messages through message-by-id if needed.
- Dedupe events by envelope `id` (ULID) with an LRU of, say, 10k ids, and dedupe messages by message `id`.
- Changelog 2026.7.1 (GOWS) records "no webhook events after `<stream:error>` while status stays WORKING". That bug is fixed, but it shows `WORKING` does not guarantee events are flowing. Add a staleness indicator, for example "no events for X min" combined with a manual "Resync" button.

### 7.4 Sending and optimistic UI (interplay with the sending slice)

1. Insert a local pending message (ack 0).
2. The API response returns the `WAMessage` id.
3. A `message.any` with `source: "api"` echoes the same id. Merge it instead of duplicating.
4. Then `message.ack` raises the ticks.

---

## 8. Engine and plan limitations (this slice)

| Capability | W | P | N | G | Notes |
|---|---|---|---|---|---|
| Chats/messages APIs | ✔ | ✔ | needs store | ✔ (storage flags) | GOWS `config.gows.storage.{messages,chats,contacts,…}` can disable storage |
| `message.ack`, `presence.update` | needs `tagsEventsOn` | ✔ | ✔ | ✔ | WEBJS: performance/stability warning |
| `message.waiting` | ✔ | – | – | – | |
| Archive/unarchive API | ✔ | ✔ | ✔ | – | |
| `chat.archive` event | ✔ | – | – | – | Other engines: archive state only via `_chat` (engine-specific) or local |
| Delete chat | ✔ | ✔ | – | – | |
| Clear chat messages | ✔ | – | – | – | |
| Pin/unpin message | ✔ | – | ✔ | – | |
| Star | ✔ | ✔ | ✔ | – | |
| `GET /presence` (all) | – | ✔ | ✔ | ✔ | |
| `call.accepted` | – | – | ✔ | ✔ | |
| `call.rejected` | API-only | – | ✔ | ✔ | |
| Join-request rejected/revoked | – | – | ✔ | ✔ | |
| `group.v2.participants.tag` | ✔ | – | ✔ | ✔ | |
| Label upsert/deleted events | – | – | ✔ | ✔ | |
| Label chat events | – | ✔ | ✔ | ✔ | |
| Event messages and `event.response` | – | – | – | ✔ | |
| `chatId=all`, plain message id | – | – | ✔ | ✔ | |
| `poll.vote.failed` | ✔ | – | ✔ | ✔ | |

**Plan:** "WAHA Plus is now part of WAHA Core. Starting from version 2026.6.1, all features that used to be in WAHA Plus (unlimited sessions, multimedia messages, all storages, built-in security, and more) are available in WAHA Core". So **nothing in this slice is Plus-only on ≥ 2026.6.1.**

On older servers (`environment.tier` = `CORE` and version < 2026.6.1):

- expect a single session, `default`;
- expect no media.

Detect this with `GET /api/server/version` (observability slice), or from `environment.tier` and `environment.version` in any event, and grey features out accordingly.

---

## 9. Gotchas (precise list)

1. **`/ws` has no replay.** Events that occur while the socket is disconnected are lost, so backfill through REST.
2. `events=*` excludes `engine.event`.
3. WS auth is documented only as the `?x-api-key=` query param, lowercase. Header auth on the upgrade request is undocumented.
4. On WEBJS, acks and presence need `config.webjs.tagsEventsOn=true`, which is off by default. The two sources disagree on presence: the OpenAPI says both events, the WEBJS page says acks.
5. `message.ack.group` is a separate event per the spec and changelog 2025.12.2, but the docs' example under that heading shows `"event":"message.ack"`. The OpenAPI says `message.ack` covers "contacts only". Its engine support is not listed.
6. `message` versus `message.any`: subscribing to both duplicates messages. The `message` example shows `fromMe: true`, which is ambiguous. `source` exists only in events and only for `fromMe: true`.
7. `hasMedia: true` with `media.url: null` means media was not downloaded because of server configuration. `media.error` is set when the download failed. `ChatSummary.lastMessage` **never** has media.
8. Media files are short-lived (`WHATSAPP_FILES_LIFETIME` default 180 s on local storage). Download them immediately or refetch with `downloadMedia=true`.
9. The `media.url` host may be wrong or internal (`localhost:3000`). Rewrite it to the configured server base URL, keeping the path and query.
10. In `message.edited` and `message.revoked`, `payload.id`/`after.id` are **action** ids. Use `editedMessageId`/`revokedMessageId`, which are bare ids without the chat. `before` is usually null.
11. Timestamp units are mixed:
    - message `timestamp` is in seconds;
    - reaction timestamp is a float in seconds;
    - the envelope `timestamp`, `statuses[].timestamp` and `X-Webhook-Timestamp` are in ms;
    - `eventResponse.timestampMs` is in ms;
    - `PollVote.timestamp` is described as ms but the example is in seconds;
    - `lastSeen`, `timeEnforcementEnds` and `cycleEnd` are in seconds.
12. `GET /chats` `sortBy` differs between sources. The docs list `messageTimestamp|id|name`; the spec enum is `conversationTimestamp|id|name`. The messages `sortBy` is `timestamp|messageTimestamp`.
13. `POST …/messages/read`: the docs send `{messages, days}` in the JSON body, while the spec defines them as query params. Test both. The defaults are 30 messages (direct) or 100 (groups) and 7 days.
14. `limit` is required on chat messages (default 10). Chats and overview default to `limit=20`, and `GET /chats` without a limit can time out.
15. `ChatSummary` has nullable `name` and `picture` and an untyped `lastMessage` and `_chat`. It has **no unread count, archived, pinned or muted flags**, and there are no chat mute or chat pin endpoints at all.
16. NOWEB without the store returns no chats or messages. Enabling the store or `fullSync` changes how much history is available (about 3 months versus about 1 year / 100K per chat).
17. Path ids must have `@` URL-encoded as `%40`.
18. LID: `merge=true` by default. Ids can be `@lid` or `@c.us` for the same person, and `@s.whatsapp.net` may appear in `_data`.
19. **Presence side effect:** every API call that reaches WhatsApp marks the account online for 90 s, and while it is online **the phone gets no push notifications**. Polling the API from the desktop app silences the user's phone. Use the WS, avoid polling, and offer a "Go offline" option (`POST /presence {presence:"offline"}`). On NOWEB, `markOnline:false` applies at session creation.
20. Presence events only arrive after subscribing per chat (`GET /presence/{chatId}` auto-subscribes). Contacts that hide their presence never report it. `GET /presence` (all) doesn't exist on WEBJS. Changelog 2026.9.1 fixed broken presence on WEBJS.
21. Calls can only be **rejected**, never answered. `call.rejected` covers "rejected or terminated". On WEBJS it fires only when the call was rejected via the API. Engine support for reject on WPP is inconsistent between the table and the prose.
22. `chat.archive` is emitted only by WEBJS, and the archive API doesn't exist on GOWS.
23. Global (env) webhooks are invisible in `session.config`.
24. Webhooks need a URL that the WAHA server can reach, so they are not viable as the desktop app's own feed.
25. `session.status` `SCAN_QR_CODE` repeats each time the QR rotates, and `WORKING` repeats when the timelock or capping state changes. `FAILED` on GOWS carries `data.reason`.
26. `group.v2.participants` can duplicate `group.v2.join`/`leave` for your own id. Approved join requests show up as `participants` `type: join`.
27. `label.chat.added.label` may be null right after the QR scan.
28. `GET /api/messages` is deprecated, and `mediaUrl` is deprecated in favour of `media.url`.
29. The engines page lists reaction and star as `POST`, while the OpenAPI says `PUT`. Use the spec.
30. Enums described as open sets (`enforcementType`, `cappingStatus`), and the event list itself, will grow. Deserialize leniently, e.g. `#[serde(other)] Unknown` and an untyped `_data: serde_json::Value`.
31. Whether a webhook retry reuses the same envelope `id` is not documented. Dedupe on both the envelope `id` and the message `id`.
32. Session `config.ignore` (status, groups, channels, broadcast) silently drops events for those chats.

---

## 10. UI/UX recommendations for the desktop app

### Architecture (Rust)

- **One `tokio` task per WAHA server** running `tokio-tungstenite` against `/ws?session=*`. It pings every 10 s, reconnects with backoff, and sends a "resync" message after each reconnect.
- **Event bus.** Parse into a typed `enum WahaEvent` with a lenient fallback, and route by `(server, session)`.
- **Local SQLite (WAL) store as the UI's source of truth.** Tables:
  - `chats(server, session, chat_id, name, picture_path, last_ts, unread_local, archived_local, muted_local, pinned_local, engine_chat_json)`
  - `messages(server, session, chat_id, id, bare_id, ts, from_me, sender, body, ack, media_state, media_path, reply_to_bare_id, edited, revoked, raw_json)`
  - `reactions(message_bare_id, reactor, emoji)`
  - `presence(chat_id, participant, state, last_seen)`
- **Per-engine capability matrix** in code, built from §8. The UI hides or greys out unsupported actions with a tooltip such as "Not supported on GOWS".
- **Media worker.** On `message.any` with `hasMedia`:
  - if `media.url` is set, download it with `reqwest` and the `X-Api-Key` header, after rewriting the host;
  - if `media.url` is null, download on demand through message-by-id.
  - Keep a disk cache with an LRU size cap.
  - Never put admin keys into URLs. If a webview needs `<img src>`, mint a key with `POST /api/keys/media` per session, or better, serve media through the app's own local protocol handler.

### Chat UX

- **Unified inbox.** Merge overview rows from every session and every server, sorted by `lastMessage.timestamp`.
  - Each row gets a coloured session badge (session name plus `me.pushName` or number).
  - Filters: All, per-server, per-session, Unread (local), Groups, Archived.
- **Ticks.** Map `ackName`:
  - PENDING → 🕓
  - SERVER → ✓
  - DEVICE → ✓✓
  - READ → blue ✓✓
  - PLAYED → blue ✓✓ with a mic icon for voice
  - ERROR → red !

  In groups, a "Message info" popover lists each reader from `message.ack.group`.
- **Reactions** appear as chips under the bubble, edits as an "edited" label, and revokes as a "🚫 This message was deleted" tombstone. Optionally keep the original locally behind a "show" toggle as a power-user option, flagged for privacy.
- **Typing and presence** appear in the chat header ("typing…", "recording audio…", "online", "last seen 14:02") and as italic "typing…" in the chat list row. Subscribe only for the open chat plus pinned or visible chats.
- **Unread.** Keep local unread counters: increment on a `message.any` with `fromMe:false` when the chat isn't focused, and reset on read. Sync the initial count from `_chat` where the engine exposes it. This is engine-specific, so document it per engine.
- **Read receipts privacy toggle.** Per session, "Send read receipts when I open a chat", which calls `messages/read` or `sendSeen`. The user may want to read through WAHA without marking messages read.
- **"Keep my phone notifying me" toggle**, on by default. The app sends `presence: offline` after its own activity and avoids background calls that reach WhatsApp. It also explains the 90 s auto-online and NOWEB `markOnline`.
- **Archive** is a swipe or context-menu action, disabled on GOWS. Local "Mute" and "Pin chat" are app-side only, since there is no API for them; label them "on this device".
- **Calls.** A native OS notification for `call.received` ("📞 Incoming voice/video call from X on session Y") with a **Reject** button (`POST /calls/reject`). Dismiss it on `call.accepted`/`call.rejected`, and add a "Missed call" system line to the chat.
- **Desktop notifications.** On `message.any` with `fromMe:false`, unless the chat is locally muted or the window has the chat focused. Group notifications per session.
- **Session health strip.** Live `session.status` per session with:
  - `SCAN_QR_CODE` → open the pairing modal automatically;
  - `FAILED` → restart or logout CTA;
  - `WORKING` + timelock or capping → yellow banner with a countdown or quota bar.
- **Event Monitor** (power-user tab). It reuses the same WS stream: a ring buffer of the last N events with filters for server, session and event name, JSON pretty-print, copy, and pause. There is a toggle to add `engine.event`, which `*` doesn't include.
- **Webhook editor** in the session settings (§1.2). It lists the configured webhooks and lets the user add or edit url, events (checkbox grid grouped as above), HMAC key (with generate), retries, and custom headers. A note says global env webhooks are not visible.
- **Engine hints.**
  - WEBJS: "Enable `tagsEventsOn` to get delivery ticks and typing status (may affect stability)", with a one-click `PUT /api/sessions/{session}` config patch.
  - NOWEB without the store: "Enable store to see chats/history".

---

## 11. Open questions / unclear in docs

- Does `/ws` accept `X-Api-Key` as a header? Does a session-scoped key work with `session=*`? (Not documented.)
- What is the exact payload difference between `message` and `message.any` for `fromMe:true`? The doc example contradicts the description.
- Engine support matrix for `message.ack.group`.
- `messages/read`: query params versus body. The spec and docs disagree.
- `GET /chats` `sortBy`: `messageTimestamp` (docs) versus `conversationTimestamp` (spec).
- Calls reject on WPP: the table and the prose disagree.
- Webhook retries: does the envelope `id` stay stable across retries?
- `PollVote.timestamp`: is it ms (schema) or seconds (example)?
- The structure of `_chat` per engine, which would give unread count, archived, pinned and muted. It needs empirical capture per engine.
