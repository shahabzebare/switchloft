//! The old session routes (spec M1-04, R7). Stubs: nothing is sent.

use crate::server::STUB;
use crate::{ApiError, WahaClient};

#[expect(missing_docs, reason = "stubs")]
impl WahaClient {
    pub async fn compat_start(&self, _name: &str) -> Result<(), ApiError> {
        Err(STUB)
    }

    pub async fn compat_stop(&self, _name: &str) -> Result<(), ApiError> {
        Err(STUB)
    }
}
