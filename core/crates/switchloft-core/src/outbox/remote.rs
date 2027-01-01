//! What the outbox asks WAHA (spec M4-01), through the REST client of the
//! session's server's socket (Plan §2: the UI never calls WAHA itself).
//!
//! Each call is one request: the send itself is never retried here, and
//! `waha-api` retries only the `GET`s (lead brief: no double retries). The
//! outbox's own policy retries sends (R5, R6).

use waha_api::SendTextRequest;
use waha_types::{ChatId, ServerId, SessionKey, WaMessage};

use crate::servers::{ServerState, WeakServers};
use crate::sync::RemoteError;
use crate::sync::remote::Call;

/// How the outbox reaches a session's server.
pub(crate) trait Transport: Send + Sync {
    /// Whether the server's socket is open now (R9). While it isn't, sends
    /// wait.
    fn connected(&self, server: ServerId) -> bool;

    /// `GET /api/{session}/new-message-id`: a bare id for the next send
    /// (R2).
    fn new_message_id(&self, session: &SessionKey) -> Call<String>;

    /// `POST /api/sendText` (R2, R3).
    fn send_text(&self, session: &SessionKey, request: SendTextRequest) -> Call<WaMessage>;

    /// `GET /api/{session}/chats/{chat}/messages/{bare}`, without media
    /// (R11).
    fn message(&self, session: &SessionKey, chat: &ChatId, bare: &str) -> Call<WaMessage>;

    /// `GET /api/{session}/chats/all/messages/{bare}`: the message in
    /// whatever chat it is, as when WAHA files it under the chat's other id
    /// (`@lid` or `@c.us`). NOWEB and GOWS only.
    fn message_anywhere(&self, session: &SessionKey, bare: &str) -> Call<WaMessage>;
}

/// [`Transport`] over the servers' sockets. It holds the servers only while
/// it looks up a client, never while it waits for an answer.
pub(crate) struct ServersTransport {
    servers: WeakServers,
}

impl ServersTransport {
    pub(crate) fn new(servers: WeakServers) -> Self {
        Self { servers }
    }

    /// The REST client of the server's socket.
    fn client(
        &self,
        server: ServerId,
    ) -> impl Future<Output = Result<waha_api::WahaClient, RemoteError>> + Send + 'static {
        let servers = self.servers.clone();
        async move {
            // Gone when the app is shutting down.
            let servers = servers.upgrade().ok_or(RemoteError::NotConnected)?;
            servers
                .client(server)
                .await
                .ok_or(RemoteError::NotConnected)
        }
    }
}

impl Transport for ServersTransport {
    fn connected(&self, server: ServerId) -> bool {
        self.servers
            .upgrade()
            .is_some_and(|servers| servers.state(server) == Some(ServerState::Connected))
    }

    fn new_message_id(&self, session: &SessionKey) -> Call<String> {
        let client = self.client(session.server);
        let name = session.name.clone();
        Box::pin(async move {
            let client = client.await?;
            Ok(client.new_message_id(&name).await?.id)
        })
    }

    fn send_text(&self, session: &SessionKey, request: SendTextRequest) -> Call<WaMessage> {
        let client = self.client(session.server);
        let name = session.name.clone();
        Box::pin(async move {
            let client = client.await?;
            Ok(client.send_text(&name, &request).await?)
        })
    }

    fn message(&self, session: &SessionKey, chat: &ChatId, bare: &str) -> Call<WaMessage> {
        let client = self.client(session.server);
        let (name, chat, bare) = (session.name.clone(), chat.clone(), bare.to_owned());
        Box::pin(async move {
            let client = client.await?;
            Ok(client
                .message_in_chat_by_bare_id(&name, &chat, &bare)
                .await?)
        })
    }

    fn message_anywhere(&self, session: &SessionKey, bare: &str) -> Call<WaMessage> {
        let client = self.client(session.server);
        let (name, bare) = (session.name.clone(), bare.to_owned());
        Box::pin(async move {
            let client = client.await?;
            Ok(client.message_by_bare_id(&name, &bare).await?)
        })
    }
}
