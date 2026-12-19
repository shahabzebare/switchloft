-- Schema v7 (spec M2-03b): the sessions the app deleted on their server.
--
-- A Delete removes a session's row and everything stored under its name. An
-- event that was already on its way, such as a message on the socket, would
-- store rows under the name again: rows no session shows, and that the next
-- account of the name would take over. So the Delete leaves a row here, and
-- whoever stores what such an event brings checks it in the same write. The
-- row goes when a session of that name is stored again, with its server, and
-- when the app starts again: no late event outlives the app.

CREATE TABLE deleted_sessions (
    server_id  TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    name       TEXT    NOT NULL,                 -- the session's name in WAHA
    deleted_at INTEGER NOT NULL,                 -- when the Delete was stored: Unix milliseconds, by this computer's clock
    PRIMARY KEY (server_id, name)
) STRICT;
