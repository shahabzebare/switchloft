# WAHA research: Sending messages

Slice: every outbound message type and message action (text, media, voice, video, sticker, link
preview, location, vCard, poll, poll vote, list, buttons, event message, reply, forward, reaction,
star, edit, delete, pin, seen/read, typing/presence, mentions), media formats and conversion, chat ID
and message ID formats, limits, and the events a client needs to track what it sent.

Sources (read in full):

- `docs/how-to/send-messages` (about 180k chars including base64 sample blobs)
- `docs/how-to/event-message`
- `docs/how-to/polls`
- OpenAPI spec **WAHA 2026.10.1**: every operation tagged `📤 Chatting`, `🖼️ Media` and `📅 Events`,
  plus the message-level operations under `💬 Chats` (edit, delete, pin, unpin, read) and
  `POST /api/{session}/presence`.
- Cross-checked against: `docs/how-to/engines`, `docs/how-to/events`, `docs/how-to/chats`,
  `docs/how-to/presence`, `docs/how-to/channels`, `docs/how-to/security`, `docs/how-to/waha-plus`,
  `docs/overview/how-to-avoid-blocking`, `docs/engines/gows`, `docs/overview/changelog`.

**Checked against WAHA 2026.11.1** on 2026-12-16: the OpenAPI document and the changelog,
plus `docs/how-to/send-messages`. New for this slice, and nothing was removed: `POST /api/sendSeen`
takes a `type`, `read` (default) or `played`. `played` is for voice messages, video notes and
view-once media, needs `messageIds`, and is sent after a `read`.

**Checked against WAHA 2026.12.1** on 2026-12-30: the OpenAPI document and the changelog. The document didn't change for this slice. The changelog adds, without a document change yet: `mentions: ["all"]` to mention everyone in a group (#2445), PIX payment messages (GOWS), and on WEBJS `PUT /api/reaction` returns the reaction's message id and fails when the message isn't found.

---

## 1. Overview

- Every send is a **JSON** request with `X-Api-Key` (or `?x-api-key=`) auth. **No multipart upload
  exists anywhere in the spec.** Media goes either as `file.url` (a URL the WAHA *server* downloads)
  or `file.data` (base64 in the JSON body).
- There are two URL styles:
  - **Legacy "flat" endpoints** (`/api/sendText`, `/api/sendImage`, `/api/reaction` and so on) take
    the session in the **body**: `"session": "default"`.
  - **Session-scoped endpoints** (`/api/{session}/events`, `/api/{session}/chats/{chatId}/messages/{messageId}`,
    `/api/{session}/media/convert/*`, `/api/{session}/presence`, `/api/{session}/new-message-id`)
    take the session in the **path**.
- Responses are inconsistent. Only `sendText`, `forwardMessage` and `POST /{session}/events`
  declare a typed `WAMessage` response. Most others declare `{type: object}` or no content at all.
  Treat the HTTP response as a hint, and treat the WebSocket/webhook events (`message.any`,
  `message.ack`) as the source of truth.
- **Plus/Core: since WAHA 2026.6.1 everything that was Plus-only (multimedia messages, unlimited
  sessions, all storages, security) is in Core.** For WAHA 2026.10.1 none of the features below are
  plan-gated. Older servers (before 2026.6.1) running the Core image could not send media; see
  section 10.
- Engine support varies a lot (WEBJS, WPP, GOWS, NOWEB). The desktop app needs a per-engine
  capability matrix (section 4).

---

## 2. Conventions every request shares

### 2.1 Common body fields

```json
{ "session": "default", "chatId": "12132132130@c.us", "file": { ... }, "reply_to": "false_...", "mentions": ["..."] }
```

- `session` (string, required in the schema, default `"default"`): the session name the message is
  sent from. Always send it explicitly.
- `chatId` (string, required): see 2.2.
- `reply_to` (string): the full ID of the message to quote. The docs say "reply_to is available in
  all messages". In the schema it exists on sendText, sendImage, sendFile, sendVoice, sendVideo,
  sendSticker, send/link-custom-preview, sendList, sendPoll, sendLocation, sendContactVcard and
  `/{session}/events`. It is **not** on forwardMessage, reaction, star or sendPollVote.
  `send/buttons/reply` uses **`replyTo`** (camelCase) instead.
- `mentions` (string[]): exists on sendText, sendImage, sendFile, sendVideo and edit message (also
  on deprecated `/api/reply`). It is **not** on sendVoice, sendSticker, sendLocation, sendPoll or
  sendContactVcard.
- `id` (string, optional, default null): a **pre-generated message ID** (e.g. `"BBBBBBBBBBBBBBBBB"`).
  It exists on sendText, forwardMessage, sendPoll, sendLocation, sendContactVcard (and deprecated
  reply and sendLinkPreview). It is **not** on sendImage, sendFile, sendVoice, sendVideo or
  sendSticker. The changelog (2026.4.3) says "NOWEB, GOWS - Provide message ID in send request".
  `GET /api/{session}/new-message-id` returns `{ "id": "BBBBBBBBBBBBBBBBB" }`.

### 2.2 chatId formats

| Format | Meaning |
|---|---|
| `12132132131@c.us` | User account: international phone number without `+`, plus `@c.us` |
| `123123123@lid` | Hidden user ID ("LID"). Every user has a regular ID and a hidden one (introduced with Communities) |
| `12312312123133@g.us` | Group |
| `12312312123133@newsletter` | Channel (newsletter) |
| `status@broadcast` | Status (stories), sent through the separate `/api/{session}/status/*` endpoints |
| `123123123@s.whatsapp.net` | Appears only inside `_data` for GOWS/NOWEB. **Convert it to `@c.us`; never use it as a chatId when sending** |

Notes:

- `sendList` docs say chatId "must be one of: `phone`, `phone@c.us`, `{number}@lid`", which implies
  a bare phone number is accepted there. The docs don't say whether other endpoints accept a bare
  number. Always normalise to `@c.us` client-side.
- Brazilian numbers (registered before 2012): get the real chatId from the `chatId` field of the
  check-exists response (`GET /api/contacts/check-exists`; `GET /api/checkNumberStatus` is
  deprecated), or install the Phone Numbers app (`🧩 Apps: Phone Numbers`, with Brazil, Argentina
  and Mexico variants). Since 2026.8.1 the check-exists result has a `pn` field because `chatId` can
  be an `@lid`.
- `@lid` and `@c.us` chats for the same person can be merged in reads (`merge=true` query param on
  message reads). Several 2026 fixes concern sending to `@lid` (e.g. "strip device part from LID JID",
  2026.4.1).

### 2.3 Message ID format

- Full ("serialized") ID: `{fromMe}_{chatId}_{messageId}[_{participant}]`
  - DM: `false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA` (received) or `true_11111111111@c.us_AAAA...` (sent)
  - Group: `false_11111111111@g.us_AAAAAAAAAAAAAAAAAAAA_33333333333@c.us` (participant suffix; may be `@lid`)
- Raw ID: `AAAAAAAAAAAAAAAAAAAA` / `3EB0965B123D06E0B70741`. GOWS and NOWEB accept the plain ID in
  some places: `GET /chats/{chatId}/messages/{id}`, `GET /chats/all/messages/{rawId}`, and
  `pollMessageId` on GOWS.
- `message.edited.editedMessageId` and `message.revoked.revokedMessageId` carry **only the raw ID**
  (no chat prefix). The local store must index messages by raw ID as well as full ID.
- **Path params must URL-encode `@` as `%40`**, for example
  `PUT /api/default/chats/123%40c.us/messages/true_123%40c.us_AAA`.

### 2.4 The `file` object (media)

The schema uses `oneOf` (RemoteFile | BinaryFile):

```json
// by URL: the WAHA server downloads it
{ "mimetype": "image/jpeg", "filename": "photo.jpg", "url": "https://example.com/photo.jpg" }
// inline base64
{ "mimetype": "image/jpeg", "filename": "photo.jpg", "data": "<base64>" }
```

- `mimetype` is required. `filename` is optional for image/file/sticker, but **required in the
  schema for video (both variants) and for VoiceBinaryFile**. VoiceRemoteFile has no `filename`.
- For a desktop client, `url` only works if the URL can be reached **from the WAHA server**. Local
  files must go as `data` (base64, about 33% overhead).
- No maximum file or body size is documented anywhere in the docs or spec.

### 2.5 Auth and key scopes

- Header `X-Api-Key: <key>` or query `?x-api-key=` (since 2026.4.3). The only security scheme in the
  spec is `api_key` (header `X-Api-Key`).
- Session-scoped keys can have `actions` scopes. The **`send`** scope (default true) is "Send
  messages and manage session entities (groups, labels, channels, contacts, profile)". A key with
  `send: false` cannot use anything in this slice. The app should detect this and switch the
  composer to read-only.

---

## 3. Endpoint table

Legend: Engines = WEBJS / WPP / GOWS / NOWEB support per the docs' feature tables. "all" = all four.
No endpoint is Plus-only on 2026.10.1. Status codes are the spec's success codes.

### 3.1 Sending messages (tag 📤 Chatting, 📅 Events)

| Method | Path | Purpose | Key body fields (`*` = required) | Engines | Success / response |
|---|---|---|---|---|---|
| POST | `/api/sendText` | Text message (with auto link preview) | `session*`, `chatId*`, `text*`, `reply_to`, `mentions[]`, `linkPreview` (default **true**), `linkPreviewHighQuality` (default false), `id` | all | 201 `WAMessage` |
| POST | `/api/sendImage` | Image with caption | `session*`, `chatId*`, `file*` (url\|data), `caption`, `reply_to`, `mentions[]` | all | 201 object (untyped) |
| POST | `/api/sendFile` | Document/attachment | `session*`, `chatId*`, `file*`, `caption`, `reply_to`, `mentions[]` | all | 201 object (untyped) |
| POST | `/api/sendVoice` | Voice note (PTT) | `session*`, `chatId*`, `file*` (Voice*File), `convert*` (bool), `reply_to` | all | 201 object (untyped) |
| POST | `/api/sendVideo` | Video, or round video note | `session*`, `chatId*`, `file*` (Video*File, filename required), `convert*`, `asNote`, `caption`, `reply_to`, `mentions[]` | all (WEBJS needs `:chrome` image) | 201 (no content declared) |
| POST | `/api/sendSticker` | Sticker (WebP only, no conversion) | `session*`, `chatId*`, `file*` (`image/webp`), `reply_to` | all (added 2026.8.2) | 201 (no content declared) |
| POST | `/api/send/link-custom-preview` | Text with a custom-built link preview | `session*`, `chatId*`, `text*` (must contain `preview.url`), `preview*` {`url*`,`title*`,`description*`,`image` {url\|data}}, `linkPreviewHighQuality` (default **true**), `reply_to` | GOWS, NOWEB | 201 object |
| POST | `/api/sendLocation` | Static location pin | `session*`, `chatId*`, `latitude*` (number), `longitude*` (number), `title*`, `reply_to`, `id` | all | 201 object |
| POST | `/api/sendContactVcard` | One or more contact cards | `session*`, `chatId*`, `contacts*[]` (each `{vcard}` or `{fullName*, phoneNumber*, organization, whatsappId}`), `reply_to`, `id` | all | 201 (no content) |
| POST | `/api/sendPoll` | Poll | `session*`, `chatId*`, `poll*` {`name*` (max 255), `options*[]` (each max 100), `multipleAnswers*`}, `reply_to`, `id` | all | 201 (no content declared; docs show `{id, ...}`) |
| POST | `/api/sendPollVote` | Vote on a poll | `session*`, `chatId*`, `pollMessageId*`, `votes*` (option strings), `pollServerId` (channels only) | WEBJS, GOWS | 201 (no content) |
| POST | `/api/{session}/events` | Event (calendar invite) message | `chatId*`, `event*` {`name*`, `startTime*` (unix s), `endTime`, `description`, `location` {`name*`}, `extraGuestsAllowed`}, `reply_to` | **GOWS only** | 201 `WAMessage` |
| POST | `/api/sendList` | Interactive list (DM only, fragile) | `session*`, `chatId*`, `message*` {`title*`, `button*`, `sections*[]` {`title*`, `rows*[]` {`title*`,`rowId*`,`description`}}, `description`, `footer`}, `reply_to` | GOWS, NOWEB | 201 object |
| POST | `/api/sendButtons` | **DEPRECATED, does not work** | `chatId*`, `header*`, `headerImage`, `body*`, `footer*`, `buttons*[]` {`type*` reply\|url\|call\|copy, `text*`, `id`, `url`, `phoneNumber`, `copyCode`} | none (deprecated) | 201 |
| POST | `/api/send/buttons/reply` | "Click" a button on an Official-Business-API button message | `session*`, `chatId*`, `selectedDisplayText*`, `selectedButtonID*`, `replyTo` | WEBJS only | 201 |
| POST | `/api/forwardMessage` | Forward an existing message to a chat | `session*`, `chatId*` (target), `messageId*` (full ID), `id` | WEBJS (note "#588"), WPP, NOWEB; GOWS not marked | 201 `WAMessage` |
| GET | `/api/{session}/new-message-id` | Pre-generate a message ID before sending | path `session` | changelog: used by NOWEB, GOWS | 200 `{id}` |

### 3.2 Message actions

| Method | Path | Purpose | Body / params | Engines | Success |
|---|---|---|---|---|---|
| PUT | `/api/reaction` | Add or replace an emoji reaction; `""` removes it | `session*`, `messageId*`, `reaction*` | all | 200 object |
| PUT | `/api/star` | Star / unstar | `session*`, `messageId*`, `chatId*`, `star*` (bool) | WEBJS, WPP, NOWEB (not GOWS) | 200 |
| PUT | `/api/{session}/chats/{chatId}/messages/{messageId}` | Edit text or a media caption | `text*`, `linkPreview` (default true), `linkPreviewHighQuality` (default false), `mentions[]` | all | 200 |
| DELETE | `/api/{session}/chats/{chatId}/messages/{messageId}` | Delete a message | path only | all | 200 |
| POST | `/api/{session}/chats/{chatId}/messages/{messageId}/pin` | Pin a message | `duration*` = 86400 (24h) \| 604800 (7d) \| 2592000 (30d) | WEBJS, NOWEB | 201 `{success:true}` |
| POST | `/api/{session}/chats/{chatId}/messages/{messageId}/unpin` | Unpin | none | WEBJS, NOWEB | 201 `{success:true}` |

### 3.3 Read receipts, typing, presence

| Method | Path | Purpose | Body / params | Engines | Success |
|---|---|---|---|---|---|
| POST | `/api/sendSeen` | Mark messages read (blue ticks) | `session*`, `chatId*`, `messageIds[]` (NOWEB, GOWS), `participant` (group messages; schema says NOWEB only), `messageId` (deprecated) | all | 201 object |
| POST | `/api/{session}/chats/{chatId}/messages/read` | Read all unread in a chat without IDs | query `messages` (count, latest first), `days` (default 7) | all (NOWEB needs Store) | 201 `{ids: string[]}` |
| POST | `/api/startTyping` | Show "typing..." | `session*`, `chatId*` | all | 201 |
| POST | `/api/stopTyping` | Clear typing | `session*`, `chatId*` | all | 201 |
| POST | `/api/{session}/presence` | Set presence | `presence*` = `online`\|`offline` (no chatId), `typing`\|`recording`\|`paused` (chatId required) | all | 201 |

### 3.4 Media conversion (tag 🖼️ Media)

| Method | Path | Purpose | Body | Engines | Response |
|---|---|---|---|---|---|
| POST | `/api/{session}/media/convert/voice` | Convert any audio to OGG/Opus | `{url}` or `{data}` (base64) | all | Depends on `Accept`: `application/json` gives `{mimetype:"audio/ogg; codecs=opus", data:"<base64>"}`; `audio/ogg; codecs=opus` gives the raw binary |
| POST | `/api/{session}/media/convert/video` | Convert any video to MP4 (libx264) | `{url}` or `{data}` | all | `application/json` gives `{mimetype:"video/mp4", data}`; `video/mp4` gives the raw binary |

### 3.5 Deprecated endpoints under 📤 Chatting (do not use)

| Method | Path | Replacement |
|---|---|---|
| GET | `/api/sendText?phone=&text=&session=` | POST `/api/sendText` |
| POST | `/api/reply` | `reply_to` on any send |
| POST | `/api/sendLinkPreview` (`url`, `title`) | `sendText` with `linkPreview`, or `send/link-custom-preview` |
| GET | `/api/messages` | `GET /api/{session}/chats/{chatId}/messages` (engines: WEBJS, WPP, NOWEB¹; not GOWS) |
| GET | `/api/checkNumberStatus` | `GET /api/contacts/check-exists` (response `{chatId, pn, numberExists}`) |
| POST | `/api/sendButtons` | Polls or text (buttons "do not work at the moment") |

---

## 4. Engine capability matrix (send slice)

Built from the docs' feature tables (send-messages, engines, polls, event-message, chats, events,
channels). Use it as the app's built-in default capability map.

| Capability | WEBJS | WPP | GOWS | NOWEB |
|---|---|---|---|---|
| sendText, sendSeen, edit, delete | yes | yes | yes | yes |
| sendImage / sendFile / sendVoice / sendVideo / sendSticker | yes (video needs `:chrome` image) | yes | yes | yes |
| sendLocation, sendContactVcard | yes | yes | yes | yes |
| reaction | yes | yes | yes | yes |
| star | yes | yes | **no** | yes |
| forwardMessage | yes (#588) | yes | **not marked** | yes |
| sendList | no | no | yes | yes |
| send/link-custom-preview | no | no | yes | yes |
| send/buttons/reply | yes | no | no | no |
| sendPoll | yes | yes | yes | yes |
| sendPollVote | yes | **no** | yes | **no** |
| Event message (`/{session}/events`) | no | no | **yes** | no |
| Pin / unpin message | yes | no | no | yes |
| Typing / presence | yes | yes | yes | yes |
| Read chat messages (`/messages/read`) | yes | yes | yes | yes (Store required) |
| media convert voice/video | yes | yes | yes | yes |
| Pre-generated `id` in send | not stated | not stated | yes (changelog) | yes (changelog) |
| Video note (`asNote`) | not stated | not stated | yes (2026.1.2) | yes |

Events:

| Event | WEBJS | WPP | NOWEB | GOWS |
|---|---|---|---|---|
| message, message.any, message.reaction, message.ack, message.edited, message.revoked | yes | yes | yes | yes |
| message.ack.group | dedicated event since 2025.12.2 (engine table not given) | | | |
| message.waiting | yes | no | no | no |
| poll.vote | yes | yes | yes | yes |
| poll.vote.failed | yes | no | yes | yes |
| event.response, event.response.failed | no | no | no | yes |
| presence.update | yes | yes | yes | yes |

Channels (`@newsletter`), per the channels table (WEBJS / WPP / NOWEB / GOWS): send Text, Image and
Video are supported on all engines. **Send Poll to channels is marked unsupported for every engine**,
but the changelog lists fixes for "sending polls to channels" on GOWS (2025.8.2) and NOWEB (2025.9.8).
See the gotchas.

---

## 5. Payload shapes the UI needs

### 5.1 Text, reply, mentions, link preview

```json
POST /api/sendText
{
  "session": "default",
  "chatId": "123@g.us",
  "text": "Hi @2132132130, see https://github.com/",
  "reply_to": "false_123@g.us_AAAAAAAAAAAAAAAAAAAA_2132132130@c.us",
  "mentions": ["2132132130@c.us"],
  "linkPreview": true,
  "linkPreviewHighQuality": false
}
```

- Mentions: "you MUST mention a number in the text as well in the format `@2132132130` **and**
  mention it in `mentions` in format `2132132130@c.us`."
- Mention everyone in a group: `"mentions": ["all"]` (since 2025.11.1; for media since 2025.11.2).
  Since 2026.1.2 `all` can be combined with other mentions. `@lid` mentions are supported directly
  (2026.1.2), and "remove @lid when mention it" (2026.1.3) suggests the text should contain
  `@<number>` without the `@lid` suffix. The exact rule is not spelled out.
- `linkPreviewHighQuality: true` "requires additional upload to WA servers".
- GOWS waits `WAHA_GOWS_LINK_PREVIEW_TIMEOUT` (default 10s) to fetch preview metadata. If the site is
  slower, **the message is sent without a preview**.

### 5.2 Custom link preview (GOWS, NOWEB)

```json
POST /api/send/link-custom-preview
{
  "session": "default", "chatId": "111@c.us",
  "text": "Check this out! https://github.com/",
  "linkPreviewHighQuality": true,
  "preview": {
    "url": "https://github.com/", "title": "Your Title",
    "description": "Check this out, this is a custom link preview!",
    "image": { "url": "https://.../waha.jpg" }   // or { "data": "<base64>" }
  }
}
```

Use it when auto-generation fails or the site is behind a captcha (Amazon example, issues #596 and #880).

### 5.3 Media

```json
POST /api/sendImage   { "session","chatId","file":{"mimetype":"image/jpeg","filename":"a.jpg","data":"..."},"caption":"...","reply_to":null,"mentions":null }
POST /api/sendFile    { "session","chatId","file":{"mimetype":"application/pdf","filename":"doc.pdf","url":"https://..."},"caption":"..." }
POST /api/sendVoice   { "session","chatId","file":{"mimetype":"audio/ogg; codecs=opus","url":"https://.../x.opus"},"convert":false }
POST /api/sendVideo   { "session","chatId","file":{"mimetype":"video/mp4","filename":"video.mp4","url":"..."},"caption":"...","asNote":false,"convert":false }
POST /api/sendSticker { "session","chatId","file":{"mimetype":"image/webp","url":"https://.../1.webp"} }
```

### 5.4 Location, vCard

```json
POST /api/sendLocation { "session","chatId":"111@c.us","latitude":38.8937255,"longitude":-77.0969763,"title":"Our office" }

POST /api/sendContactVcard
{ "session":"default","chatId":"79111111@c.us","contacts":[
   { "vcard":"BEGIN:VCARD\nVERSION:3.0\nFN:Jane Doe\nORG:Company Name;\nTEL;type=CELL;type=VOICE;waid=911111111111:+91 11111 11111\nEND:VCARD" },
   { "fullName":"John Doe","organization":"Company Name","phoneNumber":"+91 11111 11111","whatsappId":"911111111111" }
]}
```

- `whatsappId`: "DO NOT add + or @c.us".
- Raw vCard entries and structured entries can be mixed in one message.
- In *received* `WAMessage.location`, `latitude` and `longitude` are **strings** (`WALocation`), while
  sendLocation takes numbers. Received messages carry `vCards: string[]`.

### 5.5 Polls

```json
POST /api/sendPoll
{ "session":"default","chatId":"123@c.us",
  "poll":{ "name":"How are you?","options":["Awesome!","Good!","Not bad!"],"multipleAnswers":false } }
// response (docs): { "id": "true_321321321@c.us_83ACBAAAAAAAAAAAAAAAAAAAA", ... }

POST /api/sendPollVote
{ "session":"default","chatId":"11111111111@c.us",
  "pollMessageId":"false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA",   // GOWS: may be just the raw ID
  "pollServerId": null,                                           // channels only
  "votes":["Awesome!"] }
```

- Limits from the schema: `poll.name` maxLength 255, each option maxLength 100. Since 2026.9.1
  **empty or duplicate options return 400**. A maximum number of options is not documented.
- Save the returned `id` and the poll definition (question and options) locally. Votes refer to the
  poll by ID, and `poll.vote.failed` needs the definition to re-ask.
- Channel poll votes need `pollServerId`, found in `message.any` `_data.Info.ServerID` (GOWS) or
  `_data.key.server_id` (NOWEB). If omitted, the API "may look it up in the storage". The polls page
  then says "Not supported in WEBJS engine".

### 5.6 Event message (GOWS only)

```json
POST /api/{session}/events
{ "chatId":"123123@c.us","reply_to":null,
  "event":{ "name":"John's Nail Appointment","description":"...\n*bold*",
            "startTime":2063137000,"endTime":null,
            "location":{"name":"Luxe Nail Studio"},"extraGuestsAllowed":false } }
```

- `startTime` and `endTime` are **Unix seconds**. `description` supports `\n` and `*bold*`.
- Since 2026.10.1 the `event` field is validated (#2303).

### 5.7 List (GOWS, NOWEB; DM only)

```json
POST /api/sendList
{ "session":"default","chatId":"111@c.us","reply_to":null,
  "message":{ "title":"Simple Menu","description":"Please choose an option","footer":"Thank you!","button":"Choose",
    "sections":[{ "title":"Main","rows":[{"title":"Option 1","rowId":"option1","description":null}] }] } }
```

### 5.8 Buttons reply (WEBJS)

```json
POST /api/send/buttons/reply
{ "session":"default","chatId":"111@c.us","replyTo":"false_111@c.us_AAAA",
  "selectedDisplayText":"No","selectedButtonID":"button:id" }
```

Field sources from the incoming message: `payload.id`;
`payload._data.dynamicReplyButtons[i].buttonId`; `payload._data.dynamicReplyButtons[i].buttonText.displayText`.

### 5.9 Actions

```json
PUT  /api/reaction { "session":"default","messageId":"false_111@c.us_AAAA","reaction":"👍" }   // "" removes
PUT  /api/star     { "session":"default","messageId":"false_111@c.us_AAAA","chatId":"111@c.us","star":true }
POST /api/forwardMessage { "session":"default","chatId":"<target>","messageId":"false_111@c.us_AAAA" }
PUT  /api/{session}/chats/111%40c.us/messages/true_111%40c.us_AAA { "text":"Hello (edited)","linkPreview":true }
DELETE /api/{session}/chats/111%40c.us/messages/true_111%40c.us_AAA
POST /api/{session}/chats/{chatId}/messages/{messageId}/pin { "duration": 86400 }
```

### 5.10 Seen and typing

```json
POST /api/sendSeen { "session":"default","chatId":"111@c.us" }                                  // all unread
POST /api/sendSeen { "session":"default","chatId":"111@c.us","messageIds":["false_111@c.us_AAAA"] } // NOWEB, GOWS
POST /api/sendSeen { "session":"default","chatId":"111@g.us","messageIds":["false_111@c.us_AAAA_333@c.us"],"participant":"333@c.us" }
POST /api/{session}/chats/{chatId}/messages/read   ?messages=30&days=7   -> { "ids": [...] }
POST /api/startTyping { "session":"default","chatId":"111@c.us" }
POST /api/{session}/presence { "chatId":"111@c.us","presence":"recording" }
```

The docs describe sendSeen without IDs as: "Send seen (read a message) for all unread messages older
than 7 days (30 max for DM, 100 max for groups)". The wording is ambiguous; it most likely means
"within the last 7 days".

### 5.11 `WAMessage` (typed response of sendText, forwardMessage and events; same shape as `message.any`)

| Field | Type | Notes |
|---|---|---|
| `id` | string | full ID |
| `timestamp` | number | Unix seconds |
| `from`, `to` | string | |
| `fromMe` | bool | |
| `source` | `"api"` \| `"app"` | in events only, only for fromMe messages |
| `participant` | string | groups |
| `author` | string | groups |
| `body` | string | text or caption |
| `hasMedia` | bool | |
| `media` | `{url, mimetype, filename, s3?:{Bucket,Key}, error}` | `url` can be null if the server is configured not to download |
| `mediaUrl` | string | deprecated, use `media.url` |
| `ack` | -1..4 | see below |
| `ackName` | string | see below |
| `location` | `WALocation` {latitude, longitude (strings), live, name, address, url, description, thumbnail} | |
| `vCards` | string[] | |
| `replyTo` | `{id (raw), participant, body, hasMedia, media, _data}` | `replyTo.media` since 2026.4.1 |
| `_data` | object | raw engine data; "may be changed anytime" |

ACK values (`ack` / `ackName`): `-1 ERROR`, `0 PENDING`, `1 SERVER` (single grey tick), `2 DEVICE`
(double grey), `3 READ` (blue), `4 PLAYED` (voice/video played). Event payloads can also show
`ack: null, ackName: "UNKNOWN"`.

---

## 6. Media formats and conversion

| Type | Required format | Server-side conversion | Client-side fallback |
|---|---|---|---|
| Image (`sendImage`) | **JPEG** works best (`image/jpeg`, `.jpg`/`.jpeg` filename) | **None.** "There is no convert flag for images" | Convert PNG/WebP/HEIC to JPEG before sending (`ffmpeg -i input.png -q:v 2 output.jpg`). Alpha is dropped, so add a background first |
| Voice (`sendVoice`) | **OPUS in an OGG container** (`audio/ogg; codecs=opus`) | `convert: true` (ffmpeg on the server, per send) or `POST /{session}/media/convert/voice` (convert once, reuse) | `ffmpeg -i in.mp3 -c:a libopus -b:a 32k -ar 48000 -ac 1 out.opus` |
| Video (`sendVideo`) | **MP4 with libx264** (`video/mp4`) | `convert: true`, or `POST /{session}/media/convert/video` | `ffmpeg -i in.mp4 -c:v libx264 -map 0 -movflags +faststart out.mp4` (`-map 0 -movflags +faststart` is needed for thumbnail generation). GIF to MP4 conversion was fixed for GOWS/NOWEB in 2026.5.1 |
| Video note (`asNote: true`) | same as video | same | rendered as a round video |
| Sticker (`sendSticker`) | **WebP only**; "PNG and JPEG are not supported"; not converted | none | convert to WebP client-side |
| File (`sendFile`) | any mimetype, with filename | n/a | sent as a document, so quality is preserved |
| Link preview image | url or base64 | n/a | |

- `convert` is **required** (boolean) in the sendVoice and sendVideo schemas. The docs say "Default:
  false". Always send it explicitly.
- The convert endpoints exist "if you need to send voice to many chats (so it doesn't get converted
  every time with convert: true)". With `Accept: application/json` the response is
  `{mimetype, data}`; with `Accept: audio/ogg; codecs=opus` or `video/mp4` it is the binary.
- **WEBJS + video: use the `devlikeapro/waha:chrome` Docker image.** Plain Chromium lacks the codecs.

---

## 7. Events a sending client must consume

Delivered over WebSocket `/ws` or webhooks. The envelope is
`{id: "evt_<ulid>", timestamp (ms), session, engine, event, payload, me?, environment?, metadata?}`.

| Event | Why the sender cares | Payload essentials |
|---|---|---|
| `message.any` | Fires for **every** created message, including your own. Use it to reconcile optimistic bubbles | `WAMessage`. `source: "api"` when sent via WAHA API, `"app"` when sent from the phone or another device |
| `message.ack` | Tick updates for DMs | `{id, from, to, participant, fromMe, ack, ackName, _data}` |
| `message.ack.group` | Per-participant read/play receipts in groups | same body. `id` includes the participant suffix, e.g. `true_111@g.us_4CC..._9999@lid`. The docs' example JSON shows `"event": "message.ack"`; the spec enum has `message.ack.group`, so handle both |
| `message.reaction` | Reactions from anyone, including your own | `{id, from, fromMe, participant, to, timestamp, reaction: {text, messageId}}`. `text: ""` means removed. NOWEB: reactions come only here, not in `message`/`message.any` |
| `message.edited` | Edits by anyone | `WAMessage` plus `editedMessageId` (raw ID of the original). `id` is the edit-action message ID. `body` is the new text |
| `message.revoked` | Deletions by anyone | `{after: WAMessage, before: WAMessage\|null, revokedMessageId (raw), _data}`. `after.id` is the revoke-action ID |
| `message.waiting` | "Waiting for this message" (WEBJS) | `WAMessage`-like |
| `poll.vote` | Votes on **any** poll, not only yours. Use `poll.fromMe` to tell | `{vote: {id, to, from, fromMe, selectedOptions[], timestamp, participant?}, poll: {id, to, from, fromMe, participant?}}` |
| `poll.vote.failed` | WAHA could not decrypt a vote | same, `selectedOptions: []` |
| `event.response` (GOWS) | RSVP to an event message | WAMessage-like plus `eventCreationKey {id, to, from, fromMe}`, `eventResponse {response: GOING\|NOT_GOING\|MAYBE (schema also UNKNOWN), timestampMs, extraGuestCount (0/1)}` |
| `event.response.failed` (GOWS) | RSVP decrypt failed | same, `eventResponse: null`. The docs say to resend the event message |
| `presence.update` | Show the other side typing or recording | (presence slice) |
| `session.status` | `WORKING` with `data.reachoutTimelock` or `data.messageCapping` explains send failures 463 and 475 | see section 8 |

Matching rules:

- Poll votes for `multipleAnswers: true` are **cumulative snapshots** (`["First"]`, then
  `["First","Second"]`, and so on). Each click produces a new event, and events can arrive out of
  order, so keep the vote with the **highest `timestamp` per voter**. Compare timestamps as plain
  numbers: they are seconds today but "may be changed to milliseconds in the future" (the schema
  comment already says "Timestamp, ms").
- `poll.vote.failed`: reproduce it by sending a poll, stopping the session, starting it again, then
  voting. Cause: "WAHA does not have a proper storage system" for poll keys. Planned fix: local file
  storage, then remote storage. The recommendation is to handle it anyway: re-send the same question
  with an apology.
- `eventCreationKey.id` is in `{fromMe}_{chatId}_{messageId}` form **from the participant's
  perspective** (its fromMe/chatId are not yours). Parse out the raw `messageId` to find the event you
  sent.
- Edit and revoke events refer to the target by **raw** ID only.

---

## 8. Limits, account restrictions, anti-ban

- **Reachout Timelock** (GOWS, NOWEB, WEBJS): WhatsApp shadow-restricts messaging *new* contacts.
  Sends to new contacts fail with **"server returned error 463"**. The session stays `WORKING` with
  `data.reachoutTimelock {enforcementType, isActive, timeEnforcementEnds}`. "Do NOT restart, logout or
  re-pair." Existing chats still work. See also `GET /api/sessions/{session}/timelock`.
- **Message Capping**: a per-cycle quota on new-contact messaging. Once `CAPPED`, sends fail with
  **"server returned error 475"** until `cycleEnd`. `data.messageCapping {cappingStatus:
  FIRST_WARNING|SECOND_WARNING|CAPPED…, totalQuota, usedQuota, cycleStart, cycleEnd, mvStatus,
  oteStatus}`. See also `GET /api/sessions/{session}/capping`.
- WAHA "does NOT block any API calls" while timelocked or capped; WhatsApp enforces both server-side.
- Anti-blocking guidance (`how-to-avoid-blocking`): send seen first, then startTyping, wait a random
  interval based on message length, then stopTyping, then send. Use random 30–60 s gaps between
  messages to strangers. Being reported as spam 5–10 times can get the account banned.
- Presence: WAHA **does not send typing automatically**. Any request to WhatsApp marks the session
  online for `WAHA_PRESENCE_AUTO_ONLINE_DURATION_SECONDS` (default 90). "You need to send offline
  after all presence you send (WhatsApp doesn't send notifications to the device if a web client is
  active)." NOWEB also needs `markOnline: false` at session creation.
- Forward: "to another chat (that you chatted before, otherwise it may fail)".
- Pin durations are fixed to 24h, 7d or 30d.
- **Not documented anywhere**: maximum text length, caption length, file or body size, maximum poll
  options, edit or delete time windows, rate limits. The app must surface server errors rather than
  pre-validate against invented limits.

---

## 9. Channels and Status

- Channels (`@newsletter`): use the regular `sendText`, `sendImage` and `sendVideo` endpoints with a
  `@newsletter` chatId. Fixes worth knowing:
  - 2026.8.2: `reply_to` was silently ignored for channels on WEBJS and NOWEB (fixed).
  - 2026.9.2: NOWEB delete and edit of a media caption in channels (fixed).
  - 2026.2.2: NOWEB edit text in channels.
  - 2025.4.1: reactions to channels (GOWS, NOWEB).
- Status (`status@broadcast`) uses dedicated `/api/{session}/status/{text|image|voice|video|delete}`
  endpoints and `GET /api/{session}/status/new-message-id`. These belong to the Status slice.

---

## 10. Plan and version notes

- WAHA **2026.6.1+**: Plus is merged into Core, so all sending features are free. The OpenAPI used
  here is 2026.10.1.
- Older servers: "WAHA Core vs WAHA Plus (before 2026.6.1)": multimedia messages were Plus-only
  (`devlikeapro/waha-plus` image). The app should read `GET /api/server/version` (and the event
  `environment.tier`, e.g. `"CORE"`) and show a helpful message if a media send fails on an old Core
  server. The docs don't list the exact error such a server returns.
- Feature introduction dates that matter for capability detection: sendSticker 2026.8.2;
  new-message-id and `id` in requests 2026.4.3; `mentions:["all"]` 2025.11.1 (media 2025.11.2);
  sendList 2025.8.2; GOWS sendPollVote and sendLocation 2025.8.2; WEBJS polls 2025.12.2;
  `message.ack.group` 2025.12.2; convert flag and convert endpoints 2025.6.2; link-custom-preview
  2025.4.1; `messageIds` in sendSeen 2025.4.2; WEBJS sendContactVcard 2025.9.5; WEBJS buttons reply
  2026.8.1.

---

## 11. Gotchas and doc inconsistencies

1. **Reaction and star are `PUT`**, but the engine tables list them as `POST /api/reaction` and
   `POST /api/star`. The spec and the prose both say PUT.
2. **Event message docs disagree.** The send-messages page code samples use `title`, `location` as a
   string, and ISO date strings. The event-message page and the OpenAPI use `name`, `location: {name}`
   and Unix-seconds `startTime`/`endTime`. Follow the OpenAPI; the event field is validated since
   2026.10.1.
3. `sendPollVote.votes` is declared in the spec as **array of arrays of strings**, but the docs
   example is a flat `["Awesome!"]`. The spec looks like a generator artifact. Use the flat array and
   verify against a live server.
4. `MessagePoll.multipleAnswers` and the Voice/Video `mimetype`/`filename` are typed `object` in the
   spec, with boolean/string defaults. Serialize them as boolean and string.
5. The forwardMessage engine row reads "WEBJS ✔️ #588 | WPP ✔️ | GOWS (blank) | NOWEB ✔️". GOWS
   support is not confirmed, and #588 is an issue reference on WEBJS. WEBJS forward was fixed again in
   2026.9.2 (#2278). Gate the feature by engine and handle errors.
6. sendPollVote is marked for WEBJS and GOWS only, yet the polls page shows where to find the channel
   `server_id` in NOWEB payloads and then says "Not supported in WEBJS engine" (about channel votes).
   Treat NOWEB poll voting as unsupported unless a runtime check shows otherwise.
7. The channels table marks "Send messages - Poll" unsupported on every engine, but the changelog has
   GOWS (2025.8.2) and NOWEB (2025.9.8) fixes for sending polls to channels. This is unclear; allow it
   on GOWS/NOWEB behind error handling.
8. `message.ack.group` example JSON uses `"event": "message.ack"`. Accept both names, and use the
   participant suffix and `@g.us` to tell them apart.
9. `reply_to` (snake_case) in requests versus `replyTo` (camelCase) in `send/buttons/reply` and in the
   `WAMessage.replyTo` object.
10. `mentions` is not supported on voice, sticker, location, poll or vCard sends. Pre-generated `id`
    is not supported on image, file, voice, video or sticker sends (per the schema).
11. Only sendText, forwardMessage and events return a typed `WAMessage`. sendVideo, sendSticker,
    sendPoll, sendPollVote, sendContactVcard, star, startTyping and buttons/reply declare **no response
    body**. Others declare `{}`. Poll docs say the response contains `id`, which is needed to match
    votes. Decode leniently.
12. `sendSeen.participant` is described in the schema as "NOWEB engine only", while the docs say
    NOWEB and GOWS honour `messageIds` and need `participant` for group messages.
13. `sendSeen` without IDs reads "all unread messages older than 7 days (30 max for DM, 100 max for
    groups)". The phrasing is ambiguous; it most likely means within the last 7 days, capped at 30/100.
14. Delete (`DELETE …/messages/{id}`) is not documented as "for me" or "for everyone". It produces
    `message.revoked`, which suggests revoke-for-everyone, but this is unconfirmed. Edit and delete
    time windows are not documented.
15. Path params need `@` encoded as `%40`. Use a proper percent-encoder for `chatId` and `messageId`.
16. `file.url` is fetched by the **server**. Desktop `file://` paths or LAN URLs the server can't reach
    will fail. Use base64 `data` for local files. No body or file size limit is documented.
17. Images are never converted server-side, and stickers must be WebP. Convert on the client.
18. WEBJS video sending needs the `:chrome` image.
19. `@s.whatsapp.net` IDs appear in `_data` (GOWS/NOWEB). Never send to them; convert to `@c.us`.
20. Brazilian numbers: resolve via check-exists or the Phone Numbers app before starting a new chat.
21. The GOWS link preview fetch timeout (default 10 s) silently drops the preview. Offer the custom
    preview as a fallback on GOWS/NOWEB.
22. poll.vote timestamps may switch from seconds to ms. Store them as raw numbers, and only compare
    them within the same poll.
23. `poll.vote` is delivered for every poll in the account, not only polls sent from this app.
24. Buttons (`sendButtons`) are deprecated and "do not work at the moment". Lists "may stop working
    anytime" and are DM-only. Both recommend fallback to text or polls.
25. Errors 463 (timelock) and 475 (capping) are not session failures. Never auto-restart on them.
26. Send-scope keys: a session key with `actions.send=false` cannot send. Expect auth errors (the exact
    code is not documented).
27. The send-messages "Send File" URL example uses `mimetype: image/jpeg` with a `.mp4` URL. This is a
    docs sloppiness; send the real mimetype.

---

## 12. UI/UX recommendations for the desktop app

### 12.1 Architecture (Rust)

- **One typed client module per WAHA area**, with a `send` module that hides the two URL styles
  (session in body versus in path) behind `send_text(session, chat, opts)` and similar.
- **Lenient decoding**: use `serde` with `#[serde(default)]` and `Option<T>` everywhere. Keep `_data`
  as `serde_json::Value`, deserialized lazily or dropped. Accept `ack: null`.
- **Capability matrix** (section 4) keyed by `(engine, server_version)`, filled from session info and
  `GET /api/server/version`. Hide or disable unsupported actions with a tooltip naming the required
  engine instead of letting calls fail. Allow a runtime override when a call actually succeeds or
  returns 404/501.
- **Optimistic send pipeline**:
  1. On GOWS/NOWEB, call `GET /{session}/new-message-id` (or prefetch a small pool), then put the
     returned `id` in sendText, sendPoll, sendLocation, sendContactVcard and forward. The resulting
     full ID format is not documented; it is presumably `true_{chatId}_{id}`. Match on the raw-ID
     suffix.
  2. Insert a local bubble immediately with state `sending` (clock icon).
  3. Reconcile with the HTTP response `id` when present, otherwise with the `message.any` event
     (`fromMe: true`, `source: "api"`, same chat, nearest timestamp, same body or caption).
  4. Advance ticks from `message.ack`/`message.ack.group`. Failure (`ack:-1` or an HTTP error) gives a
     red "!" with **Retry** and **Copy text**.
- **Media upload path**: read the file in Rust and stream base64 encoding off the UI thread. Never pass
  multi-MB base64 strings through the WebView IPC. Show progress for encode plus upload. Warn above a
  configurable soft size, since the server limit is unknown.
- **Client-side media prep** in Rust (no ffmpeg dependency for the light build):
  - Images: decode PNG/WebP/HEIC/BMP and re-encode to JPEG, flattening alpha onto white, with the
    `image` crate. Offer "Send as file (original quality)" as a toggle, which uses sendFile.
  - Stickers: re-encode to WebP (P2).
  - Voice and video: rely on `convert: true` server-side by default (keeps the app light). An optional
    "pre-convert once" path via `/media/convert/*` for broadcast or forward-to-many.
- **Event store**: index messages by full ID **and** by raw ID so edits, revokes, reactions and poll
  votes (which carry raw IDs) can find their target.

### 12.2 Composer (per chat, per session)

- A session badge or colour in the composer header, so in the unified inbox it is always clear
  **which account** is sending. Optional "send as" switcher when the same contact exists in several
  sessions.
- Multiline input with WhatsApp formatting preview (`*bold*`, `_italic_`, `~strike~`, ```` ```mono``` ````).
  Enter to send, Shift+Enter for a newline.
- **Link preview chip** when a URL is detected, toggling `linkPreview`. An "HQ preview" option. On
  GOWS/NOWEB, if no preview arrived, offer "Edit preview…" to open a custom-preview form (title,
  description, image) that calls `send/link-custom-preview`.
- **Reply**: swipe or hover-click, then a quote bar above the composer, sending `reply_to` with the
  full ID. Clicking a rendered quote scrolls to the original.
- **Mentions** (groups): typing `@` opens participant autocomplete. Insert `@<number>` in the text and
  add the JID to `mentions`. Include an "@all / Everyone" entry that sends `mentions: ["all"]`.
  Disable mention autocomplete for voice and sticker sends.
- **Attachments**: paperclip menu (Photo/Video, Document, Contact, Location, Poll, Event (GOWS),
  Sticker (P2)), plus drag-and-drop and paste-from-clipboard (images become a JPEG). A multi-file
  preview tray with a per-item caption (each item is a separate send, done sequentially). A "video note"
  toggle for short square videos (`asNote`).
- **Voice notes**: hold-to-record mic button using the WebView MediaRecorder (Opus). Send with
  `convert: true` unless the recorder produced `audio/ogg; codecs=opus`. While recording, send
  presence `recording`, then `paused` on stop.
- **Typing indicator out**: debounced `startTyping` on keystrokes, `stopTyping`/`paused` after about
  3 s idle or on send. A setting "Go offline when idle" sends `offline` after inactivity so the phone
  keeps getting notifications (the docs recommend this).
- **Character and size hints** only where documented (poll question 255, options 100). Otherwise rely
  on server errors.

### 12.3 Message context menu

React (emoji bar with recent emojis; clicking your current reaction sends `""`), Reply, Forward
(multi-select target chats, sequential `forwardMessage` calls, with a hint that forwarding to a chat
you never chatted with may fail), Copy, Star (hidden on GOWS), Pin 24h/7d/30d (WEBJS/NOWEB), Edit (own
text or caption messages; inline edit in the bubble; mark the bubble "edited" on `message.edited`),
Delete (confirm dialog, render a "This message was deleted" tombstone on `message.revoked`), Info
(per-participant read receipts from `message.ack.group`; `_data.receipts` is also available on WEBJS
via get-message-by-id), Vote (polls).

### 12.4 Ticks and status

- Map `ack` to icons: -1 red "!", 0 clock, 1 one grey tick, 2 two grey ticks, 3 two blue ticks, 4 two
  blue ticks plus a "played" mic or camera icon for voice and video.
- Groups: aggregate `message.ack.group` per participant and show "Read by X of Y" in Info.

### 12.5 Read receipts in

- When a chat is opened and focused, call `POST /{session}/chats/{chatId}/messages/read`; it needs no
  IDs and returns the read IDs. On NOWEB/GOWS, use `sendSeen` with `messageIds` for precise marking.
- A per-session privacy setting "Don't send read receipts automatically" (manual "Mark as read").

### 12.6 Polls UI

- Creation dialog: question (255 chars), dynamic options (100 chars each, no empties or duplicates, to
  mirror the server 400 rule), and a "Allow multiple answers" toggle.
- Rendered poll card with live tallies built from `poll.vote` (latest snapshot per voter by
  timestamp) and a voter list per option.
- Vote buttons only where sendPollVote is supported (WEBJS, GOWS). Channel polls need `pollServerId`
  pulled from `_data`.
- `poll.vote.failed`: show "A vote couldn't be decrypted" with a one-click "Re-send poll" action.

### 12.7 Event message UI (GOWS)

Form with name, description (formatting), start and end date-time pickers (local time converted to
Unix seconds), location name, and an "extra guests allowed" toggle. The rendered card shows an RSVP
summary from `event.response` (Going / Maybe / Not going plus guests). On `event.response.failed`,
offer "Re-send event".

### 12.8 Safety and limits UX

- A banner per session when `session.status` WORKING carries `reachoutTimelock.isActive` ("New-contact
  messaging restricted until …") or `messageCapping` (warning or capped, with used/total and the reset
  date). Send errors 463 and 475 map to these banners, never to "session broken".
- An optional "human-like sending" mode for bulk or automation actions (seen, then typing, then random
  delay, then send; random 30–60 s gaps for new contacts). Off for normal interactive chat.
- New chat by phone number: normalize the number, call check-exists, use the returned `chatId` (and
  show "not on WhatsApp" if `numberExists:false`).

### 12.9 Things not to build

`sendButtons` (deprecated and broken), the deprecated GET sendText, `/api/reply`, `/api/sendLinkPreview`,
`/api/messages` and `/api/checkNumberStatus`. Lists and buttons-reply only as P2 "developer tools".

---

## 13. Priority mapping

| Feature | Priority |
|---|---|
| sendText with reply, link-preview toggle | P0 |
| Image, file and video attachments (base64 upload, JPEG conversion) | P0 |
| ACK ticks from message.any / message.ack / message.ack.group, plus optimistic send pipeline | P0 |
| Mark as read (chat read endpoint / sendSeen) | P0 |
| Typing indicator out (startTyping/stopTyping or presence) | P0 |
| Reactions (send, remove, render) | P0 |
| Edit and delete own messages (with edited/revoked event handling) | P0 |
| chatId/messageId normalization (`@c.us`/`@lid`/`@g.us`/`@newsletter`, `%40` encoding) | P0 |
| Engine capability gating | P0 |
| Voice notes (record, send with `convert:true`, recording presence) | P1 |
| Mentions, including @all | P1 |
| Forward (multi-target) | P1 |
| Polls: create, render votes, vote (WEBJS/GOWS) | P1 |
| Location send | P1 |
| Contact (vCard) send | P1 |
| Star (non-GOWS) | P1 |
| Pin / unpin (WEBJS/NOWEB) | P1 |
| Timelock and capping banners, check-exists new chat | P1 |
| Media convert endpoints (pre-convert for multi-send) | P2 |
| Custom link preview (GOWS/NOWEB) | P2 |
| Stickers (WebP) | P2 |
| Event message plus RSVP (GOWS) | P2 |
| Lists (GOWS/NOWEB), buttons reply (WEBJS) | P2 |
| Human-like / anti-ban send mode | P2 |
