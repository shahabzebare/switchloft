-- Schema v9 (spec M3-06b, R1): where a chat's head refresh goes on.
--
-- Opening a chat pages its newest messages, newest first by offset, until a
-- page reaches the newest message that was stored when the refresh began, at
-- most ten pages a call. Each page is stored as it comes, so a refresh that
-- stops before it gets there (at the cap, on an error, cancelled, or when the
-- app quits) leaves a hole between the pages it stored and the older
-- messages. These columns say where the next call goes on, also after the
-- app starts again: head_newest is the time it pages towards (Unix seconds),
-- head_offset the offset of its next page. Both are NULL while no refresh of
-- the chat is cut short.

ALTER TABLE chats ADD COLUMN head_newest INTEGER;
ALTER TABLE chats ADD COLUMN head_offset INTEGER
    CHECK (head_offset >= 0 AND (head_newest IS NULL) = (head_offset IS NULL));
