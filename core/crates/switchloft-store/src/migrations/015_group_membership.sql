-- Schema v15 (spec M3-22, R2, R8): a group's invite link, as GroupInfo has
-- it, and when this account stopped being a member (Unix seconds), from
-- `group.v2.leave` or its own `leave` in `group.v2.participants`. NULL while
-- it is a member, or before anything said otherwise.

ALTER TABLE groups ADD COLUMN invite TEXT;
ALTER TABLE groups ADD COLUMN left_at INTEGER; -- Unix seconds
