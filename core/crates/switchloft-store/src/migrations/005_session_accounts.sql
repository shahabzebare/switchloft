-- Schema v5 (spec M1-15b, R2): whose rows are stored under a session's name.
--
-- Chats, messages, aliases, contacts, groups, labels, queued sends and sync
-- positions are stored by server and session name. They outlive the session's
-- row, and a session can come back with another account. This table has one
-- row per account a session has had, whether the session still exists or not.
--
-- The rows of the account a session has now are under the session's name. The
-- rows of an earlier one are kept apart under a name no session can have:
-- char(1), then the pk of the account's row here. A query over more than one
-- session must leave those out (switchloft_store::repo::accounts).

CREATE TABLE session_accounts (
    pk        INTEGER PRIMARY KEY,
    server_id TEXT    NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    name      TEXT    NOT NULL,                  -- the session's name in WAHA
    session   TEXT    NOT NULL,                  -- what the session column of this account's rows holds
    pn        TEXT,                              -- the account's @c.us id
    lid       TEXT,                              -- the account's @lid id
    UNIQUE (server_id, session),
    CHECK (pn IS NOT NULL OR lid IS NOT NULL)
) STRICT;

-- What is stored already belongs to the account each session was last seen
-- with. WAHA documents me.id as a @c.us id. Anything else, and an id with a
-- device number, waits for the next me.
INSERT INTO session_accounts (server_id, name, session, pn, lid)
    SELECT server_id, name, name, me_id, me_lid FROM sessions
    WHERE me_id LIKE '%@c.us' AND me_id NOT LIKE '%:%';
