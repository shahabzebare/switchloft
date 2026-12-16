-- Schema v4 (spec M1-15, R3): sessions.status_at.
--
-- When WAHA sent the stored status, by the server's clock: the timestamp of
-- the session.status event. An older event is ignored. NULL when the time
-- isn't known, because the status came from a list of sessions.

ALTER TABLE sessions ADD COLUMN status_at INTEGER; -- Unix milliseconds, not seconds
