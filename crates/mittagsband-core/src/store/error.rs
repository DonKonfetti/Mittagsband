//! Errors of the store.
use crate::context::Context;
use anyhow::Result;

#[derive(Debug, Clone)]
pub struct ChangeError {
    pub code: String,
    pub message: String,
}
impl std::fmt::Display for ChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ChangeError {}
/// `code` steht im Betriebsprotokoll und ist deshalb immer ein fester Text.
pub(super) fn change_error(code: &'static str, message: impl Into<String>) -> anyhow::Error {
    ChangeError {
        code: code.into(),
        message: message.into(),
    }
    .into()
}

/// Context of an error from the last step of saving. Only then it is open whether the new state is
/// stored; every other error leaves the old one.
#[derive(Debug)]
pub(crate) struct CommitFailed;
impl std::fmt::Display for CommitFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Abschluss des Speicherns fehlgeschlagen")
    }
}

/// Like `Transaction::commit`, but tells whether a failure leaves the outcome open.
pub(super) fn commit(tx: rusqlite::Transaction<'_>) -> Result<()> {
    let Err(error) = tx.execute_batch("COMMIT") else {
        return Ok(());
    };
    // While the transaction is still open, nothing is stored, and dropping it rolls it back.
    let open = !tx.is_autocommit();
    let error = anyhow::Error::from(error);
    Err(if open {
        error
    } else {
        error.context(CommitFailed)
    })
}

pub(super) fn context_result<T>(ctx: &Context, result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        if ctx.is_cancelled() {
            error.context(crate::context::Cancelled)
        } else if ctx.is_expired() {
            error.context(crate::context::DeadlineExceeded)
        } else {
            error
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn only_a_finished_transaction_leaves_the_outcome_open() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys=ON; CREATE TABLE a(id INTEGER PRIMARY KEY);
             CREATE TABLE b(a REFERENCES a DEFERRABLE INITIALLY DEFERRED);",
        )
        .unwrap();
        // Refused, but the transaction is still there and gets rolled back.
        let tx = db.transaction().unwrap();
        tx.execute_batch("INSERT INTO b VALUES (1)").unwrap();
        let error = commit(tx).unwrap_err();
        assert!(error.downcast_ref::<CommitFailed>().is_none());
        let rows: i64 = db
            .query_row("SELECT count(*) FROM b", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
        // SQLite has ended the transaction itself.
        let tx = db.transaction().unwrap();
        tx.execute_batch("ROLLBACK").unwrap();
        let error = commit(tx).unwrap_err();
        assert!(error.downcast_ref::<CommitFailed>().is_some());
        let tx = db.transaction().unwrap();
        tx.execute_batch("INSERT INTO a VALUES (1)").unwrap();
        commit(tx).unwrap();
    }
}
