-- Schema v14 (spec M3-17, R3): when a chat's avatar was last fetched (Unix
-- seconds), also when it found no picture, so the next fetch waits 24 h.
-- NULL until the first fetch. `contacts` has had the column since v1.

ALTER TABLE chats ADD COLUMN avatar_fetched_at INTEGER; -- Unix seconds
