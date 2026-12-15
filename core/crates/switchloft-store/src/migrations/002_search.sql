-- Schema v2 (spec M1-11, Plan §4.5): full-text search over messages.
--
-- messages_fts is an external-content FTS5 index over message_search, a
-- side table with each message's normalized body and sender name. Rust
-- normalizes the text (switchloft_store::search::normalize_for_search)
-- before it is written here, and normalizes queries the same way. messages
-- keeps the body as WAHA sent it; keeping the normalized text beside it lets
-- the triggers and snippet() work without touching messages.
--
-- sender_name is kept raw, so a rebuild can recompute sender_norm.
--
-- Write message_search with INSERT ... ON CONFLICT DO UPDATE, never INSERT
-- OR REPLACE: REPLACE's implicit delete doesn't fire the delete trigger, and
-- messages_fts would keep the replaced row's words.

CREATE TABLE message_search (
    pk          INTEGER PRIMARY KEY REFERENCES messages (pk) ON DELETE CASCADE,
    sender_name TEXT,                            -- as ingest passed it; NULL when unknown
    body_norm   TEXT    NOT NULL DEFAULT '',     -- normalize_for_search(messages.body)
    sender_norm TEXT    NOT NULL DEFAULT ''      -- normalize_for_search(sender_name)
) STRICT;

CREATE VIRTUAL TABLE messages_fts USING fts5 (
    body_norm,
    sender_norm,
    content = 'message_search',
    content_rowid = 'pk',
    tokenize = 'unicode61 remove_diacritics 2'
);

-- Keep messages_fts in step with message_search. A delete must pass the
-- values that were indexed, which message_search still holds in old.*.
CREATE TRIGGER message_search_after_insert AFTER INSERT ON message_search BEGIN
    INSERT INTO messages_fts (rowid, body_norm, sender_norm)
        VALUES (new.pk, new.body_norm, new.sender_norm);
END;

CREATE TRIGGER message_search_after_delete AFTER DELETE ON message_search BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, body_norm, sender_norm)
        VALUES ('delete', old.pk, old.body_norm, old.sender_norm);
END;

CREATE TRIGGER message_search_after_update AFTER UPDATE ON message_search BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, body_norm, sender_norm)
        VALUES ('delete', old.pk, old.body_norm, old.sender_norm);
    INSERT INTO messages_fts (rowid, body_norm, sender_norm)
        VALUES (new.pk, new.body_norm, new.sender_norm);
END;
