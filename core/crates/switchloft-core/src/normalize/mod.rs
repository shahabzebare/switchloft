//! One thread per person (stub).

mod aliases;
mod merge;

use std::sync::Arc;

use switchloft_store::{Store, StoreError};
use tokio::sync::mpsc;
use waha_api::{ApiError, WahaClient};
use waha_types::{ChatId, SessionKey};

use crate::events::UiEvent;

pub use aliases::{AliasSource, lid_pair, sender_lid_pair};
pub use merge::MergeOutcome;
pub use waha_api::merge_param;

/// Why an id couldn't be looked up or a pair couldn't be learned.
#[derive(Debug, Clone, thiserror::Error)]
pub enum NormalizeError {
    /// The database failed.
    #[error(transparent)]
    Store(Arc<StoreError>),
    /// The server didn't answer the lookup.
    #[error(transparent)]
    Api(Arc<ApiError>),
}

/// Canonical chat ids and the pairs behind them.
#[derive(Debug, Clone)]
pub struct Normalizer {
    store: Store,
}

impl Normalizer {
    /// A normalizer over `store` that tells the UI about merges on `events`.
    pub fn new(store: Store, events: mpsc::Sender<UiEvent>) -> Self {
        let _ = events;
        Self { store }
    }

    /// The canonical id.
    pub async fn canonical(
        &self,
        session: &SessionKey,
        id: &ChatId,
    ) -> Result<ChatId, NormalizeError> {
        let _ = (&self.store, session);
        Ok(id.canonical())
    }

    /// Learns a pair.
    pub async fn learn_alias(
        &self,
        session: &SessionKey,
        lid: ChatId,
        pn: ChatId,
        source: AliasSource,
    ) -> Result<Option<MergeOutcome>, NormalizeError> {
        let _ = (session, lid, pn, source);
        Ok(None)
    }

    /// The canonical id, asking the server about an unknown LID.
    pub async fn resolve(
        &self,
        client: &WahaClient,
        session: &SessionKey,
        id: &ChatId,
    ) -> Result<ChatId, NormalizeError> {
        let _ = (client, session);
        Ok(id.canonical())
    }

    /// Learns every pair the server knows.
    pub async fn sync_lids(
        &self,
        client: &WahaClient,
        session: &SessionKey,
    ) -> Result<(), NormalizeError> {
        let _ = (client, session);
        Ok(())
    }
}
