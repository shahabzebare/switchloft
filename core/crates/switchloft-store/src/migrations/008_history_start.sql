-- Schema v8 (spec M3-06, R6): chats.history_start_reached.
--
-- Whether paging back through a chat reached its first message: WAHA sent
-- fewer older messages than were asked for. History paging asks for nothing
-- older from then on. A chat stored before this migration hasn't reached it.

ALTER TABLE chats ADD COLUMN history_start_reached INTEGER NOT NULL DEFAULT 0
    CHECK (history_start_reached IN (0, 1));
