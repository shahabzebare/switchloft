-- Schema v11 (spec M3-06e): where a message sorts among its chat's messages
-- of its second.
--
-- A chat's messages sort by (ts, ord, pk). A row that the socket, gap-fill,
-- the first sync or a head refresh stores has ord 0, so the rows of one
-- second sort by pk, newest last, as before. History comes from WAHA newest
-- first, so a row that a history page stores of a second the store already
-- has some of is older than those, in WAHA's order: it gets an ord under
-- every stored row of its chat's second, and the rows of one page keep
-- WAHA's order among themselves. So a cursor handed out inside a second
-- never hides what a later page stores of it.
--
-- Every stored row gets 0: the order of every chat stays as it was.

ALTER TABLE messages ADD COLUMN ord INTEGER NOT NULL DEFAULT 0 CHECK (ord <= 0);

DROP INDEX messages_by_chat_ts;
CREATE INDEX messages_by_chat_order ON messages (server_id, session, chat_id, ts, ord);
