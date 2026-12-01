-- Schema v1 (spec M1-10, Plan §4.5).
--
-- Every table is STRICT. Time columns hold INTEGER Unix seconds unless their
-- comment says otherwise; each one names its unit. Flag columns CHECK for 0
-- or 1, ack columns for the Ack codes, -1 to 4, and the columns read into a
-- narrower Rust type for that type's range (u32 unread counts, u8 color).
--
-- Deleting a server removes its cached data: every table with a server_id
-- references servers(id) ON DELETE CASCADE, and the rest cascade from those.
-- Child tables reference the server, not the session, so deleting a session
-- row keeps its cached chats and messages (open question on #30 and #35).
-- media is content-addressed and shared, so it has no server link.
--
-- Not here yet: messages_fts (M1-11, #31) and events_log (v1.0, #135).

CREATE TABLE servers (
    id             TEXT    NOT NULL PRIMARY KEY, -- ServerId: the 26-character ULID
    name           TEXT    NOT NULL,
    base_url       TEXT    NOT NULL,
    engine         TEXT    NOT NULL,             -- WEBJS, WPP, NOWEB, GOWS or UNKNOWN
    version        TEXT,                         -- WAHA CalVer as reported; NULL until known
    tier           TEXT    NOT NULL,             -- CORE, PLUS or UNKNOWN
    worker_id      TEXT,
    key_ref        TEXT,                         -- keychain entry id, never the key itself
    key_scope      TEXT,                         -- encoded by M1-14 (#34)
    tls_mode       TEXT,                         -- encoded by M1-14 (#34)
    ssh_profile_id TEXT,
    last_seen_at   INTEGER                       -- Unix seconds
) STRICT;

CREATE TABLE sessions (
    server_id        TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    name             TEXT    NOT NULL,
    status           TEXT    NOT NULL,           -- SessionStatus wire string
    status_data_json TEXT,                       -- status.data; can hold passkey challenge data: never log it
    me_id            TEXT,                       -- the account's @c.us id
    me_lid           TEXT,                       -- the account's @lid id
    me_pushname      TEXT,
    metadata_json    TEXT,                       -- free-form user data: never log it
    config_json      TEXT,                       -- can hold a proxy password and webhook HMAC keys: never log it
    config_hash      TEXT,
    color            INTEGER CHECK (color BETWEEN 0 AND 255), -- session color: palette index (M1-15 R11)
    last_activity_at INTEGER,                    -- Unix seconds
    PRIMARY KEY (server_id, name)
) STRICT;

CREATE TABLE chats (
    pk              INTEGER PRIMARY KEY,
    server_id       TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session         TEXT    NOT NULL,
    chat_id         TEXT    NOT NULL,            -- canonical ChatId
    kind            TEXT    NOT NULL,            -- contact, lid, group, newsletter, status or broadcast
    name            TEXT,
    avatar_media    TEXT,                        -- media.hash; no FK (media is shared and evicted)
    last_msg_pk     INTEGER,                     -- messages.pk; no FK
    last_ts         INTEGER NOT NULL DEFAULT 0,  -- Unix seconds; 0 until the chat has a message
    unread          INTEGER NOT NULL DEFAULT 0 CHECK (unread BETWEEN 0 AND 4294967295),
    unread_mentions INTEGER NOT NULL DEFAULT 0 CHECK (unread_mentions BETWEEN 0 AND 4294967295),
    archived        INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1)),
    pinned          INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
    muted_until     INTEGER,                     -- Unix seconds; NULL when not muted
    draft           TEXT,
    raw_json        TEXT,
    UNIQUE (server_id, session, chat_id)
) STRICT;

-- The unified inbox, newest first, then one session's chats.
CREATE INDEX chats_by_last_ts ON chats (last_ts, pk);
CREATE INDEX chats_by_session_last_ts ON chats (server_id, session, last_ts, pk);

CREATE TABLE chat_aliases (
    server_id TEXT NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session   TEXT NOT NULL,
    alias_id  TEXT NOT NULL,                     -- the other id of the same person (@lid or @c.us)
    chat_id   TEXT NOT NULL,                     -- the canonical chat id it maps to
    PRIMARY KEY (server_id, session, alias_id)
) STRICT;

CREATE INDEX chat_aliases_by_chat ON chat_aliases (server_id, session, chat_id);

CREATE TABLE messages (
    pk            INTEGER PRIMARY KEY,
    server_id     TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session       TEXT    NOT NULL,
    chat_id       TEXT    NOT NULL,              -- canonical ChatId
    msg_id        TEXT    NOT NULL,              -- full id, MessageId::canonical_string(); unique per session
    short_id      TEXT    NOT NULL,              -- the bare id that edits, revokes and replies use
    temp_id       TEXT,                          -- outbox.temp_id of an optimistic send
    from_me       INTEGER NOT NULL CHECK (from_me IN (0, 1)),
    sender_id     TEXT,
    ts            INTEGER NOT NULL,              -- Unix seconds
    kind          TEXT    NOT NULL,              -- set by ingest (M3-04, #67)
    body          TEXT,
    has_media     INTEGER NOT NULL DEFAULT 0 CHECK (has_media IN (0, 1)),
    media_hash    TEXT,                          -- media.hash; no FK
    quoted_msg_id TEXT,                          -- the quoted message's bare id
    quoted_body   TEXT,
    ack           INTEGER CHECK (ack BETWEEN -1 AND 4), -- Ack code; NULL when WAHA sends none
    edited_at     INTEGER,                       -- Unix seconds
    revoked       INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1)),
    source        TEXT,                          -- app or api
    extra_json    TEXT,                          -- poll, location or vCard
    raw_json      TEXT,
    UNIQUE (server_id, session, msg_id)
) STRICT;

CREATE INDEX messages_by_short_id ON messages (server_id, session, short_id);
CREATE INDEX messages_by_chat_ts ON messages (server_id, session, chat_id, ts, pk);

CREATE TABLE reactions (
    message_pk INTEGER NOT NULL REFERENCES messages (pk) ON DELETE CASCADE,
    sender_id  TEXT    NOT NULL,                 -- the reactor: participant, else from
    emoji      TEXT    NOT NULL,
    ts         INTEGER,                          -- Unix seconds
    PRIMARY KEY (message_pk, sender_id)
) STRICT;

CREATE TABLE receipts (
    message_pk  INTEGER NOT NULL REFERENCES messages (pk) ON DELETE CASCADE,
    participant TEXT    NOT NULL,
    ack         INTEGER NOT NULL CHECK (ack BETWEEN -1 AND 4), -- Ack code
    ts          INTEGER,                         -- Unix seconds
    PRIMARY KEY (message_pk, participant)
) STRICT;

CREATE TABLE contacts (
    server_id         TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session           TEXT    NOT NULL,
    id                TEXT    NOT NULL,
    lid               TEXT,
    pn                TEXT,
    name              TEXT,
    pushname          TEXT,
    is_my_contact     INTEGER NOT NULL DEFAULT 0 CHECK (is_my_contact IN (0, 1)),
    is_blocked        INTEGER NOT NULL DEFAULT 0 CHECK (is_blocked IN (0, 1)),
    avatar_media      TEXT,                       -- media.hash; no FK
    avatar_fetched_at INTEGER,                    -- Unix seconds
    PRIMARY KEY (server_id, session, id)
) STRICT;

CREATE TABLE groups (
    pk            INTEGER PRIMARY KEY,
    server_id     TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session       TEXT    NOT NULL,
    id            TEXT    NOT NULL,              -- the group's chat id (@g.us)
    subject       TEXT,
    description   TEXT,
    owner         TEXT,
    settings_json TEXT,
    fetched_at    INTEGER,                       -- Unix seconds
    UNIQUE (server_id, session, id)
) STRICT;

CREATE TABLE group_participants (
    group_pk       INTEGER NOT NULL REFERENCES groups (pk) ON DELETE CASCADE,
    participant_id TEXT    NOT NULL,
    pn             TEXT,
    role           TEXT,
    tag            TEXT,
    PRIMARY KEY (group_pk, participant_id)
) STRICT;

CREATE TABLE labels (
    pk        INTEGER PRIMARY KEY,
    server_id TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session   TEXT    NOT NULL,
    id        TEXT    NOT NULL,                  -- WAHA's label id
    name      TEXT,
    color     INTEGER,                           -- WAHA's palette number
    UNIQUE (server_id, session, id)
) STRICT;

CREATE TABLE chat_labels (
    chat_pk  INTEGER NOT NULL REFERENCES chats (pk) ON DELETE CASCADE,
    label_pk INTEGER NOT NULL REFERENCES labels (pk) ON DELETE CASCADE,
    PRIMARY KEY (chat_pk, label_pk)
) STRICT;

CREATE INDEX chat_labels_by_label ON chat_labels (label_pk);

CREATE TABLE media (
    hash           TEXT    NOT NULL PRIMARY KEY, -- content hash
    mime           TEXT,
    bytes          INTEGER,                      -- file size
    path           TEXT,                         -- the cached file
    width          INTEGER,
    height         INTEGER,
    duration_ms    INTEGER,                      -- milliseconds
    waveform       BLOB,
    source_url     TEXT,                         -- may be a presigned URL: never log it
    last_access_at INTEGER                       -- Unix seconds
) STRICT;

CREATE TABLE outbox (
    pk            INTEGER PRIMARY KEY,           -- queue order: sends go out in pk order
    temp_id       TEXT    NOT NULL UNIQUE,
    server_id     TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session       TEXT    NOT NULL,
    chat_id       TEXT    NOT NULL,
    kind          TEXT    NOT NULL,
    payload_json  TEXT    NOT NULL,
    file_path     TEXT,
    state         TEXT    NOT NULL,
    attempts      INTEGER NOT NULL DEFAULT 0,
    last_error    TEXT,                          -- stored scrubbed: never a key or a message body
    server_msg_id TEXT,
    created_at    INTEGER NOT NULL               -- Unix seconds
) STRICT;

CREATE INDEX outbox_by_session ON outbox (server_id, session, pk);

CREATE TABLE sync_state (
    server_id        TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    session          TEXT    NOT NULL,
    last_event_ts    INTEGER,                    -- Unix seconds (feeds filter.timestamp.gte)
    last_overview_at INTEGER,                    -- Unix seconds
    gap_fill_cursor  INTEGER,                    -- Unix seconds: the oldest message ts gap-fill reached
    PRIMARY KEY (server_id, session)
) STRICT;

CREATE TABLE settings (
    key        TEXT NOT NULL PRIMARY KEY,
    value_json TEXT NOT NULL
) STRICT;
