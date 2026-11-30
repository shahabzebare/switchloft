//! Media files (spec M3-02, R2): `downloadMedia=true` creates a file under
//! `/api/files/`, which expires after the files lifetime on the mock clock.

/// The files `/api/files/{name}` serves: name → (mimetype, created at in ms).
pub(crate) struct FileRegistry {
    /// 0 means files never expire.
    lifetime_ms: i64,
}

impl FileRegistry {
    pub(crate) fn new(lifetime_ms: i64) -> Self {
        Self { lifetime_ms }
    }

    /// Creates `name`, or re-creates it with a fresh lifetime.
    pub(crate) fn create(&self, name: &str, mimetype: &str, now_ms: i64) {
        let _ = (name, mimetype, now_ms, self.lifetime_ms);
    }

    /// The file's mimetype while it exists at `now_ms`.
    pub(crate) fn get(&self, name: &str, now_ms: i64) -> Option<String> {
        let _ = (name, now_ms);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_expires_at_exactly_the_lifetime() {
        let files = FileRegistry::new(180_000);
        files.create("default/A.jpg", "image/jpeg", 1_000);
        assert_eq!(
            files.get("default/A.jpg", 1_000 + 179_999).as_deref(),
            Some("image/jpeg")
        );
        assert_eq!(files.get("default/A.jpg", 1_000 + 180_000), None);
        assert_eq!(files.get("default/B.jpg", 1_000), None, "never created");
    }

    #[test]
    fn creating_again_restarts_the_lifetime() {
        let files = FileRegistry::new(10);
        files.create("a", "image/jpeg", 0);
        assert_eq!(files.get("a", 10), None);
        files.create("a", "image/jpeg", 10);
        assert!(files.get("a", 19).is_some());
    }

    #[test]
    fn lifetime_zero_never_expires() {
        let files = FileRegistry::new(0);
        files.create("a", "application/pdf", 0);
        assert_eq!(files.get("a", i64::MAX).as_deref(), Some("application/pdf"));
    }
}
