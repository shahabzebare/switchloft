# WAHA research: Contacts, Groups, Labels and Profile

Sources: the docs pages `docs/how-to/contacts`, `docs/how-to/groups`, `docs/how-to/labels` and `docs/how-to/profile` (all read in full); the OpenAPI spec for **WAHA 2026.10.1** (tags `👤 Contacts`, `👥 Groups`, `🏷️ Labels`, `🆔 Profile`); and, for cross-checks, `docs/how-to/engines`, `docs/how-to/events`, `docs/how-to/sessions` (GOWS/NOWEB config), `docs/engines/noweb`, `docs/apps/phone-numbers`, `docs/how-to/waha-plus`, the changelog and the 2026.10 release blog.

**Checked against WAHA 2026.11.1** on 2026-12-16: the OpenAPI document and the changelog. The API of this slice didn't change, only the example ids (`@lid` instead of `@c.us`).

**Checked against WAHA 2026.12.1** on 2026-12-30: the OpenAPI document and the changelog. The API of this slice didn't change.

Engine abbreviations used below: **W** = WEBJS, **P** = WPP, **N** = NOWEB, **G** = GOWS.

---

## 1. Overview

This slice covers who you talk to (contacts and identity) and where you talk (groups), plus WhatsApp Business **labels** and your **own profile**:

- **Contacts:** list and paginate contacts, get one contact, check whether a phone number is on WhatsApp, read a contact's "about", get a profile picture URL, block and unblock, and save a contact to the phone's address book. There are also **LID APIs** that map the privacy identifiers WhatsApp now uses (`@lid`) to phone-number IDs (`@c.us`).
- **Groups:** full lifecycle (create, join by link with a preview, leave, delete), info (subject, description, picture), participants (v1 engine-specific, v2 normalized with roles and `pn`), admin promote and demote, invite links (get and revoke), five security settings, a join-request approval queue, and member tags (new in 2026.10). There are six `group.v2.*` webhook and WebSocket events.
- **Labels (WhatsApp Business):** label CRUD with a 20-color palette, chats by label, labels of a chat, and setting a chat's labels (the PUT replaces the whole set). There are four `label.*` events. WhatsApp's built-in chat lists (Unread, Favourites, Groups) come back next to labels.
- **Profile:** get your own id, name and picture; set your name, status ("About") and picture; delete your picture.
- **Communities:** there is **no** dedicated API. The only traces are `parentGroupId` and `requestMethod: "linked_group_join"` on join requests.

**Plus vs Core:** starting with **2026.6.1, every former WAHA Plus feature is part of WAHA Core** (one `devlikeapro/waha` image). None of the four slice pages marks any endpoint as Plus-only. For servers **older than 2026.6.1** the slice docs say nothing about Plus gating, so treat that as unknown and handle `4xx` errors gracefully.

---

## 2. Identifiers you must handle

| Suffix | Meaning | Notes |
|---|---|---|
| `123@c.us` | Phone-number (PN) based user id | Most endpoints also accept a bare phone number (`123`). |
| `123@lid` | Linked or Local ID: a privacy id that hides the phone number (large groups, usernames) | You can message a user by either the LID or the PN. In groups, participants are **usually `@lid`**. |
| `123@g.us` | Group id | |
| `123:45@s.whatsapp.net` | `me.jid` (your id with device number) | From `MeInfo` (session `me`). |

- Session `me` (`GET /api/sessions/{session}/me`, and the `me` field on every event envelope) contains `id`, `lid`, `jid` and `pushName`. You need it to detect **"is this participant me?"** and **"am I an admin?"** in `@lid` groups. `me.lid` arrived for G and N in 2025.8.2 and for W in 2026.7.1.
- **Path params containing `@` must be URL-encoded** (`123%40g.us`, `123%40lid`), or you can pass the bare number where the docs allow it (the lids endpoints).

### LID resolution sources (most reliable first)
1. Event and message payloads, where the engine fills in the phone number (for example, GOWS `_data.Info.SenderAlt` since 2026.8.1).
2. `GET /groups/{id}/participants/v2`: each participant has `id` (`@lid` or `@c.us`) plus an optional `pn` (filled in since 2026.8.1 "when available").
3. `GET /contacts/check-exists`: `chatId` can be `@lid`, and `pn` holds the phone id when known (GOWS since 2026.8.1).
4. `GET /{session}/lids/{lid}` and `GET /{session}/lids/pn/{phoneNumber}`: either returns `pn` / `lid` = `null` when unknown. GOWS resolves unknown LIDs with a server query (2026.8.1).
5. The docs' LID FAQ: "If you don't find a phone number by lid, you don't have the phone number in your contact list or you're not admin in the group." For groups where you are admin, try `POST /groups/refresh` (sparingly).

---

## 3. Endpoint reference

### 3.1 Contacts (`👤 Contacts`)

Note the **inconsistent shape**: the `/api/contacts/*` endpoints take `session` as a **query param** (or as a **body field** for block and unblock), while the newer endpoints use `/api/{session}/...`.

| Method | Path | Purpose | Key params / body | Response | Engines | Since |
|---|---|---|---|---|---|---|
| GET | `/api/contacts/all` | List all contacts | q: `session`*, `limit`, `offset`, `sortBy` = `id`\|`name`, `sortOrder` = `asc`\|`desc` | Array of contacts (**untyped in OpenAPI**; see the shape in §4.1) | W P N¹ G | — |
| GET | `/api/contacts` | Get a contact's basic info | q: `contactId`* (phone, `@c.us` or `@lid`), `session`* | Contact object (untyped). **Always returns a result, even for numbers not on WhatsApp.** | W P N¹ G | — |
| GET | `/api/{session}/contacts/{id}` | Same as above, session-in-path variant | path `id` | Contact (untyped) | not in the docs feature table (presumably as above) | 2026.3.1 |
| PUT | `/api/{session}/contacts/{chatId}` | **Create or update** a contact in the **phone's address book** (and WhatsApp) | path `chatId` (`@c.us`, `@lid` or a bare number); body `{firstName*, lastName*}` | `{success: bool}` | W N G (**not P**) | 2025.7.8 |
| GET | `/api/contacts/check-exists` | Is this phone number on WhatsApp? | q: `phone`*, `session`* | `{numberExists*: bool, chatId?: string, pn?: string\|null}` | W P N G | `pn` since 2026.8.1 (GOWS) |
| GET | `/api/contacts/about` | A contact's "About" text | q: `contactId`*, `session`* | `{about: string}`, or **null** when privacy forbids | **W P only** | — |
| GET | `/api/contacts/profile-picture` | A contact's profile picture URL | q: `contactId`*, `session`*, `refresh` (bool, default false) | `{profilePictureURL: string}`, or **null** when privacy forbids | W P N G | — |
| POST | `/api/contacts/block` | Block a contact | body `{contactId*, session*}` | 201 (no schema) | **W P only** | — |
| POST | `/api/contacts/unblock` | Unblock a contact | body `{contactId*, session*}` | 201 (no schema) | **W P only** | — |

¹ NOWEB requires the **store to be enabled** (`config.noweb.store.enabled=true`). On GOWS, `config.gows.storage.contacts=false` means "contacts API returns no data, no contact names in chats, no push name updates".

### 3.2 LIDs (tagged `👤 Contacts`)

| Method | Path | Purpose | Params | Response | Engines | Since |
|---|---|---|---|---|---|---|
| GET | `/api/{session}/lids` | All known LID↔PN pairs | q: `limit` (default 100), `offset` (default 0) | `[{lid, pn}]` | W P N¹ G | 2025.5.4 |
| GET | `/api/{session}/lids/count` | Number of known pairs | — | `{count}` | W P N¹ G | 2025.5.4 (NOWEB on PostgreSQL returned 500 before 2026.10.1) |
| GET | `/api/{session}/lids/{lid}` | PN for a LID | path `lid` (`123%40lid` or `123`) | `{lid, pn}` (`pn` may be null) | W P N¹ G | 2025.5.4 (GOWS returned your own number for some LIDs before 2026.10.1) |
| GET | `/api/{session}/lids/pn/{phoneNumber}` | LID for a PN | path `phoneNumber` (`123%40c.us` or `123`) | `{lid, pn}` (`lid` may be null) | W P N¹ G | 2025.5.4 |

### 3.3 Own profile (`🆔 Profile`)

| Method | Path | Purpose | Body | Response | Engines |
|---|---|---|---|---|---|
| GET | `/api/{session}/profile` | My profile | — | `MyProfile {id*, name*, picture*: string\|null}` (no about/status field) | W P N G |
| PUT | `/api/{session}/profile/name` | Set my push name | `{name*}` | `{success}` | W P N G (WEBJS fixed in 2026.9.2) |
| PUT | `/api/{session}/profile/status` | Set my "About" | `{status*}` | `{success}` | W P N G (GOWS fixed in 2026.10.1) |
| PUT | `/api/{session}/profile/picture` | Set my picture | `{file*: RemoteFile \| BinaryFile}` | `{success}` | W P N G |
| DELETE | `/api/{session}/profile/picture` | Remove my picture | — | `{success}` | W P N G |

### 3.4 Groups: lifecycle and listing (`👥 Groups`)

| Method | Path | Purpose | Params / body | Response | Engines | Notes |
|---|---|---|---|---|---|---|
| POST | `/api/{session}/groups` | Create a group | `{name*, participants*: [{id}]}` | 201 (untyped; engine-specific) | W P N G | WEBJS fixed in 2025.8.1 and 2026.9.2 |
| GET | `/api/{session}/groups` | List groups | q: `limit`, `offset`, `sortBy` = `id`\|`subject`, `sortOrder`, `exclude` = `participants` | Object/array, **engine-specific** | W P N G | Paginate to avoid timeouts. NOWEB may hit `rate-overlimit` unless the store is on. |
| GET | `/api/{session}/groups/count` | Number of groups | — | `{count}` | W P N G | |
| POST | `/api/{session}/groups/refresh` | Re-fetch groups from WA servers | — | 200 | not in the feature table | **Do not call often** (risk of rate-overlimit). Also populates LID mappings. |
| GET | `/api/{session}/groups/join-info` | Preview a group from an invite | q: `code`* (code or full `https://chat.whatsapp.com/...`, URL-encoded) | Engine-specific object | W P N G | |
| POST | `/api/{session}/groups/join` | Join by invite | `{code*}` (code or full URL) | `{id: "…@g.us"}` | W P N G | WEBJS fixed in 2026.9.1 |
| GET | `/api/{session}/groups/{id}` | Get one group | — | Untyped (engine-specific) | W P N G | |
| DELETE | `/api/{session}/groups/{id}` | Delete the group | — | 200 | **W P only** | |
| POST | `/api/{session}/groups/{id}/leave` | Leave the group | — | 200 | W P N G | |

### 3.5 Groups: info and picture

| Method | Path | Purpose | Body | Response | Engines |
|---|---|---|---|---|---|
| GET | `/api/{session}/groups/{id}/picture` | Group picture URL | q `refresh` (default false; 24 h cache) | `{url}` (url **may be null**) | W P N G |
| PUT | `/api/{session}/groups/{id}/picture` | Set the picture | `{file*: RemoteFile \| BinaryFile}` | `{success}` | W P N G |
| DELETE | `/api/{session}/groups/{id}/picture` | Remove the picture | — | `{success}` | W P N G |
| PUT | `/api/{session}/groups/{id}/subject` | Rename | `{subject*}` | `true`/`false` (false = no permission). Empty subject → **400** (since 2026.9.1) | W P N G |
| PUT | `/api/{session}/groups/{id}/description` | Set the description | `{description*}` | `true`/`false` | W P N G |

### 3.6 Groups: security settings

| Setting | GET/PUT path suffix | Body / response field | Meaning | Engines | Since |
|---|---|---|---|---|---|
| Edit group info | `/settings/security/info-admin-only` | `{adminsOnly: bool}` | true = only admins edit the title, description and photo | GET+PUT: W P N G | — |
| Send messages | `/settings/security/messages-admin-only` | `{adminsOnly: bool}` | true = only admins send (the inverse of `GroupInfo.membersCanSendMessages`) | GET+PUT: W P N G | — |
| Add members | `/settings/security/member-add-mode` | `{membersCanAddNewMember: bool}` | true = all members can add; false = admins only | GET+PUT: W P N G | 2026.7.2 |
| Approve new members | `/settings/security/membership-approval` | `{newMembersApprovalRequired: bool}` | true = admins must approve join requests | GET+PUT: W P N G | 2026.8.2 |
| Share history | `/settings/security/member-share-history-mode` | `{membersCanShareHistory: bool}` | true = all members can share history with new members | GET: W P N G; **PUT: W N G (not P)** | 2026.9.2 |

All paths are prefixed with `/api/{session}/groups/{id}`. A PUT "returns true if the setting was properly updated, false if the user does not have the necessary permissions". In OpenAPI, the PUTs for `membership-approval` and `member-share-history-mode` are typed as `boolean`, and the others are untyped.

### 3.7 Groups: participants, admins, invite, join requests, member tags

| Method | Path suffix (under `/api/{session}/groups/{id}`) | Purpose | Body | Response | Engines | Since |
|---|---|---|---|---|---|---|
| GET | `/participants` | Participants (v1) | — | **Engine-specific** | W P N G | — |
| GET | `/participants/v2` | Participants (normalized) | — | `[GroupParticipant {id*, pn?, role*}]` | all (not in the feature table, but documented) | 2025.11.1 |
| POST | `/participants/add` | Add members | `{participants*: [{id}]}` | 200 (untyped) | W P N G | |
| POST | `/participants/remove` | Remove members | same | 200 | W P N G | |
| POST | `/admin/promote` | Make admins | same | 200 | W P N G | |
| POST | `/admin/demote` | Revoke admin | same | 200 | W P N G | |
| GET | `/invite-code` | Current invite code | — | `string` | W P N G | WEBJS fixed in 2026.9.2 |
| POST | `/invite-code/revoke` | Revoke and generate a new code | — | `string` (the new code) | W P N G | |
| GET | `/participants/join-requests` | Pending join requests | — | `[GroupJoinRequest]` | W P N G | 2026.8.2 |
| POST | `/participants/join-requests/approve` | Approve | `{participants*: [{id}]}` | `[{requesterId, success, error?: number}]` | W P N G | 2026.8.2 |
| POST | `/participants/join-requests/reject` | Reject | same | same | W P N G | 2026.8.2 |
| GET | `/participants/v2/tags` | Member tags (only members with a tag) | — | `[GroupParticipantTag]` | **W N G (not P)** | 2026.10.1 |
| GET | `/participants/v2/tags/{participantId}` | One member's tag | path `participantId` (usually `@lid`) | `GroupParticipantTag` (tag null if none) | W N G | 2026.10.1 |
| GET | `/participants/v2/tags/my` | My tag | — | `GroupParticipantTag` | W N G | 2026.10.1 |
| PUT | `/participants/v2/tags/my` | Set or remove my tag | `{tag*: string\|null}` (2–30 characters, none of `@ # $ % / ~ \`; empty or null removes it) | `boolean` | W N G | 2026.10.1 |

### 3.8 Labels (`🏷️ Labels`, WhatsApp Business)

| Method | Path | Purpose | Body | Response | Engines |
|---|---|---|---|---|---|
| GET | `/api/{session}/labels` | All labels and built-in lists | — | `[Label]` (sorted by id since 2026.10.1) | W P N G |
| POST | `/api/{session}/labels` | Create | `LabelBody {name* (max 100), color?, colorHex?}` | 201 `Label` | W P N G |
| PUT | `/api/{session}/labels/{labelId}` | Update | `LabelBody` | `Label` | W P N G (WEBJS fixed in 2026.10.1) |
| DELETE | `/api/{session}/labels/{labelId}` | Delete | — | `{}` | W P N G (WEBJS fixed in 2026.10.1) |
| GET | `/api/{session}/labels/{labelId}/chats` | Chats with this label | — | **Engine-specific chat objects** (like the Chats API) | W P N G |
| GET | `/api/{session}/labels/chats/{chatId}` | Labels on a chat | — | `[Label]` | W P N G |
| PUT | `/api/{session}/labels/chats/{chatId}` | **Replace** a chat's labels | `{labels*: [{id}]}` (`[]` removes all) | 200 (untyped) | W P N G |

(The docs feature table writes the last two paths with a trailing `/`. OpenAPI has no trailing slash, so the client should use the OpenAPI form.)

---

## 4. Payload shapes a UI needs

### 4.1 Contact (from the docs; OpenAPI leaves it untyped)
```json
{
  "id": "11231231231@c.us",
  "number": "11231231231",
  "name": "Contact Name",       // name saved in your address book
  "pushname": "Pushname",       // name the user set themselves
  "shortName": "Shortname",
  "isMe": true,
  "isGroup": false,
  "isWAContact": true,
  "isMyContact": true,
  "isBlocked": false
}
```
Treat every field except `id` as optional, because responses are engine-specific. Note that the OpenAPI schema `Contact` (`fullName`, `organization`, `phoneNumber`, `whatsappId`, `vcard`) is the **vCard message** contact. It is **not** the contacts API response.

### 4.2 check-exists
```json
{ "numberExists": true, "chatId": "23423462304912@lid", "pn": "123123123@c.us" }
```
`chatId` is undefined when the number does not exist. `pn` "can be null when only a @lid chatId is known".

### 4.3 LidToPhoneNumber
`{ "lid": "123@lid" | null, "pn": "456@c.us" | null }`

### 4.4 MyProfile
`{ "id": "111@c.us", "name": "My Name", "picture": "https://pps.whatsapp.net/..." | null }`

### 4.5 File upload (profile and group picture): `ProfilePictureRequest`
```json
{ "file": { "mimetype": "image/jpeg", "url": "https://…" } }            // RemoteFile: mimetype*, url*, filename?
{ "file": { "mimetype": "image/jpeg", "data": "<base64>", "filename": "a.jpg" } }  // BinaryFile: mimetype*, data*, filename?
```
The doc examples omit `mimetype`, but OpenAPI marks it **required**, so always send it. A desktop app will normally use the BinaryFile (base64) form.

### 4.6 Groups
```jsonc
// CreateGroupRequest
{ "name": "Group name", "participants": [ { "id": "123@c.us" } ] }
// ParticipantsRequest (add/remove/promote/demote/approve/reject)
{ "participants": [ { "id": "123@c.us" } ] }
// GroupParticipant (participants/v2 and event payloads)
{ "id": "123@lid", "pn": "123@c.us", "role": "left|participant|admin|superadmin" }
// GroupJoinRequest
{ "requesterId": "123@lid", "requesterPn": "123@c.us"|null, "addedById": null, "parentGroupId": null,
  "requestMethod": "invite_link|linked_group_join|non_admin_add"|null, "timestamp": 1666943582 }
// GroupJoinRequestResult
{ "requesterId": "123@c.us", "success": true, "error": 404 }
// GroupParticipantTag
{ "id": "123@lid", "tag": "Manager"|null, "timestamp": 1666943582|null }
// GroupInfo (used in group.v2.join)
{ "id", "subject", "description", "invite": "https://chat.whatsapp.com/…",
  "membersCanAddNewMember", "membersCanSendMessages", "newMembersApprovalRequired", "participants": [GroupParticipant] }
```

### 4.7 Labels
```jsonc
// Label
{ "id": "1", "name": "New Client", "color": 1, "colorHex": "#64c4ff", "type": 5, "isActive": true }
// LabelBody (create/update): name* plus color OR colorHex
{ "name": "New Client", "color": 1 }
// SetLabelsRequest
{ "labels": [ { "id": "1" } ] }
```

**Label `type` (WhatsApp ListType):** `5` CUSTOM (user label), `4` PREDEFINED (template label: "New customer", "New order", …), `16` LEAD (the leads list), missing or `0` NONE (labels created before lists existed), and `1` UNREAD, `2` GROUPS, `3` FAVORITES "and others" for the built-in lists. `isActive: false` means the user turned that list off. Built-in lists can be **read and renamed, but chats cannot be added to them via the API**. **WPP does not return `type` or `isActive`.**

**Color palette (index → hex).** Prefer `color` over `colorHex`, because "the color–colorHex map may change":

| # | hex | # | hex | # | hex | # | hex |
|---|---|---|---|---|---|---|---|
| 0 | #ff9485 | 5 | #55ccb3 | 10 | #00d0e2 | 15 | #83e422 |
| 1 | #64c4ff | 6 | #ff9dff | 11 | #ffc5c7 | 16 | #ffaf04 |
| 2 | #ffd429 | 7 | #d3a91d | 12 | #93ceac | 17 | #b5ebff |
| 3 | #dfaef0 | 8 | #6d7cce | 13 | #f74848 | 18 | #9ba6ff |
| 4 | #99b6c1 | 9 | #d7e752 | 14 | #00a0f2 | 19 | #9368cf |

---

## 5. Events (webhooks and the `/ws` WebSocket)

Envelope (every event): `{ id (evt_ ULID), timestamp (ms), session, metadata?, engine, event, payload, me?: MeInfo, environment }`.

| Event | W | P | N | G | Payload | Meaning / notes |
|---|---|---|---|---|---|---|
| `group.v2.join` | ✔ | ✔ | ✔ | ✔ | `{group: GroupInfo, timestamp, _data}` | **You** joined or were added. The full group info is included. |
| `group.v2.leave` | ✔ | ✔ | ✔ | ✔ | `{group: {id}, timestamp, _data}` | **You** left or were removed. |
| `group.v2.participants` | ✔ | ✔ | ✔ | ✔ | `{type: join\|leave\|promote\|demote, group: {id}, participants: [GroupParticipant] (only the changed ones), timestamp, _data}` | Anyone's membership or role changed. **May duplicate** join and leave for your own id. An approved join request arrives here as `type: join`. |
| `group.v2.participants.join-request` | ✔* | ✔* | ✔ | ✔ | `{group: {id}, action: created\|rejected\|revoked, requesterId, requesterPn?, requestMethod?, timestamp, _data}` | *WEBJS and WPP emit **only `created`**. There is no "accepted" action. |
| `group.v2.participants.tag` | ✔ | — | ✔ | ✔ | `{group: {id}, participant: {id, pn?}, tag: string\|null, timestamp, _data}` | Tags set before the session was linked arrive with history sync **without** an event, so call GET tags for the current state. |
| `group.v2.update` | ✔ | ✔ | ✔ | ✔ | `{group: {id, …changed fields}, timestamp, _data}` | Partial patch ("may contain all fields in some engines"). Untyped object in OpenAPI. |
| `group.join` | ✔ | — | ✔ | — | engine-specific | **Deprecated**: use v2. |
| `group.leave` | ✔ | — | — | — | engine-specific | **Deprecated**: use v2. |
| `label.upsert` | — | — | ✔ | ✔ | `Label` | Label created or updated. |
| `label.deleted` | — | — | ✔ | ✔ | `Label` (name may be `""`) | |
| `label.chat.added` | — | ✔ | ✔ | ✔ | `{labelId, chatId, label: Label\|null}` | `label` can be **null right after the QR scan**. |
| `label.chat.deleted` | — | ✔ | ✔ | ✔ | `{labelId, chatId, label: Label\|null}` | |

**There are no contact or profile events** (nothing like `contact.update` or `profile.update`). Contact names, avatars, abouts and your own profile change silently, so the app must refetch them (on demand or on a TTL). `presence.update` belongs to the Presence slice.

---

## 6. Engine and plan limitations (summary)

| Capability | W | P | N | G |
|---|---|---|---|---|
| Contacts list/get, LIDs | ✔ | ✔ | ✔ (store required) | ✔ (needs `storage.contacts` ≠ false) |
| Update/save contact | ✔ | ✗ | ✔ | ✔ |
| Contact "about" | ✔ | ✔ | ✗ | ✗ |
| Block / unblock | ✔ | ✔ | ✗ | ✗ |
| Delete group | ✔ | ✔ | ✗ | ✗ |
| PUT member-share-history-mode | ✔ | ✗ | ✔ | ✔ |
| Member tags API and event | ✔ | ✗ | ✔ | ✔ |
| Join-request `rejected`/`revoked` events | ✗ | ✗ | ✔ | ✔ |
| Label `type`/`isActive` fields | ✔ | ✗ | ✔ | ✔ |
| `label.upsert` / `label.deleted` events | ✗ | ✗ | ✔ | ✔ |
| `label.chat.added` / `label.chat.deleted` events | ✗ | ✔ | ✔ | ✔ |
| Everything else in this slice | ✔ | ✔ | ✔ | ✔ |

- **Plus:** nothing in this slice is Plus-only on 2026.6.1+ (Plus was merged into Core). The `environment.tier` field still exists in event envelopes (example `"PLUS"`).
- **Labels need a WhatsApp Business account** ("available in WhatsApp Business"). The docs do not say what the API returns for a personal account (perhaps only the built-in lists). Detect this at runtime.
- **GOWS storage flags** (`config.gows.storage.{groups,labels,contacts,chats,…}`) can disable the local stores. If an operator turns them off, the related APIs return nothing.

### Feature → minimum server version (from the changelog)
| Feature | Version |
|---|---|
| LID API | 2025.5.4 (GOWS labels: 2025.5.4) |
| Update contact (PUT) | 2025.7.8 |
| `participants/v2` | 2025.11.1 |
| `GET /api/{session}/contacts/{id}` | 2026.3.1 |
| Plus merged into Core | 2026.6.1 |
| `member-add-mode` | 2026.7.2 |
| `me.lid` on WEBJS | 2026.7.1 |
| check-exists `pn`, participant `pn` for `@lid`, GOWS server-side LID lookup | 2026.8.1 |
| `membership-approval`, join-requests API and event | 2026.8.2 |
| `member-share-history-mode` | 2026.9.2 |
| Member tags and the tag event; label `type`/`isActive`; label name max 100; WEBJS label update/delete fixes; GOWS label sync fix | 2026.10.1 |

Use `GET /api/server/version` (or `environment.version` on events) to gate features.

---

## 7. Gotchas (be careful)

1. **Untyped and engine-specific responses:** `GET /groups`, `GET /groups/{id}`, `GET /groups/join-info`, `GET /groups/{id}/participants` (v1), `GET /labels/{id}/chats`, `GET /contacts/all`, `GET /contacts`, create group, and the add/remove/promote/demote responses. Parse these as loose JSON with per-engine adapters. Prefer `participants/v2` for members.
2. **Three different picture field names:** contacts use `profilePictureURL`, groups and chats use `url`, and the profile uses `picture`. Any of them can be **null** (privacy, or no photo).
3. **`refresh=true`** on contact and group pictures bypasses the **24 h server cache** and can trigger **`rate-overlimit`**. Never call it automatically.
4. **`POST /groups/refresh`** can cause rate-overlimit. Expose it only as a manual troubleshooting action.
5. **NOWEB:** contacts and LIDs only work with the store enabled. `GET /groups` may rate-overlimit without the store.
6. **`/contacts/check-exists` may return a `@lid` chatId.** Use `pn` when you need the phone. **Brazilian numbers** (9th digit): always run check-exists before messaging a new number, or enable the Phone Numbers app. Replying to the `chatId` of an incoming message is fine.
7. **About:** WEBJS and WPP only, and it returns null when privacy hides it. **Block/unblock:** WEBJS and WPP only. **There is no "list blocked contacts" endpoint.** The only signal is the contact's `isBlocked` field.
8. **Saving a contact is best-effort.** It writes to the **phone's address book**. It "may not work if you have many WhatsApp apps on the same phone", and you "may need a few requests a few seconds apart". The docs also say "WhatsApp Web does not support adding contacts", while OpenAPI says "Create or update contact". This contradiction is unresolved. Not available on WPP.
9. **Mutations can fail softly:** subject, description and settings PUTs return `false` (not an HTTP error) when you lack permission. Check the body. An empty subject returns 400.
10. **Setting semantics are inverted:** `messages-admin-only.adminsOnly = true` ⇔ `GroupInfo.membersCanSendMessages = false`. For `member-add-mode`, `membersCanAddNewMember = true` means **everyone** can add.
11. **The invite code endpoint returns a plain string** (the docs say to build `https://chat.whatsapp.com/{code}`), while `GroupInfo.invite` is already a full URL. Normalize both. Whether the string can already be a full URL on some engines is **unclear**.
12. **Join requests:** `requesterId` may be `@lid`. The docs' approve and reject examples use `@c.us` ids, and the docs never say which id form to send. Use `requesterId` as-is and fall back to `requesterPn` on failure. Results are per item (`success` and `error` code).
13. **`group.v2.update` is a partial patch.** `group.v2.participants` may duplicate join and leave events for you. Do not double-count.
14. **Deprecated** `group.join` and `group.leave` carry engine-specific payloads. Ignore them.
15. **`PUT /labels/chats/{chatId}` replaces the full set.** Always send the complete desired list, or you will remove labels.
16. **Built-in lists** (Unread, Groups, Favourites, …) come back from `GET /labels`. They have no usable chat assignment through the API. WPP lacks `type`, so on WPP you cannot tell lists from labels.
17. **Label events are incomplete on WEBJS** (none at all) and on WPP (no upsert/delete). Poll as a fallback.
18. **The docs contradict themselves on `sortOrder`:** the docs say `desc` = "A-Z", while OpenAPI says desc = "Z => A, New first". Verify against a real server.
19. **`GET /profile` has no about/status field**, so you cannot read back your own current About through the profile API. Possibly `GET /contacts/about?contactId=<me>` works on W/P; this is unverified.
20. **There is no communities API**. Only `parentGroupId` and `linked_group_join` hint at communities.
21. **Path encoding:** `@` must be `%40` in path segments (lids, groups, labels/chats).
22. **Recent features and recent fixes:** member tags, join requests, several settings and many WEBJS group and label fixes landed in 2026.7–2026.10. Older servers will 404 or misbehave, so gate on the server version.
23. **The Phone Numbers app** resolves numbers for group operations using **local tiers only** (no WhatsApp lookup), so adding a never-seen number to a group may still need check-exists first.

---

## 8. Desktop app recommendations (UI/UX and architecture)

### 8.1 Core (Rust) services this slice needs
- **Capability matrix:** compute `(engine from session, server version)` to get feature flags (block, about, delete group, member tags, share-history PUT, label events, …). The UI **hides** unsupported actions or shows them **disabled with a tooltip** ("Not supported by the NOWEB engine" or "Requires WAHA ≥ 2026.8.2").
- **Identity resolver (per session):** a canonical `Person { session, lid?, pn?, name?, pushname?, shortName?, avatar? }`. Inputs, in order of cheapness: message and event payloads → participants/v2 `pn` → check-exists → `/lids/{lid}` and `/lids/pn/{pn}`. Store it in local SQLite. Batch and **dedupe in-flight lookups**. Negative-cache nulls with a TTL (for example 6–24 h). Display-name precedence: saved `name` > `~pushname` (WhatsApp style for non-contacts) > formatted phone (from `pn`) > short LID.
- **Avatar pipeline:** lazy-load only for rows in view. Use a per-session concurrency cap (2–4) and a disk cache keyed by `(server, session, jid)` with a **24 h TTL** to match the server cache. Never use `refresh=true` automatically. Offer a manual "Refresh photo" with a cooldown. Draw deterministic initials avatars as the placeholder or null fallback. Whether WhatsApp CDN URLs (`pps.whatsapp.net`) expire is not documented, so download and cache the bytes instead of storing only the URL.
- **Request scheduler:** a per-session rate limiter with retry and backoff on `rate-overlimit`, and pagination helpers (`limit`/`offset`) for contacts, groups and lids. Use `exclude=participants` when listing groups.
- **Event reducer:** apply `group.v2.*` and `label.*` events to the local store as patches. Fall back to targeted refetches (participants/v2, GET labels) whenever an event is partial, or when the engine does not emit it (label events on WEBJS and WPP). Refetch when the window regains focus.
- **Tolerant models:** define serde structs for the typed schemas (`Label`, `GroupParticipant`, `GroupJoinRequest`, `GroupParticipantTag`, `MyProfile`, `WANumberExistResult`, `LidToPhoneNumber`, `Result`) with `Option<>` on nullable fields and `#[serde(flatten)] extra: Map<String, Value>`. For the engine-specific responses (groups list, group, join-info, contact), use `serde_json::Value` behind per-engine adapter functions that return normalized `GroupSummary` / `ContactSummary` structs.

### 8.2 Screens and flows
1. **New chat dialog (P0).** Phone input with a country picker and E.164 formatting. Debounce, call `check-exists`, and show "On WhatsApp ✓ / not found" with the avatar and name, then open the chat with the returned `chatId`. Add a hint for Brazilian numbers. The same component doubles as the "Add participants" picker.
2. **Contacts directory (P0, per session or unified).** A virtualized list loaded page by page (`limit=200`, `sortBy=name`). Search locally. Filter chips: *My contacts* (`isMyContact`), *On WhatsApp* (`isWAContact`), *Blocked* (`isBlocked`). Hide `isGroup` and `isMe`. In the unified inbox, show a session badge on each row.
3. **Contact info drawer (P0 read, P1 actions).** Avatar, name and pushname, phone (`pn`), LID (in a copyable "Technical details" section), About (W/P only), labels (Business), and actions: Message, Block/Unblock (W/P), Save to phone (P2, marked "best-effort"). "Groups in common" can be computed locally from cached participants (P2).
4. **Group info drawer (P0 read, P1 admin).** Header with photo, subject and description, inline-editable when I am an admin (or `info-admin-only` is false). The participants list (participants/v2) shows role badges (Super admin, Admin), member tags (W/N/G) and a **"You"** marker (matched with `me.id`/`me.lid`), plus search. The admin context menu offers Promote, Demote, Remove and Message. "Add participants" opens the picker. The **invite link card** has Copy, Share, Revoke (with a confirmation) and a QR code rendered locally. The **Settings** section has five toggles with clear, human labels (write the copy so the inverted semantics are not confusing). A **Pending requests** section shows a count badge with Approve and Reject buttons for each request and in bulk, fed by `group.v2.participants.join-request`, with a polling fallback for rejected and revoked requests on W/P. The danger zone holds Leave group and Delete group (W/P only).
5. **Join via link (P1).** Paste a `chat.whatsapp.com/…` link. Call `join-info` to show a preview card (fields are engine-specific, so show what exists), then **Join**, then open the chat from the returned `{id}`. Also detect invite links inside messages and offer an inline "Preview & join".
6. **Create group wizard (P1).** Step 1 picks participants (contacts plus check-exists). Step 2 sets the name and an optional photo; the photo is applied after creation with `PUT picture`. Show the result per participant if the engine returns one.
7. **Labels (P1, Business only).** A sidebar section "Labels" with colored chips, where a click filters the unified inbox (`labels/{id}/chats`, or a local index kept in sync by events). Show label chips in chat list rows and in the chat header. The **Assign labels popover** uses checkboxes and always PUTs the **full set**. Exclude built-in lists (`type` 1/2/3/other non-user types) from assignment. Built-in lists may appear as read-only filters, but hide `isActive=false`. The **Label manager** dialog does create, rename, recolor (a 20-swatch palette using the `color` index) and delete (with a confirmation). Hide the whole Labels UI when the session returns no user labels or lists, and offer a hint like "Labels require WhatsApp Business".
8. **Profile editor (P0 view, P1 edit), inside the Session manager.** Each session card shows the avatar, name and number from `GET /profile` and `me`. The Edit dialog has the name, the About text (write-only: show the last value the app set, because the API cannot read it back), and a photo with a square crop and resize before the base64 upload (always send `mimetype`). It also has "Remove photo".
9. **LID inspector (P2, power users).** A searchable table from `/lids` with `/lids/count`, plus a single lookup box for LID → PN and PN → LID. It is useful for debugging "unknown number" participants.

### 8.3 Performance notes (the "very fast" goal)
- Never block the UI on these APIs. Render from the local SQLite cache first, then revalidate in the background (stale-while-revalidate).
- Avoid full scans. Paginate everything. Load group participants only when the drawer opens. Skip participants in list calls.
- Coalesce avatar and LID requests across the unified inbox, and cap concurrency per server, since all sessions share one WAHA host.

---

## 9. Priority summary
- **P0 (MVP):** identity and LID resolution; avatars (contact, group, own); the new-chat number check; the contacts directory; the own profile display; the groups list and count; the group info drawer (read-only: subject, description, picture, participants/v2 with roles); leave group; reducers for `group.v2.*` events.
- **P1:** group admin (add, remove, promote, demote; subject, description and picture; the 5 settings; invite link get and revoke); create group; join by link with a preview; the join-request queue; refresh groups (troubleshooting); contact About, block and unblock (W/P); own profile edit; Labels (list, filter, CRUD, assign, events and polling).
- **P2:** member tags; delete group (W/P); save contact to the phone; the LID inspector; groups in common; communities (no API today).

## 10. Open questions to verify against a live server
- The real response shapes of `GET /groups`, `GET /groups/{id}`, `join-info`, `contacts/all` and `labels/{id}/chats` for each engine (record fixtures).
- Which id form approve and reject expect for join requests whose requester is `@lid`-only.
- The `sortOrder` semantics (the docs and OpenAPI disagree).
- What `GET /labels` returns for a non-Business account.
- Whether `GET /invite-code` ever returns a full URL.
- Whether WhatsApp CDN picture URLs expire before the 24 h server cache does.
- Whether any of these endpoints were Plus-only on servers older than 2026.6.1.
