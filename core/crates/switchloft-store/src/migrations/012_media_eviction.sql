-- Schema v12 (spec M3-12, R2): the media cache evicts the least recently
-- used files first, by `last_access_at`. Within one second, rows sort by
-- rowid, which every index entry ends with. The table itself is v1's.

CREATE INDEX media_by_last_access ON media (last_access_at);
