# WAHA research: Channels (Newsletters) and Status (Stories)

Slice: `channels-status`
Sources (read completely):
- `docs/how-to/channels` (https://waha.devlike.pro/docs/how-to/channels/)
- `docs/how-to/status` (https://waha.devlike.pro/docs/how-to/status/). Roughly 100k of its ~120k characters are base64 sample media (JPEG, MP4 and OGG); everything else was read.
- OpenAPI spec `openapi.json`, WAHA **2026.10.1**: every operation tagged `📢 Channels` or `🟢 Status`, plus the reused endpoints under 📤 Chatting, 💬 Chats and 🖼️ Media.
- Cross-checked against `docs/how-to/engines` (same matrices), `docs/how-to/sessions` and `docs/how-to/config` (`config.ignore`), `docs/engines/gows` (status batch size), `docs/how-to/polls` (`pollServerId`), `docs/how-to/events` (`message.ack`), `docs/how-to/waha-plus`, and `docs/overview/changelog`.

**Checked against WAHA 2026.11.1** on 2026-12-16: the OpenAPI document and the changelog, plus `docs/how-to/status`. New for this slice, and nothing was removed:
- `canBeReshared` (default `true`) on `POST /api/{session}/status/text`, `image`, `voice` and `video`.
- A status posted to a group arrives as a `message` event of that group, with `isGroupStatus` set.
- The changelog says that WEBJS sending and deleting a status was fixed, but the status page still says WEBJS can't delete one (S5).

**Checked against WAHA 2026.12.1** on 2026-12-30: the OpenAPI document and the changelog. The document didn't change for this slice. The changelog adds getting the status privacy setting (#2448), but the document has no new path for it, so don't use it until it does. It also fixes GOWS sending a status to more than 32K contacts, and NOWEB's own status not showing on linked devices.

---

## 1. Overview

### Channels (aka Newsletters)
- A Channel is a one-to-many broadcast feed. Its chat ID always ends in **`@newsletter`**, for example `123123123@newsletter`. This suffix is how the app tells channels apart from DMs (`@c.us` / `@lid`) and groups (`@g.us`).
- WAHA can:
  - list the channels you own, administer or follow;
  - get one channel by ID or by invite code;
  - create and delete channels;
  - follow, unfollow, mute and unmute channels (WPP and GOWS only);
  - search public channels by text or by "view" (Explore), with filters for country and category;
  - preview the latest public messages of a channel you do not follow, including reaction counts and view count;
  - read channel history through the generic chat messages API;
  - post to a channel through the regular send endpoints (`sendText`, `sendImage`, `sendVideo`, `sendVoice`), but only if you are OWNER or ADMIN;
  - react to channel posts and vote in channel polls (not on WEBJS).
- WAHA cannot, on any engine:
  - manage channel admins (send, revoke or accept invites, demote admins);
  - receive poll votes or reactions on your own channel's posts in real time;
  - edit a channel's name, description or picture after creation. The spec has no update endpoint.

### Status (aka Stories)
- Statuses live in the special chat **`status@broadcast`**.
- WAHA can:
  - post text, image, voice and video statuses (all engines);
  - target a specific list of contacts, which is the "who sees it" control (NOWEB with Store, and GOWS; **not WEBJS**);
  - delete a status you posted (NOWEB and GOWS);
  - pre-generate a status message ID, so a manual, chunked send to 10K+ contacts shares one ID (NOWEB and GOWS).
- To **read** other people's statuses, call `GET /api/{session}/chats/status%40broadcast/messages` and listen for `message` / `message.any` events where the chat is `status@broadcast`. There is no dedicated "list statuses" endpoint.
- View tracking ("who viewed my status") works through `message.ack` events on the status message ID. Engine support for this varies (see section 6).

### Plus / Core
- **Since WAHA 2026.6.1, WAHA Plus is merged into Core.** Every feature in this slice is free in the reference version (2026.10.1), so nothing here is Plus-only today.
- Before 2026.6.1, "multimedia messages" and multiple sessions were Plus-only. On an old Core server, image, video and voice sends (to channels or status) may fail. The app should read `tier` and `version` from `GET /api/server/version`, or from the `environment` block on events, and warn when it sees an old CORE server.

---

## 2. Endpoint reference

Conventions:
- All paths are relative to the WAHA base URL.
- Authentication uses the `X-Api-Key` header.
- `{session}` is the session name.
- **`@` must be URL-encoded as `%40` in path segments**, for example `/channels/123%40newsletter`.
- Engine columns: **WEBJS / WPP / NOWEB / GOWS**. ✔ means supported, ✗ means not supported. "Plus" is always **No** for 2026.10.1.

### 2.1 Channels: dedicated endpoints (tag `📢 Channels`)

| # | Method | Path | Purpose | Key params / body | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|---|---|---|---|
| C1 | GET | `/api/{session}/channels` | List known channels (owned + admin + subscribed) | query `role` = `OWNER`\|`ADMIN`\|`SUBSCRIBER` (optional) → `Channel[]` | ✔ | ✔ | ✔ | ✔ |
| C2 | POST | `/api/{session}/channels` | Create a channel | body `CreateChannelRequest` `{name*, description?, picture?: RemoteFile\|BinaryFile}` → 201 `Channel` | ✗ (#439) | ✔ | ✔ | ✔ |
| C3 | GET | `/api/{session}/channels/{id}` | Get channel info | `{id}` = `123@newsletter` **or** invite code (`https://www.whatsapp.com/channel/XXXX` or just `XXXX`) → `Channel` | ✔ | ✔ | ✔ | ✔ |
| C4 | DELETE | `/api/{session}/channels/{id}` | Delete a channel (OWNER only) | `{id}` = channel ID → 200, no body | ✗ | ✔ | ✔ | ✗ |
| C5 | GET | `/api/{session}/channels/{id}/messages/preview` | Preview latest public messages (works without following) | `{id}` = invite code (recommended) or channel ID; query `downloadMedia` (bool, **required** in spec, default false), `limit` (number, **required** in spec, default 10; docs recommend 100), `downloadMediaMimetypes` (array, prefix match) → `ChannelMessage[]` | ✔ | ✔ | ✔ | ✔ |
| C6 | POST | `/api/{session}/channels/{id}/follow` | Follow (subscribe) | `{id}` = channel ID → 201 | ✗ | ✔ | ✗ | ✔ |
| C7 | POST | `/api/{session}/channels/{id}/unfollow` | Unfollow | `{id}` = channel ID → 201 | ✗ | ✔ | ✗ | ✔ |
| C8 | POST | `/api/{session}/channels/{id}/mute` | Mute channel notifications | `{id}` = channel ID → 201 | ✗ | ✔ | ✗ | ✔ |
| C9 | POST | `/api/{session}/channels/{id}/unmute` | Unmute | `{id}` = channel ID → 201 | ✗ | ✔ | ✗ | ✔ |
| C10 | POST | `/api/{session}/channels/search/by-view` | Search public channels by view ("Explore") | body `ChannelSearchByView` `{view="RECOMMENDED", countries=["US"], categories=[], limit=50, startCursor=""}` (all required in spec) → `ChannelListResult` | ✔ | ✗ | ✔ | ✔ |
| C11 | POST | `/api/{session}/channels/search/by-text` | Search public channels by text | body `ChannelSearchByText` `{text, categories=[], limit=50, startCursor=""}` (all required) → `ChannelListResult` | ✔ | ✔ | ✔ | ✔ |
| C12 | GET | `/api/{session}/channels/search/views` | Values for `view` | → `ChannelView[]` `{value, name}`, e.g. `{"value":"RECOMMENDED","name":"Explore"}` | ✔ | ✔ | ✔ | ✔ |
| C13 | GET | `/api/{session}/channels/search/countries` | Values for `countries` | → `ChannelCountry[]` `{code, name}`. **List is not exhaustive**: other ISO codes may work. | ✔ | ✔ | ✔ | ✔ |
| C14 | GET | `/api/{session}/channels/search/categories` | Values for `categories` | → `ChannelCategory[]` `{value, name}`, e.g. `BUSINESS`, `ENTERTAINMENT` | ✔ | ✔ | ✔ | ✔ |

### 2.2 Channels: generic endpoints used with `@newsletter` chat IDs

| # | Method | Path | Purpose in channels | Notes | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|---|---|---|---|
| C15 | GET | `/api/{session}/chats/{chatId}/messages` | Channel history (followed or owned) | `chatId=123%40newsletter`; query `limit` (required, default 10), `offset`, `downloadMedia`, `downloadMediaMimetypes`, `sortBy`, `sortOrder`, `filter.timestamp.lte/gte`, `filter.fromMe`, `filter.ack`, `merge` → `WAMessage[]` | ✔ | ✔ | ✔ (annotated "#433") | ✗/unclear (see gotchas) |
| C16 | POST | `/api/sendText` | Post text | `{session, chatId:"…@newsletter", text, reply_to?, linkPreview?, linkPreviewHighQuality?, mentions?, id?}` → `WAMessage`. **OWNER/ADMIN only.** | ✔ | ✔ | ✔ | ✔ |
| C17 | POST | `/api/sendImage` | Post image | `{session, chatId, file: RemoteFile\|BinaryFile, caption?, reply_to?}` | ✔ | ✔ | ✔ | ✔ |
| C18 | POST | `/api/sendVideo` | Post video | `{session, chatId, file: VideoRemoteFile\|VideoBinaryFile, convert*, caption?, asNote?, reply_to?}` | ✔ | ✔ | ✔ | ✔ |
| C19 | POST | `/api/sendVoice` | Post voice | `{session, chatId, file: VoiceRemoteFile\|VoiceBinaryFile, convert*, reply_to?}`. Covered in the how-to; **not listed** in the engine matrix. | doc'd | doc'd | doc'd | doc'd |
| C20 | POST | `/api/sendPoll` | Post a poll | Engine matrix shows **no engine** supports it. The changelog lists "NOWEB fix send poll to channels" (2025.9.8) and "GOWS fix sending Polls to Channels" (2025.8.2). **Conflicting; treat as experimental.** | ✗ | ✗ | ? | ? |
| C21 | PUT | `/api/reaction` | React to a channel post | `{session, messageId, reaction}` (empty `reaction` removes it). Special message-ID formats apply (section 3.6). | ✗ | ? | ✔ | ✔ |
| C22 | POST | `/api/sendPollVote` | Vote in a channel poll | `{session, chatId, pollMessageId, pollServerId?, votes[]}`. `pollServerId` is **channels only**. | ✗ | ? | ✔ | ✔ |
| C23 | PUT | `/api/{session}/chats/{chatId}/messages/{messageId}` | Edit a channel post | Body `{text, linkPreview?, linkPreviewHighQuality?, mentions?}`. Changelog: NOWEB text edit (2026.2.2), NOWEB media caption edit fixed (2026.9.2). Not in any matrix. | ? | ? | ✔ (changelog) | ? |
| C24 | DELETE | `/api/{session}/chats/{chatId}/messages/{messageId}` | Delete a channel post | Changelog: WEBJS fixed (2026.8.2), NOWEB fixed (2026.9.2). Not in any matrix. | ✔ (changelog) | ? | ✔ (changelog) | ? |

### 2.3 Status endpoints (tag `🟢 Status`)

| # | Method | Path | Purpose | Body (spec schema) | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|---|---|---|---|
| S1 | POST | `/api/{session}/status/text` | Post a text status | `TextStatus` `{text*, backgroundColor* (default "#38b42f"), font* (number, default 0), linkPreview? (default true), linkPreviewHighQuality? (default false), contacts?: string[], id?: string}` → 201 (untyped) | ✔ | ✔ | ✔ | ✔ |
| S2 | POST | `/api/{session}/status/image` | Post an image status | `ImageStatus` `{file*: RemoteFile\|BinaryFile, caption?, contacts?, id?}` | ✔ | ✔ | ✔ | ✔ |
| S3 | POST | `/api/{session}/status/voice` | Post a voice status | `VoiceStatus` `{file*: VoiceRemoteFile\|VoiceBinaryFile, convert*: bool, backgroundColor* (default "#38b42f"), contacts?, id?}` | ✔ | ✔ | ✔ | ✔ |
| S4 | POST | `/api/{session}/status/video` | Post a video status | `VideoStatus` `{file*: VideoRemoteFile\|VideoBinaryFile, convert*: bool, caption?, contacts?, id?}` | ✔ | ✔ | ✔ | ✔ |
| S5 | POST | `/api/{session}/status/delete` | Delete a status you sent | `DeleteStatusRequest` `{id?: string, contacts?: string[]}`. "It removes status from all contacts in the list." → 201 | ✗ | ✗ | ✔ | ✔ |
| S6 | GET | `/api/{session}/status/new-message-id` | Pre-generate a status message ID, so a chunked send shares one ID | → `{id: string}` | ✗ | ✗ | ✔ | ✔ |

The `contacts` field (target audience) has its own support pattern:
- WEBJS: **No.** The status always goes to all contacts, or to the allow/deny list configured in the phone app.
- WPP: not stated in the docs.
- NOWEB: yes, but **NOWEB Store must be enabled**.
- GOWS: yes.

### 2.4 Status: generic endpoints

| # | Method | Path | Purpose | Notes |
|---|---|---|---|---|
| S7 | GET | `/api/{session}/chats/status%40broadcast/messages?downloadMedia=true&limit=100` | Read received statuses (and your own, with `filter.fromMe=true`) | Same query params as C15. NOWEB needs Store enabled to read chats and messages. |
| S8 | GET | `/api/{session}/chats/status%40broadcast/messages/{messageId}` | One status message | WEBJS: `_data.receipts` lists per-recipient ack for Groups and Status (changelog 2025.4.2). |
| S9 | GET | `/api/sessions/{session}/me` | Get your own ID | Needed to put yourself in the first chunk of a manual bulk send. The docs write `GET /api/{SESSION}/me`; the spec path is `/api/sessions/{session}/me`. |
| S10 | GET | `/api/contacts/all?session={name}` | Contact list for the audience picker | Query `sortBy` (`id`\|`name`), `sortOrder`, `limit`, `offset`. Response schema is untyped in the spec. |
| S11 | POST | `/api/{session}/media/convert/video` | Pre-convert a video to WhatsApp mp4 (libx264) | Body `{url?}` or `{data?}` (base64). `Accept: application/json` returns `{mimetype, data}`; `Accept: video/mp4` returns a binary body. |
| S12 | POST | `/api/{session}/media/convert/voice` | Pre-convert audio to OGG/Opus | Same pattern. `Accept: audio/ogg; codecs=opus` returns a binary body. |

---

## 3. Payload shapes the UI needs

### 3.1 `Channel` (C1, C2, C3)
```jsonc
{
  "id": "111111111111111111@newsletter",       // required
  "name": "Channel - Owner - Picture",          // required
  "description": "Hi there, I'm new here",
  "invite": "https://whatsapp.com/channel/111111111111111111GdZ60l", // required
  "preview": "https://mmg.whatsapp.net/m1/v/t24/123",  // small picture; may be null
  "picture": "https://mmg.whatsapp.net/m1/v/t24/123",  // full picture; may be null
  "verified": false,                            // required
  "role": "OWNER",                              // required: OWNER | ADMIN | SUBSCRIBER | GUEST
  "subscribersCount": 12323                     // required in spec; the docs list example omits it, but GET by ID includes it
}
```
- The `role` filter on C1 accepts only `OWNER|ADMIN|SUBSCRIBER`. `GUEST` exists only in the response enum and probably means a channel you are viewing but do not follow (inferred, not documented).
- The **invite code** is the last path segment of `invite`. For `https://whatsapp.com/channel/111111111111111111GdZ60l` it is `111111111111111111GdZ60l`.
- The docs say: "To get full picture you need to get channel by ID after you get the invite code." A lookup by invite code returns less data. Resolve the code first, then fetch by `@newsletter` ID.

### 3.2 Create channel body (C2)
```json
{
  "name": "Channel Name",
  "description": "Channel Description",
  "picture": { "mimetype": "image/jpeg", "filename": "filename.jpg", "url": "https://…/dev.likeapro.jpg" }
}
```
- `picture` is either `RemoteFile {mimetype*, url*, filename?}` or `BinaryFile {mimetype*, data* (base64), filename?}`. A desktop app sends local files as `BinaryFile`.
- Only `name` is required. GOWS supports creating a channel with no picture (changelog 2025.8.3).

### 3.3 Search (C10, C11) request and `ChannelListResult`
```jsonc
// by-view
{ "view": "RECOMMENDED", "countries": ["US"], "categories": [], "limit": 50, "startCursor": "" }
// by-text
{ "text": "news", "categories": [], "limit": 50, "startCursor": "" }
// response
{
  "page": { "startCursor": null, "endCursor": "base64encodedstring", "hasNextPage": true, "hasPreviousPage": false },
  "channels": [ { "id": "…@newsletter", "name": "…", "invite": "…", "preview": "…", "picture": "…",
                  "description": "…", "verified": true, "subscribersCount": 0 } ]   // ChannelPublicInfo: no role
}
```
- Pagination is forward-only. Pass the previous `page.endCursor` as `startCursor` while `hasNextPage` is true.
- The docs recommend `limit: 50`, which matches the official clients.
- `views` values come from C12, `countries` values are `code` from C13, and `categories` values are `value` from C14. (The docs say "use id from get available categories", but the actual field is `value`.)

### 3.4 `ChannelMessage` (C5, preview)
```jsonc
[
  {
    "reactions": { "👍": 10, "❤️": 5 },   // required; map emoji → count
    "viewCount": 0,                          // required
    "message": {                             // WAMessage, same shape as the `message` event payload
      "id": "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA",
      "timestamp": 1666943582,
      "body": "string",
      "hasMedia": false,
      "media": { "url": "…", "mimetype": "…", "filename": "…", "error": null }
    }
  }
]
```
- Preview is the **only** source of aggregate reaction counts and view counts for channel posts. No live event carries reactions or poll votes for your own channels.
- `downloadMediaMimetypes` is shown in the docs as a comma-separated string (`image/jpeg,image/png`) but typed as an array in the spec. If it is unset, the server env `WAHA_API_DOWNLOAD_MEDIA_MIMETYPES` applies.

### 3.5 Channel history message (C15) and incoming event
```jsonc
// GET /api/default/chats/123%40newsletter/messages?downloadMedia=true&limit=100
{
  "id": "true_111111111111111111@newsletter_1111111111111111111111",
  "timestamp": 1720775833,
  "from": "111111111111111111@newsletter",
  "fromMe": true,
  "body": "Caption",
  "hasMedia": true,
  "media": { "mimetype": "image/jpeg", "filename": null, "url": "http://localhost:3000/api/files/….jpeg", "error": null },
  "mediaUrl": "…",          // deprecated, use media.url
  "ack": 0, "ackName": "PENDING",
  "_data": {}
}
// event "message" (someone else's post in a followed/own channel)
{ "event": "message", "session": "default", "me": {"id": "…@c.us", "pushName": "…"},
  "payload": { "id": "false_123123@newsletter_111…", "timestamp": 1720776511, "from": "…@newsletter",
               "fromMe": false, "body": "How are you all?! ❤️", "hasMedia": false, "ack": null, "ackName": "UNKNOWN", "_data": {} },
  "engine": "NOWEB", "environment": { "version": "2024.7.4", "engine": "NOWEB", "tier": "CORE", "browser": "…" } }
```
- Channel posts have no `participant` or `author`. The author is the channel itself.
- On incoming channel messages, `ack` is `null` and `ackName` is `"UNKNOWN"`.

### 3.6 Channel message IDs for reactions and poll votes (important)
`PUT /api/reaction` accepts these `messageId` formats for channels:
1. `{fromMe}_{id}@newsletter_{serverID}_{clientID}`, for example `false_11111111111@newsletter_100_AAAAAAAAAAAAAAAAAAAA`.
2. `false_11111111111@newsletter_AAAAAAAAAAAAAAAAAAAA` uses the client ID. **This only works if you are subscribed.**
3. `false_11111111111@newsletter_123` uses the server ID. **Use this when you are not subscribed.** (The docs contain a typo here, `@newsltter`.)

The **server ID** is engine-specific raw data:
- GOWS-style: `payload._data.Info.ServerID` (number, e.g. `105`).
- NOWEB-style: `payload._data.key.server_id` (string, e.g. `"101"`).
- The docs show both shapes without naming the engines. The `Info.*` shape matches GOWS/whatsmeow and `key.*` matches NOWEB/Baileys; this mapping is inferred.

`sendPollVote` for a channel:
```json
{ "chatId": "11111111111@newsletter", "pollMessageId": "false_11111111111@newsletter_AAAAAAAAAAAAAAAAAAAA",
  "pollServerId": 123, "votes": ["Awesome!"], "session": "default" }
```
- `pollServerId` is optional. If it is omitted, the API "may look it up in the storage".
- Neither reactions nor poll votes work on WEBJS.

### 3.7 Status bodies
```jsonc
// S1 text (to everyone: omit contacts)
{ "text": "Have a look! https://waha.devlike.pro/", "backgroundColor": "#38b42f", "font": 1 }
// S1 text (to specific contacts) – also valid on image/voice/video
{ "text": "…", "backgroundColor": "#38b42f", "font": 1, "contacts": ["55xxxxxxxxxxx@c.us", "55xxxxxxxxxxx@c.us"] }
// S2 image
{ "file": { "mimetype": "image/jpeg", "url": "https://…jpg" }, "caption": "string" }
// S2 image, base64
{ "file": { "mimetype": "image/jpeg", "filename": "x.jpg", "data": "<base64>" }, "caption": "string" }
// S3 voice
{ "file": { "mimetype": "audio/ogg; codecs=opus", "url": "https://…opus" }, "backgroundColor": "#38b42f", "convert": false }
// S4 video
{ "file": { "mimetype": "video/mp4", "filename": "video.mp4", "url": "https://…mp4" }, "convert": false, "caption": "…" }
// S5 delete
{ "id": "AAAAAAAAAAAAAAAAAAAAAA" }            // + "contacts": [...] if it was sent to a subset (see gotchas)
// S6 response
{ "id": "AAAAAAAAAAAAAAAAAAAAAA" }
```
- **`font`** is a number. The docs say only "experiment with values here to get different fonts", with no list. The spec default is `0`; the docs example uses `1`.
- **The send response is untyped in the spec** (201, no schema). The docs example is:
  `{"key": {"remoteJid": "status@broadcast", "fromMe": true, "id": "AAAA…"}, "message": {...}}`. You need to "save `key.id`" to delete later.
  - This shape looks like NOWEB/Baileys output. Other engines may differ (unverified).
  - To get a reliable ID on NOWEB and GOWS, call S6 first and send with `id`.
- File constraints:
  - **Video** must be mp4/libx264. Set `convert: true`, use S11, or run `ffmpeg -i in.mp4 -c:v libx264 -map 0 -movflags +faststart out.mp4`. The `-map 0 -movflags +faststart` flags are needed for thumbnails.
  - **Voice** must be OGG container + Opus codec. Set `convert: true`, use S12, or run `ffmpeg -i in.mp3 -c:a libopus -b:a 32k -ar 48000 -ac 1 out.opus`.
  - For video on WEBJS, the server must run the `devlikeapro/waha:chrome` image.

### 3.8 Received status (event / S7)
```jsonc
{ "event": "message", "session": "default",
  "payload": { "id": "false_status@broadcast_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA_123123@c.us",
               "timestamp": 1667561485, "body": "Check this out!", "hasMedia": true,
               "media": { "url": "http://localhost:3000/api/files/false_status@broadcast_…_123123@c.us.jpg",
                          "mimetype": "image/jpeg", "filename": null } } }
```
- The poster's ID is the **trailing segment** of the message ID (`_123123@c.us`). It probably also appears in `payload.participant`, which WAMessage defines as "for groups – participant who sent". This is not shown in the status docs, so it needs verification on a live server.
- The poster may be an `@lid`. The app should resolve it through the LIDs API (`GET /api/{session}/lids/{lid}`); see the contacts research.

### 3.9 Message ack (status view tracking)
`message.ack` payload: `{id, from, participant, fromMe, ack, ackName}`. Values:

| `ack` | `ackName` | Meaning |
|---|---|---|
| -1 | ERROR | Error |
| 0 | PENDING | Pending |
| 1 | SERVER | Sent to server |
| 2 | DEVICE | Delivered to device |
| 3 | READ | Read; for a status, "viewed" |
| 4 | PLAYED | Played; for voice/video |

Group-style acks carry a `participant`. Status acks presumably carry the viewer's ID the same way (inferred).

---

## 4. Events relevant to this slice

| Event | Channels | Status | Notes |
|---|---|---|---|
| `message` | Posts by others in own/followed channels (`from` ends in `@newsletter`) | Statuses posted by contacts (`id` contains `status@broadcast`) | All engines receive text and media. Polls are received on NOWEB only. |
| `message.any` | Same, plus your own posts | Same, plus your own statuses | Use this for a multi-device-consistent timeline. |
| `message.ack` | Ack of your own posts | **Status view receipts.** WEBJS added acks for Status messages (2025.4.2). Include your own ID in the first chunk to get the ack. | GOWS changelog 2025.11.1: "Ignore status@broadcast for ack updates". Status view tracking on GOWS may not work (unclear). |
| `message.reaction` | **Not delivered for reactions in your own channel** (no engine) | n/a | Use C5 preview polling for counts. |
| `message.edited` / `message.revoked` | Probably fire for edited or deleted channel posts | Probably for deleted statuses | Not documented specifically for channels or status. |
| `session.status` | n/a | n/a | General. Gate actions on `WORKING`. |

Event filtering at the source:
- Per session: `config.ignore` = `{status, groups, channels, broadcast}`.
- Server-wide defaults: env `WAHA_SESSION_CONFIG_IGNORE_STATUS`, `WAHA_SESSION_CONFIG_IGNORE_CHANNELS`, `WAHA_SESSION_CONFIG_IGNORE_BROADCAST`. These apply when a session has no `config.ignore`.
- When ignored:
  - **no events** are emitted for those chats;
  - on **GOWS and NOWEB, messages are not saved to storage**, so history endpoints return nothing;
  - sending is **not** blocked;
  - low-level `engine.event` events still arrive.
- `broadcast` excludes `status@broadcast`, which is controlled by `status`.

---

## 5. Engine capability matrix (consolidated, for the app's capability map)

| Capability | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| List my channels / get channel | ✔ | ✔ | ✔ | ✔ |
| Create channel | ✗ (#439) | ✔ | ✔ | ✔ |
| Delete channel | ✗ | ✔ | ✔ | ✗ |
| Follow / unfollow | ✗ | ✔ | ✗ | ✔ |
| Mute / unmute | ✗ | ✔ | ✗ | ✔ |
| Search by view (Explore) | ✔ | ✗ | ✔ | ✔ |
| Search by text, views/countries/categories | ✔ | ✔ | ✔ | ✔ |
| Preview public messages | ✔ | ✔ | ✔ | ✔ |
| Channel history via chats API | ✔ | ✔ | ✔ (#433 note) | not marked |
| Send text/image/video to channel | ✔ | ✔ | ✔ | ✔ |
| Send poll to channel | ✗ (matrix) | ✗ (matrix) | ? (changelog fix) | ? (changelog fix) |
| React to channel post | ✗ | ? | ✔ | ✔ |
| Vote in channel poll | ✗ | ? | ✔ | ✔ |
| Receive polls from channels | ✗ | ✗ | ✔ | ✗ |
| Receive reactions / poll votes in my channel | ✗ | ✗ | ✗ | ✗ |
| Channel admin invites / demote | ✗ | ✗ | ✗ | ✗ |
| Send text/image/voice/video status | ✔ | ✔ | ✔ | ✔ |
| Status to specific contacts | ✗ | ? | ✔ (Store required) | ✔ |
| Delete status | ✗ | ✗ | ✔ | ✔ |
| New status message ID | ✗ | ✗ | ✔ | ✔ |
| Status view acks | ✔ (2025.4.2) | ? | likely (docs: "track views like regular messages") | unclear (2025.11.1 ignore note) |

How to read the matrix:
- "?" means the docs do not say. The app should allow the action and handle errors gracefully, and must not claim the feature is supported.
- The "Get messages" row in the docs table reads `✔️ | ✔️ | ✔️ #433 | (empty)` in the text dump. GOWS is unmarked, and it is unclear whether `#433` is a note on NOWEB or a GOWS feature request.

---

## 6. Limitations and gotchas (precise)

### Channels
1. **Encode `@` as `%40`** in every path segment (channel IDs, `status%40broadcast`).
2. **Posting to a channel needs `role` OWNER or ADMIN.** Check the role from C1/C3 before showing the composer.
3. **Delete channel** works only for OWNER, and only on WPP and NOWEB.
4. **Invite code vs ID:**
   - C3 and C5 accept either. Changelog 2026.3.1 says "Channels – resolve channel code or use provided id".
   - C4 and C6–C9 are documented with the channel ID only.
   - Always resolve invite to ID first, and use the ID for mutations.
   - Data returned by invite-code lookup is partial.
5. Accept all invite URL forms when parsing: `https://whatsapp.com/channel/CODE`, `https://www.whatsapp.com/channel/CODE`, or a bare `CODE`.
6. **Engine coverage is uneven:**
   - follow, unfollow, mute and unmute are WPP and GOWS only;
   - by-view search is unavailable on WPP;
   - create is unavailable on WEBJS;
   - delete is unavailable on WEBJS and GOWS.
7. **No live reactions or poll votes for your own channel** on any engine. Only the preview endpoint (C5) returns `reactions` and `viewCount`, so an "insights" view must poll it.
8. **Polls in channels are contradictory.** The matrix says no engine can send them, while the changelog has NOWEB and GOWS fixes. Receiving polls is NOWEB-only.
9. **Reactions and poll votes need engine-specific raw fields.** The server ID comes from `_data.Info.ServerID` or `_data.key.server_id`. `_data` is documented as "may be changed anytime". Isolate this logic in one engine-aware helper.
10. **Countries list is incomplete.** The docs say you can try other codes, so allow free-text ISO codes.
11. Picture URLs (`preview`, `picture`) point at the WhatsApp CDN (`mmg.whatsapp.net`). The docs do not say whether they expire or need auth. Cache the bytes locally and refetch the channel when a URL fails.
12. There is no endpoint to **update** a channel's name, description or picture, and none to list admins or subscribers.
13. Channel-related bugs fixed between 2025 and 2026 include link previews (2026.7.2), `reply_to` ignored (2026.8.2), delete message (2026.8.2 WEBJS, 2026.9.2 NOWEB), sending media (several), and the channel list (2025.8.1 NOWEB, 2026.3.3 WEBJS). **Behavior on older servers is unreliable.** Show the server version and recommend 2026.9.2 or later for channels.
14. **`config.ignore.channels=true`** (or the env default) makes channels silently empty: no events and no stored history on NOWEB/GOWS. The UI must detect this and explain it.

### Status
15. **"Who sees" (`contacts`):**
    - WEBJS ignores or does not support it, so the audience is whatever the phone's privacy settings say;
    - NOWEB requires **Store enabled**;
    - GOWS supports it;
    - WPP is not documented.
    - Omitting `contacts` means all contacts. Changelog 2024.11.4: "NOWEB – contacts list … is not required anymore".
16. **Delete status** works only on NOWEB and GOWS. It needs the status message ID: `key.id` from the send response, or the pre-generated ID.
    - `DeleteStatusRequest` also accepts `contacts`, and the docs say it "removes status from all contacts in the list".
    - Inferred: if you sent to a subset, pass the **same** contacts list on delete. This is not stated explicitly, so verify it.
17. **The status send response is untyped.** Parse it defensively.
    - For NOWEB and GOWS, generate the ID up front (S6) and send it as `id`, so the app always knows the ID.
    - For WEBJS and WPP, try `key.id`, then `id`, then `id._serialized` (heuristic).
18. **Bulk sends to 10K+ contacts:**
    - WEBJS chunks internally.
    - NOWEB chunks by 5,000 and **re-uploads media per chunk**.
    - GOWS chunks and reuses the upload. The status doc says 5,000 per chunk, but the GOWS engine doc and changelog 2026.5.1 say the **default is 500**, set by `WAHA_GOWS_STATUS_PARTICIPANTS_BATCH_SIZE`; lower it on gRPC timeouts. **The docs conflict here.**
    - The manual flow is: S6 for an ID, then `me` for your own ID, then contacts, then repeated sends in chunks of **256–512**, all with the **same `id`** and your own ID in the **first** chunk (to see the status and receive `message.ack`). Retry a failed chunk with the same chunk.
    - `contacts: null` makes the server use its default chunking.
19. **Media format rules:**
    - video must be mp4/libx264, voice must be OGG/Opus;
    - `convert` is **required** in the spec for voice and video;
    - WEBJS video needs the `:chrome` image.
20. **Field differences between docs and spec:**
    - Image and video statuses have **no `backgroundColor`** in the spec, although the docs video example shows one. Video has `caption`.
    - Voice has `backgroundColor` (required) and `convert` (required).
    - Text has `linkPreview` and `linkPreviewHighQuality`, which are not in the docs.
    - Follow the spec, and avoid sending unknown fields.
21. **`font`** values are undocumented. Expose a small numbered picker with a live preview, labeled "experimental".
22. **No "list statuses" endpoint.** Read from `chats/status%40broadcast/messages`.
    - NOWEB needs Store.
    - WhatsApp expires statuses after 24 hours, but the WAHA docs do not mention expiry or say whether the API filters expired items. Filter client-side by `timestamp > now-24h`.
    - `config.ignore.status=true` or `WAHA_SESSION_CONFIG_IGNORE_STATUS` causes **no events and no storage** (GOWS/NOWEB).
23. **Status view tracking is engine-dependent.** WEBJS has acks for status, and `_data.receipts` on get-message-by-ID. GOWS has "ignore status@broadcast for ack updates" (2025.11.1), which is ambiguous. Treat view counts as best-effort.
24. **Marking a status as seen** (sending a read receipt for someone else's status) is **not documented** in the status page. `POST /api/sendSeen` has a NOWEB-only `participant` field that might enable it with `chatId: status@broadcast`, but this is unverified. Do not promise "seen" sync to the phone.
25. **Media access:** `media.url` points at `/api/files/...` on the WAHA server, so fetch it with `X-Api-Key`. See the API-keys research for media-only keys (`POST /api/keys/media`). With `downloadMedia=false`, `hasMedia` can be true while `media` is absent.
26. **Large uploads are base64 JSON.** There is no multipart upload in this slice. The docs do not state a server body-size limit, so stream-encode files and warn on files of tens of MB or more.
27. The status ID format is `{fromMe}_status@broadcast_{ID}_{author}`. Group a contact's statuses by author.
    - Normalize `@lid` and `@c.us` for the same person (`merge=true` on the chats API merges LID and phone chats).
    - **Do not show `status@broadcast` as a normal chat** in the unified inbox.

---

## 7. UI/UX recommendations for the desktop app

### 7.1 Information architecture
- Mirror WhatsApp Desktop: next to **Chats**, add an **Updates** area per session, plus a unified "All sessions" view.
  - **Status strip** at the top: contacts with recent statuses, unseen ring first, then seen.
  - **Channels list** below: followed and owned channels with unread badges.
  - **Discover** sub-tab for channel search.
- In the **unified inbox**:
  - **exclude `status@broadcast`** entirely;
  - show **`@newsletter`** chats only behind a filter chip ("Channels"), off by default, so high-volume channels do not flood the inbox;
  - give channel rows a megaphone badge, a verified tick and a role chip.
- Session-scoped by design. Every channel and status action needs a session, so in "All sessions" mode show a session pill and avatar on each item, and ask for a session when posting.

### 7.2 Channels screens
- **Channel list item:**
  - avatar (`preview` first, upgrade to `picture`);
  - name and verified badge;
  - role chip (Owner / Admin / Follower);
  - subscriber count formatted as 12.3K;
  - last post snippet and time;
  - mute icon.
- **Channel view:**
  - feed-style layout: centered cards, no bubbles from the left or right;
  - per-post reaction chips and views (from C5 polling, optional);
  - a **read-only footer** for followers ("Only admins can post"), with Follow/Unfollow and Mute buttons;
  - a composer for Owner/Admin with text, image, video, voice and an experimental poll;
  - edit and delete on your own posts (engine-gated);
  - reply (`reply_to` works since 2026.8.2).
- **Channel info drawer:**
  - picture, name, description, invite link with copy button, invite QR code generated locally;
  - subscriber count, role;
  - actions: Mute/Unmute, Follow/Unfollow, Delete (owner only, with typed-name confirmation);
  - each action shows only if the engine supports it, otherwise it is disabled with the tooltip "Not supported by {ENGINE} engine".
- **Discover:**
  - a search box (debounced 300 ms, calls C11);
  - view tabs from C12 (e.g. "Explore");
  - category chips from C14;
  - country multi-select from C13 that also accepts free ISO codes;
  - a grid of cards with infinite scroll using `endCursor`;
  - clicking a card opens a **preview panel** that calls C5 (`limit` around 20–50, `downloadMedia=false`, lazy-loading media on demand), with a Follow button.
  - On WPP, hide the by-view tab.
- **"Open channel link"**, triggered by pasting a `whatsapp.com/channel/...` URL anywhere (global paste handler or command palette): parse the code, run C3, show the preview panel, then offer Follow.
- **Create channel** wizard with name (required), description and picture (local file sent as base64, or a URL). Show it only on WPP, NOWEB and GOWS. After success, open the new channel and offer to copy the invite link.
- **Insights (P2):** for owned channels, poll C5 on demand (manual refresh) and show views and reactions per post with a small sparkline. Never auto-poll aggressively, because it adds WhatsApp traffic and ban risk.

### 7.3 Status screens
- **Viewer:**
  - full-window story player with segmented progress bars and auto-advance (text 5 s, image 5 s, video and voice at their own length);
  - arrow-key and space navigation, Esc to close;
  - poster name, avatar and relative time; caption overlay;
  - text statuses rendered with `backgroundColor` and an approximate font;
  - a reply box that sends a DM to the poster's chat (sending is normal chat messaging).
  - "Seen" state is **local-only** (see gotcha 24).
- **My status composer** with tabs:
  - **Text:** a live preview card, a background color picker (WhatsApp presets plus custom hex), a font picker (numbered, experimental), and a link-preview toggle.
  - **Photo:** drag-drop or paste, with caption.
  - **Video:** caption, and auto `convert: true` unless the file is already mp4/h264. Optionally probe locally with ffprobe if available, or let the server convert.
  - **Voice:** record from the mic or pick a file, background color, auto-convert.
- **Audience selector** ("who sees"):
  - "My contacts" (default, `contacts` omitted) or "Only share with…" (searchable multi-select from `GET /api/contacts/all`, with saved audience presets stored locally).
  - Disabled with an explanation on WEBJS. On NOWEB, show a hint if Store is disabled.
- **My statuses** list:
  - each item shows thumbnail, time, audience size and view count (from `message.ack` READ/PLAYED where supported, labeled "best-effort");
  - a **Delete** action on NOWEB and GOWS (sends the same `contacts` list);
  - the app records `{session, id, type, contacts, sentAt}` in its local DB at send time, because the API has no "my statuses" listing with metadata.
- **Bulk sender** (P2), for audiences over about 1,000 or on errors:
  - a wizard runs the manual flow: S6 for an ID, `me`, then chunks of 256–512 with your own ID first;
  - progress bar, pause and resume, a per-chunk retry button and an error log;
  - NOWEB and GOWS only.

### 7.4 Cross-cutting
- **Capability map.** A single static table keyed by `(engine, serverVersion)` (section 5) drives enable and disable states. Unknown ("?") cells stay enabled, with an "Experimental on {ENGINE}" hint and good error toasts.
- **Ignore-config banner.** When the session config, or the server env default, has `ignore.status` or `ignore.channels` set to true, the Updates area shows an inline banner: "Status events are ignored for this session. Enable in Session settings." The banner links to the session editor (PUT `/api/sessions/{session}` with `config.ignore`).
- **Media pipeline:**
  - fetch `/api/files/*` with the API key;
  - store media in a content-addressed disk cache;
  - generate thumbnails in Rust;
  - send local files as base64 `BinaryFile`, with a size warning.
- **ID utilities** (shared module):
  - chat type classification (`@c.us`, `@lid`, `@g.us`, `@newsletter`, `status@broadcast`, other `@broadcast`);
  - `%40` encoding;
  - invite-code parsing;
  - status author extraction;
  - channel server-ID extraction (engine-aware).
- **Realtime.** Route WebSocket `message` / `message.any` events by chat type:
  - `@newsletter` goes to the channel store;
  - `status@broadcast` goes to the status store;
  - everything else goes to the inbox.
  - Apply `message.ack` events to the status store for view counts.

---

## 8. Suggested priorities

- **P0 (MVP: session manager + multi-session chat):**
  - chat-ID classification and routing, so status stays out of the inbox and channels sit behind a filter, with correct read-only rendering for `@newsletter` chats (C1 for roles, C15, events);
  - capability-map plumbing that includes these rows;
  - ignore-config awareness.
- **P1:**
  - my channels list and info;
  - channel feed read, plus posting for OWNER/ADMIN;
  - follow/unfollow and mute/unmute;
  - Discover (search + preview);
  - create channel;
  - status viewer;
  - status composer (text/image/video/voice);
  - audience picker;
  - delete status;
  - reactions and poll votes in channels;
  - edit and delete channel posts.
- **P2:**
  - delete channel;
  - channel insights (preview polling);
  - status view tracking;
  - bulk chunked status sender;
  - channel polls (experimental);
  - media pre-convert endpoints as a separate tool.
