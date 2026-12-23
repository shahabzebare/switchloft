-- Schema v6 (spec M2-03, R1, R6 and R7): each session's status history, and
-- three more things WAHA says about a session.
--
-- The history has one row for each status a session went into, and when. A
-- row comes from a session.status event (`event`), from the last few changes
-- that an event lists in `statuses` (`statuses`), or from a change the app
-- saw without an event: the answer to a lifecycle request, or a list of
-- sessions (`local`). The same status at the same time is one row, so an
-- event that comes twice adds nothing. The app keeps the newest rows of each
-- session only. The rows go with their session's row.

CREATE TABLE session_status_history (
    pk        INTEGER PRIMARY KEY,               -- orders rows with the same ts_ms: the last stored is the newest
    server_id TEXT    NOT NULL,
    session   TEXT    NOT NULL,                  -- the session's name
    status    TEXT    NOT NULL,                  -- SessionStatus wire string
    ts_ms     INTEGER NOT NULL,                  -- Unix milliseconds, by the server's clock; by this computer's for local rows
    data_json TEXT,                              -- status.data, such as a GOWS reason as sent: never log it
    source    TEXT    NOT NULL CHECK (source IN ('event', 'statuses', 'local')),
    UNIQUE (server_id, session, status, ts_ms),
    FOREIGN KEY (server_id, session) REFERENCES sessions (server_id, name) ON DELETE CASCADE
) STRICT;

CREATE INDEX session_status_history_by_session_ts
    ON session_status_history (server_id, session, ts_ms, pk);

ALTER TABLE sessions ADD COLUMN me_jid TEXT;               -- the account's id with its device number
ALTER TABLE sessions ADD COLUMN assigned_worker TEXT;      -- the WAHA worker that runs the session
ALTER TABLE sessions ADD COLUMN me_restrictions_json TEXT; -- me.reachoutTimelock and me.messageCapping, in WAHA's shape
