//! The store's error type.

use std::sync::Arc;

/// Why a store call failed.
///
/// No message repeats a row value: rows hold phone numbers and message text.
/// SQLite's own messages name tables, columns and constraints, never values.
/// A wrapped error is reached through [`source`](std::error::Error::source):
/// the message never repeats it.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// SQLite reported an error, such as a constraint violation.
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    /// A schema migration failed, or the file has a newer schema than this
    /// build knows.
    #[error("schema migration failed")]
    Migration(#[from] rusqlite_migration::Error),
    /// Creating the data folder or starting the writer thread failed.
    #[error("store I/O failed")]
    Io(#[from] std::io::Error),
    /// SQLite refused to switch the file to WAL mode.
    #[error("the database did not switch to WAL mode")]
    NotWal,
    /// The row to update doesn't exist.
    #[error("no such row")]
    NotFound,
    /// A stored value doesn't decode. Names the place, never the value.
    #[error("stored value in {table}.{column} doesn't decode")]
    Corrupt {
        /// The table.
        table: &'static str,
        /// The column.
        column: &'static str,
    },
    /// The writer thread has stopped, so the operation never ran or its
    /// result was lost.
    #[error("the store writer has stopped")]
    WriterGone,
    /// The batch's `COMMIT` failed, so this operation's writes were rolled
    /// back with the rest of its batch.
    #[error("the batch commit failed")]
    CommitFailed(#[source] Arc<rusqlite::Error>),
    /// The batch's transaction ended before it could commit (SQLite rolled it
    /// back), so this operation's writes were lost with the rest of its batch.
    #[error("the batch's transaction was rolled back before it could commit")]
    BatchAborted,
    /// The write operation panicked. Its writes were rolled back; the rest of
    /// its batch still commits.
    #[error("the write operation panicked")]
    OpPanicked,
    /// The read operation panicked.
    #[error("the read operation panicked")]
    ReadPanicked,
    /// A blocking task was cancelled, or the read pool was closed.
    #[error("a store task failed")]
    TaskFailed,
}

impl StoreError {
    /// The SQLite error code, when SQLite reported the error.
    pub fn sqlite_code(&self) -> Option<rusqlite::ErrorCode> {
        match self {
            StoreError::Sqlite(error) => error.sqlite_error_code(),
            StoreError::CommitFailed(error) => error.sqlite_error_code(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::*;

    /// A wrapped error is either the message or the source, never both:
    /// reporters that walk the source chain would print it twice.
    #[test]
    fn error_messages_do_not_repeat_their_source() {
        let errors = [
            StoreError::from(std::io::Error::other("disk on fire")),
            StoreError::from(rusqlite_migration::Error::MigrationDefinition(
                rusqlite_migration::MigrationDefinitionError::DatabaseTooFarAhead,
            )),
            StoreError::CommitFailed(Arc::new(rusqlite::Error::InvalidQuery)),
        ];
        for error in errors {
            let source = error.source().expect("keeps its source").to_string();
            let message = error.to_string();
            assert!(!message.contains(&source), "{message:?} repeats {source:?}");
        }
    }
}
