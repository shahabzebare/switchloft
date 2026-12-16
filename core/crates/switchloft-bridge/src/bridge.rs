//! The running core behind the functions in [`crate::api`] (spec M1-16).
//!
//! [`BRIDGE`] is the one of this process. A test makes its own, with keys in
//! memory.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use switchloft_core::app::{App, Keys};
use tokio::sync::OnceCell;

use crate::coalesce::{BatchSink, Events};
use crate::convert;
use crate::dto::{
    AddServerInput, AppInfo, BridgeError, CapsDto, ChatRef, ErrorCode, InitConfig, ServerDto,
    ServerPatchInput, SessionDto, SessionFilter, SessionRef, SettingDto,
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
        _start_logs: impl FnOnce(PathBuf) + Send + 'static,
    ) -> Result<AppInfo, BridgeError> {
        let core = self.core.get_or_try_init(|| Core::start(cfg, keys)).await?;
        Ok(core.info.clone())
    }

    /// The running core.
    pub(crate) fn core(&self) -> Result<&Core, BridgeError> {
        self.core
            .get()
            .ok_or_else(|| BridgeError::new(ErrorCode::Internal, "init hasn't finished yet"))
    }

    /// See [`crate::api::lifecycle::ui_events`].
    pub(crate) fn ui_events(&self, sink: impl BatchSink) {
        if let Ok(core) = self.core() {
            core.events.subscribe(sink);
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
    async fn start(cfg: InitConfig, keys: Keys) -> Result<Self, BridgeError> {
        let (app, changes) = App::start(Path::new(&cfg.app_data_dir), keys).await?;
        let events = Events::start(changes, app.window());
        let info = AppInfo {
            app_version: String::new(),
            core_version: String::new(),
            schema_version: 0,
        };
        Ok(Self { info, app, events })
    }

    pub(crate) fn set_window_state(
        &self,
        _visible: bool,
        _focused_chat: Option<ChatRef>,
    ) -> Result<(), BridgeError> {
        Ok(())
    }

    pub(crate) async fn add_server(
        &self,
        _input: AddServerInput,
    ) -> Result<ServerDto, BridgeError> {
        Err(BridgeError::new(ErrorCode::Internal, "not yet"))
    }

    pub(crate) async fn update_server(
        &self,
        _id: String,
        _patch: ServerPatchInput,
    ) -> Result<ServerDto, BridgeError> {
        Err(BridgeError::new(ErrorCode::Internal, "not yet"))
    }

    pub(crate) async fn remove_server(&self, _id: String) -> Result<(), BridgeError> {
        Ok(())
    }

    pub(crate) async fn list_servers(&self) -> Result<Vec<ServerDto>, BridgeError> {
        let servers = self.app.servers().list().await?;
        Ok(servers.into_iter().map(convert::server).collect())
    }

    pub(crate) async fn list_sessions(
        &self,
        _filter: SessionFilter,
    ) -> Result<Vec<SessionDto>, BridgeError> {
        Ok(Vec::new())
    }

    pub(crate) async fn capabilities(&self, _session: SessionRef) -> Result<CapsDto, BridgeError> {
        Ok(CapsDto {
            capabilities: Vec::new(),
        })
    }

    pub(crate) async fn get_settings(&self) -> Result<Vec<SettingDto>, BridgeError> {
        Ok(Vec::new())
    }

    pub(crate) async fn set_setting(
        &self,
        _key: String,
        _value_json: String,
    ) -> Result<(), BridgeError> {
        Ok(())
    }
}
