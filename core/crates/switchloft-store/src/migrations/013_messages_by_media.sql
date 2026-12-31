-- Schema v13 (spec M3-13, R6): clearing the media cache tells the UI of
-- each chat with a message whose file went, found by the file's hash.
-- Partial: only messages with a file are in it. The chat's key is in the
-- index too, so the lookup never reads a message's row.

CREATE INDEX messages_by_media_hash ON messages (media_hash, server_id, session, chat_id)
    WHERE media_hash IS NOT NULL;
