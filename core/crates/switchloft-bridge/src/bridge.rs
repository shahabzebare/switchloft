//! The running core behind the functions in [`crate::api`] (spec M1-16).
//!
//! [`BRIDGE`] is the one of this process. A test makes its own, with keys in
//! memory.

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use switchloft_core::app::{App, Keys, WindowState};
use switchloft_core::inbox::{InboxError, MAX_INBOX_LIMIT, MAX_MESSAGE_ROWS, MessagePk};
use switchloft_core::servers::{AddServer, ServerPatch};
use tokio::sync::OnceCell;

use crate::coalesce::{BatchSink, Events};
use crate::convert;
use crate::dto::{
    AddServerInput, AppInfo, BridgeError, CapsDto, ChatPage, ChatRef, ChatRowDto, ClearResultDto,
    Cursor, Direction, ErrorCode, GroupInfoDto, InboxQuery, InitConfig, MediaFileDto, MediaVariant,
    MessageDto, MessagePage, MsgRef, ParticipantPageDto, ServerDto, ServerPatchInput,
    SessionActionDto, SessionDetailDto, SessionDto, SessionFilter, SessionRef, SettingDto,
    StorageUsageDto, UiEvent, UiEventBatch, UnreadSummaryDto,
};

/// The core of this process.
pub(crate) static BRIDGE: Bridge = Bridge::new();

/// The core, once `init` has started it.
pub(crate) struct Bridge {
    core: OnceCell<Core>,
}

impl Bridge {
    pub(crate) const fn new() -> Self {
        Self {
            core: OnceCell::const_new(),
        }
    }

    /// Starts the core, once: see [`crate::api::lifecycle::init`]. Calls at
    /// the same time wait for the first.
    pub(crate) async fn init(
        &self,
        cfg: InitConfig,
        keys: Keys,
        start_logs: impl FnOnce(PathBuf) + Send + 'static,
    ) -> Result<AppInfo, BridgeError> {
        let start = || Core::start(cfg, keys, start_logs);
        let core = self.core.get_or_try_init(start).await?;
        Ok(core.info.clone())
    }

    /// The running core.
    pub(crate) fn core(&self) -> Result<&Core, BridgeError> {
        self.core
            .get()
            .ok_or_else(|| BridgeError::new(ErrorCode::NotInitialized, "init hasn't finished yet"))
    }

    /// See [`crate::api::lifecycle::ui_events`].
    pub(crate) fn ui_events(&self, sink: impl BatchSink) {
        match self.core() {
            Ok(core) => core.events.subscribe(sink),
            // The stream ends after this: the sink is dropped.
            Err(error) => {
                sink.send(UiEventBatch {
                    events: vec![UiEvent::Error(error)],
                });
            }
        }
    }
}

/// A core that runs. When it is dropped, it stops.
pub(crate) struct Core {
    info: AppInfo,
    app: App,
    events: Events,
}

impl Core {
    async fn start(
        cfg: InitConfig,
        keys: Keys,
        start_logs: impl FnOnce(PathBuf) + Send + 'static,
    ) -> Result<Self, BridgeError> {
        let InitConfig {
            app_data_dir,
            cache_dir,
            logs_dir,
            locale: _,
            platform,
        } = cfg;
        let (data_dir, cache_dir, logs_dir) = (
            PathBuf::from(app_data_dir),
            PathBuf::from(cache_dir),
            PathBuf::from(logs_dir),
        );
        // A relative one would depend on where the app was started from.
        if [&data_dir, &cache_dir, &logs_dir]
            .iter()
            .any(|dir| !dir.is_absolute())
        {
            return Err(invalid("the app's folders must be absolute paths"));
        }
        // It touches the disk. It only fails by a panic, when the OS has no
        // thread for it, and the app runs without a log then.
        let _ = tokio::task::spawn_blocking(move || start_logs(logs_dir)).await;

        let (app, changes) = App::start_with(&data_dir, &cache_dir, keys).await?;
        let info = AppInfo {
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            core_version: switchloft_core::VERSION.to_owned(),
            schema_version: switchloft_core::SCHEMA_VERSION,
        };
        tracing::info!(version = %info.app_version, %platform, "the core has started");

        let events = Events::start(changes, app.window());
        let (servers, told) = (app.servers().clone(), events.clone());
        // Not part of `init`: the keychain can ask the user first.
        tokio::spawn(async move {
            if let Err(error) = servers.connect_all().await {
                tracing::error!(%error, "the servers were not connected");
                told.push(UiEvent::Error(error.into()));
            }
        });
        Ok(Self { info, app, events })
    }

    pub(crate) fn set_window_state(
        &self,
        visible: bool,
        focused_chat: Option<ChatRef>,
    ) -> Result<(), BridgeError> {
        self.app.set_window(WindowState {
            visible,
            focused_chat: focused_chat.map(convert::chat_ref).transpose()?,
        });
        Ok(())
    }

    pub(crate) async fn add_server(&self, input: AddServerInput) -> Result<ServerDto, BridgeError> {
        let AddServerInput {
            request_id,
            name,
            base_url,
            api_key,
            session_name,
        } = input;
        let (call, events) = (request_id.clone(), self.events.clone());
        let server = AddServer::new(request_id, name, base_url, api_key, session_name);
        let servers = self.app.servers();
        let added = servers
            .add(server, move |step, state| {
                events.push(convert::progress(call.clone(), step, state));
            })
            .await?;
        Ok(convert::server(servers.view(added).await))
    }

    pub(crate) async fn update_server(
        &self,
        id: String,
        patch: ServerPatchInput,
    ) -> Result<ServerDto, BridgeError> {
        let id = convert::server_id(&id)?;
        let ServerPatchInput {
            name,
            base_url,
            api_key,
        } = patch;
        let patch = ServerPatch::new(name, base_url, api_key);
        let servers = self.app.servers();
        let changed = servers.update(id, patch).await?;
        Ok(convert::server(servers.view(changed).await))
    }

    pub(crate) async fn remove_server(&self, id: String) -> Result<(), BridgeError> {
        let id = convert::server_id(&id)?;
        self.app.servers().remove(id).await?;
        self.events.server_removed(id.to_string()).await;
        Ok(())
    }

    pub(crate) async fn list_servers(&self) -> Result<Vec<ServerDto>, BridgeError> {
        let servers = self.app.servers().list().await?;
        Ok(servers.into_iter().map(convert::server).collect())
    }

    pub(crate) async fn list_sessions(
        &self,
        filter: SessionFilter,
    ) -> Result<Vec<SessionDto>, BridgeError> {
        let SessionFilter { server_id } = filter;
        let server = server_id.as_deref().map(convert::server_id).transpose()?;
        let sessions = self.app.sessions(server).await?;
        Ok(sessions.into_iter().map(convert::session).collect())
    }

    pub(crate) async fn unread_summary(&self) -> Result<UnreadSummaryDto, BridgeError> {
        let summary = self.app.unread_summary().await?;
        Ok(convert::unread_summary(summary))
    }

    pub(crate) async fn session_action(
        &self,
        session: SessionRef,
        action: SessionActionDto,
    ) -> Result<(), BridgeError> {
        let session = convert::session_key(session)?;
        let action = convert::session_action(action);
        Ok(self.app.session_action(&session, action).await?)
    }

    pub(crate) async fn session_detail(
        &self,
        session: SessionRef,
    ) -> Result<SessionDetailDto, BridgeError> {
        let session = convert::session_key(session)?;
        let detail = self.app.session_detail(&session).await?;
        let detail =
            detail.ok_or_else(|| BridgeError::new(ErrorCode::NotFound, "no such session"))?;
        Ok(convert::session_detail(detail))
    }

    pub(crate) async fn capabilities(&self, session: SessionRef) -> Result<CapsDto, BridgeError> {
        let session = convert::session_key(session)?;
        let answers = self.app.capabilities(session).await?;
        let answers =
            answers.ok_or_else(|| BridgeError::new(ErrorCode::NotFound, "no such session"))?;
        Ok(CapsDto {
            capabilities: answers.into_iter().map(convert::capability).collect(),
        })
    }

    pub(crate) async fn inbox(&self, query: InboxQuery) -> Result<ChatPage, BridgeError> {
        let query = convert::inbox_query(query)?;
        let page = self.app.inbox(query).await?;
        Ok(convert::chat_page(page))
    }

    pub(crate) async fn chat_rows(
        &self,
        query: InboxQuery,
        chats: Vec<ChatRef>,
    ) -> Result<Vec<ChatRowDto>, BridgeError> {
        // Counted before any is read: more is refused anyway.
        if chats.len() > usize::try_from(MAX_INBOX_LIMIT).unwrap_or(usize::MAX) {
            return Err(InboxError::TooManyChats.into());
        }
        // Its cursor doesn't count, so one that is stale is no error.
        let query = convert::inbox_query(InboxQuery {
            cursor: None,
            ..query
        })?;
        let chats = chats
            .into_iter()
            .map(convert::chat_ref)
            .collect::<Result<_, _>>()?;
        let rows = self.app.chat_rows(query, chats).await?;
        Ok(rows.into_iter().map(convert::chat_row).collect())
    }

    pub(crate) async fn messages(
        &self,
        chat: ChatRef,
        cursor: Option<Cursor>,
        direction: Direction,
        limit: u32,
    ) -> Result<MessagePage, BridgeError> {
        let chat = convert::chat_ref(chat)?;
        let cursor = cursor
            .map(|cursor| convert::message_cursor(cursor, &chat))
            .transpose()?;
        let direction = convert::direction(direction);
        let page = self.app.messages(chat.clone(), cursor, direction, limit);
        Ok(convert::message_page(page.await?, &chat))
    }

    pub(crate) async fn messages_around(
        &self,
        chat: ChatRef,
        msg: MsgRef,
        radius: u32,
    ) -> Result<MessagePage, BridgeError> {
        let chat = convert::chat_ref(chat)?;
        let id = convert::message_id(msg, &chat)?;
        let page = self.app.messages_around(chat.clone(), id, radius).await?;
        Ok(convert::message_page(page, &chat))
    }

    pub(crate) async fn message_rows(
        &self,
        chat: ChatRef,
        pks: Vec<i64>,
    ) -> Result<Vec<MessageDto>, BridgeError> {
        // Counted before anything is read: more is refused anyway.
        if pks.len() > MAX_MESSAGE_ROWS {
            return Err(InboxError::TooManyMessages.into());
        }
        let chat = convert::chat_ref(chat)?;
        let pks = pks.into_iter().map(MessagePk::new).collect();
        let rows = self.app.message_rows(chat, pks).await?;
        Ok(rows.into_iter().map(convert::message).collect())
    }

    pub(crate) async fn message_at_or_after(
        &self,
        chat: ChatRef,
        ts: i64,
    ) -> Result<Option<MsgRef>, BridgeError> {
        let chat = convert::chat_ref(chat)?;
        let found = self.app.message_at_or_after(chat, ts).await?;
        Ok(found.map(convert::msg_ref))
    }

    pub(crate) async fn mark_read(&self, chat: ChatRef) -> Result<(), BridgeError> {
        let chat = convert::chat_ref(chat)?;
        Ok(self.app.mark_read(chat).await?)
    }

    pub(crate) async fn ensure_media(
        &self,
        msg: MsgRef,
        variant: MediaVariant,
    ) -> Result<MediaFileDto, BridgeError> {
        let msg = convert::message_ref(msg)?;
        let variant = convert::media_variant(variant);
        let file = self.app.ensure_media(msg, variant).await?;
        Ok(convert::media_file(file))
    }

    pub(crate) fn ensure_avatars(&self, chats: Vec<ChatRef>) -> Result<(), BridgeError> {
        let chats = chats
            .into_iter()
            .map(convert::chat_ref)
            .collect::<Result<Vec<_>, _>>()?;
        self.app.ensure_avatars(chats);
        Ok(())
    }

    pub(crate) async fn refresh_avatar(&self, chat: ChatRef) -> Result<(), BridgeError> {
        let chat = convert::chat_ref(chat)?;
        Ok(self.app.refresh_avatar(chat).await?)
    }

    pub(crate) async fn group_info(&self, chat: ChatRef) -> Result<GroupInfoDto, BridgeError> {
        let chat = convert::chat_ref(chat)?;
        let view = self.app.group_info(chat.clone()).await?;
        Ok(convert::group_info(view, chat))
    }

    pub(crate) async fn group_participants(
        &self,
        chat: ChatRef,
        query: String,
        cursor: Option<Cursor>,
        limit: u32,
    ) -> Result<ParticipantPageDto, BridgeError> {
        let chat = convert::chat_ref(chat)?;
        let cursor = cursor
            .map(|cursor| convert::participant_cursor(cursor, &chat))
            .transpose()?;
        let page = self
            .app
            .group_participants(chat.clone(), query, cursor, limit);
        Ok(convert::participant_page(page.await?, &chat))
    }

    pub(crate) async fn storage_usage(&self) -> Result<StorageUsageDto, BridgeError> {
        let usage = self.app.storage_usage().await?;
        Ok(convert::storage_usage(usage))
    }

    pub(crate) async fn clear_media_cache(&self) -> Result<ClearResultDto, BridgeError> {
        let cleared = self.app.clear_media_cache().await?;
        Ok(convert::cleared(cleared))
    }

    pub(crate) async fn get_settings(&self) -> Result<Vec<SettingDto>, BridgeError> {
        let settings = self.app.settings().await?;
        Ok(settings
            .into_iter()
            .map(|(name, value_json)| SettingDto { name, value_json })
            .collect())
    }

    pub(crate) async fn set_setting(
        &self,
        key: String,
        value_json: String,
    ) -> Result<(), BridgeError> {
        let value =
            serde_json::from_str(&value_json).map_err(|_| invalid("the value isn't JSON"))?;
        Ok(self.app.set_setting(key, value).await?)
    }
}

fn invalid(message: &str) -> BridgeError {
    BridgeError::new(ErrorCode::InvalidInput, message)
}
