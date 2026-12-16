//! Small query helpers shared across the API modules.

use crate::error::Result;

/// Turns a `rusqlite` query result into `Ok(None)` when no row matched,
/// propagating any other error as an `AppError`.
pub fn row_to_option<T>(result: rusqlite::Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(other) => Err(other.into()),
    }
}

/// Helper used with `rusqlite::Row` closures whose mapping can fail:
/// the error type is always `rusqlite::Error`.
pub fn row_map<T>(result: rusqlite::Result<T>) -> Result<Option<T>> {
    row_to_option(result)
}
