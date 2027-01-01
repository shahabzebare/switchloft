//! What sync asks WAHA (spec M3-06): the chat list, a chat's messages and
//! every chat's messages, through the REST client of the session's server's
//! socket (Plan §2: the UI never calls WAHA itself). The inbox marks a chat
//! read the same way (spec M3-08, R8; spec M3-18).
//!
//! Like ingest's fetches (spec M3-05, R9), a call holds the servers only
//! while it looks up the client, never while it waits for the answer, and a
//! server is asked at most [`FETCHES_PER_SERVER`] things at once.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use waha_api::{ApiError, ChatSummary, MessagesQuery, SeenMessages, WahaClient};
use waha_types::{ChatId, ServerId, SessionKey, WaMessage};

use crate::servers::WeakServers;
use crate::sync::ingest::FETCHES_PER_SERVER;

/// What a call to WAHA comes back with.
pub(crate) type Call<T> = Pin<Box<dyn Future<Output = Result<T, RemoteError>> + Send>>;

/// Why a call to WAHA brought nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RemoteError {
    /// The server has no socket, or the app is shutting down.
    #[error("the server isn't connected")]
    NotConnected,
    /// The server answered with an error, or didn't answer.
    #[error(transparent)]
    Api(#[from] ApiError),
}

/// Asks a session's server (spec M3-06). Every call is one request.
pub(crate) trait Remote: Send + Sync {
    /// `GET /api/{session}/chats/overview?limit=&offset=`.
    fn overview(&self, session: &SessionKey, limit: u32, offset: u32) -> Call<Vec<ChatSummary>>;

    /// `GET /api/{session}/chats/{chat}/messages`.
    fn chat_messages(
        &self,
        session: &SessionKey,
        chat: &ChatId,
        query: MessagesQuery,
    ) -> Call<Vec<WaMessage>>;

    /// `GET /api/{session}/chats/all/messages`, oldest first, from `gte`
    /// (Unix seconds, inclusive). NOWEB and GOWS only.
    fn all_messages(
        &self,
        session: &SessionKey,
        gte: i64,
        limit: u32,
        offset: u32,
    ) -> Call<Vec<WaMessage>>;

    /// `POST /api/{session}/chats/{chat}/messages/read`, with the server's
    /// own `messages` and `days` (spec M3-08, R8). It sends read receipts.
    fn read_chat(&self, session: &SessionKey, chat: &ChatId) -> Call<()>;

    /// `POST /api/sendSeen` with the session and chat, and no message ids:
    /// every unread message of the chat (spec M3-18, R5). It sends read
    /// receipts where `read_chat` can't.
    fn send_seen(&self, session: &SessionKey, chat: &ChatId) -> Call<()>;
}

/// [`Remote`] over the servers' sockets.
pub(crate) struct ServersRemote {
    servers: WeakServers,
    /// Each server's turns: [`FETCHES_PER_SERVER`] calls at once.
    turns: Mutex<HashMap<ServerId, Arc<Semaphore>>>,
}

impl ServersRemote {
    pub(crate) fn new(servers: WeakServers) -> Self {
        Self {
            servers,
            turns: Mutex::default(),
        }
    }

    /// The client of the session's server, once the server has a free turn.
    fn connect(
        &self,
        session: &SessionKey,
    ) -> impl Future<Output = Result<(WahaClient, OwnedSemaphorePermit), RemoteError>> + Send + 'static
    {
        let server = session.server;
        let turns = {
            let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
            let turns = turns
                .entry(server)
                .or_insert_with(|| Arc::new(Semaphore::new(FETCHES_PER_SERVER)));
            Arc::clone(turns)
        };
        let servers = self.servers.clone();
        async move {
            let client = {
                // Gone when the app is shutting down.
                let servers = servers.upgrade().ok_or(RemoteError::NotConnected)?;
                servers.client(server).await
            };
            let client = client.ok_or(RemoteError::NotConnected)?;
            // Never closed: the semaphore is only ever dropped.
            let turn = turns
                .acquire_owned()
                .await
                .map_err(|_| RemoteError::NotConnected)?;
            Ok((client, turn))
        }
    }
}

impl Remote for ServersRemote {
    fn overview(&self, session: &SessionKey, limit: u32, offset: u32) -> Call<Vec<ChatSummary>> {
        let connect = self.connect(session);
        let name = session.name.clone();
        Box::pin(async move {
            let (client, _turn) = connect.await?;
            Ok(client.chats_overview(&name, limit, offset, &[]).await?)
        })
    }

    fn chat_messages(
        &self,
        session: &SessionKey,
        chat: &ChatId,
        query: MessagesQuery,
    ) -> Call<Vec<WaMessage>> {
        let connect = self.connect(session);
        let (name, chat) = (session.name.clone(), chat.clone());
        Box::pin(async move {
            let (client, _turn) = connect.await?;
            Ok(client.chat_messages(&name, &chat, &query).await?)
        })
    }

    fn all_messages(
        &self,
        session: &SessionKey,
        gte: i64,
        limit: u32,
        offset: u32,
    ) -> Call<Vec<WaMessage>> {
        let connect = self.connect(session);
        let name = session.name.clone();
        Box::pin(async move {
            let (client, _turn) = connect.await?;
            Ok(client.all_messages(&name, gte, limit, offset).await?)
        })
    }

    fn read_chat(&self, session: &SessionKey, chat: &ChatId) -> Call<()> {
        let connect = self.connect(session);
        let (name, chat) = (session.name.clone(), chat.clone());
        Box::pin(async move {
            let (client, _turn) = connect.await?;
            client.read_chat(&name, &chat, None, None).await?;
            Ok(())
        })
    }

    fn send_seen(&self, session: &SessionKey, chat: &ChatId) -> Call<()> {
        let connect = self.connect(session);
        let (name, chat) = (session.name.clone(), chat.clone());
        Box::pin(async move {
            let (client, _turn) = connect.await?;
            client
                .send_seen(&name, &chat, SeenMessages::AllUnread, None)
                .await?;
            Ok(())
        })
    }
}
