-- Schema v10 (spec M3-07b): the messages a first sync didn't count.
--
-- A session's first sync (M3-06) runs while its socket is open. A message
-- that comes meanwhile can be stored first by a first-sync page, which
-- counts nothing as unread (M3-07, R3), and then come on the socket as a
-- copy of a stored row, which doesn't count either. So while the first sync
-- runs, each row it stores that would count if it came from the socket gets
-- a row here. When the message's socket copy comes, its row goes and the
-- message counts once. The end of the first sync deletes the rows of its
-- session that are left.
--
-- A row hangs off its message, by pk: it goes with the message, so with the
-- session's rows and with the server, and stays with the message when the
-- session's account changes or two chats of one person merge.

CREATE TABLE uncounted_messages (
    message_pk INTEGER PRIMARY KEY REFERENCES messages (pk) ON DELETE CASCADE
) STRICT;
