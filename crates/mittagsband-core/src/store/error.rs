//! Errors of the store.
use crate::context::Context;
use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use std::{path::Path, time::Duration};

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
    #[cfg(test)]
    if let Some(fault) = faults::take() {
        return fault(tx);
    }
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

/// Changes with every new schema, but not with the data.
pub(super) fn schema_cookie(db: &Connection) -> Result<i64> {
    Ok(db.query_row("PRAGMA schema_version", [], |r| r.get(0))?)
}

/// Like [`commit`] for a transaction that creates the schema and found the cookie `before`. The
/// cookie tells whether a reported failure is one, even if another program has written since.
/// `unclear` is the message if it does not.
pub(super) fn commit_schema(
    tx: rusqlite::Transaction<'_>,
    path: &Path,
    before: i64,
    unclear: &str,
) -> Result<()> {
    let started = std::time::Instant::now();
    let created = schema_cookie(&tx)?;
    let Err(cause) = commit(tx) else {
        return Ok(());
    };
    if !is_open(&cause) {
        return Err(cause);
    }
    let stored = || -> Result<i64> {
        // With write access, so that SQLite can roll back an interrupted change.
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::from_secs(5))?;
        schema_cookie(&db)
    };
    let (code, message) = match stored() {
        Ok(cookie) if cookie == created => {
            crate::journal::failure(SETTLED, started, &cause);
            return Ok(());
        }
        Ok(cookie) if cookie == before => ("not_saved", NOT_CREATED),
        _ => ("unclear", unclear),
    };
    Err(cause.context(ChangeError {
        code: code.into(),
        message: message.into(),
    }))
}

/// Whether only the stored state can tell if the change was saved.
pub(crate) fn is_open(error: &anyhow::Error) -> bool {
    error.downcast_ref::<CommitFailed>().is_some()
}

/// Entry in the log for a change that was saved although its last step reported an error.
pub(crate) const SETTLED: &str = "commit_settled";
const NOT_CREATED: &str = "Die Planung ließ sich nicht anlegen, es wurde nichts geändert. Prüfen Sie, ob auf dem Datenträger noch Platz ist und ob Sie im Datenordner schreiben dürfen.";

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

/// Failures of the last step that cannot be caused from outside on every platform.
#[cfg(test)]
pub(crate) mod faults {
    use super::*;
    use rusqlite::Transaction;
    use std::cell::RefCell;

    type Fault = Box<dyn FnOnce(Transaction<'_>) -> Result<()>>;
    thread_local!(static NEXT: RefCell<Option<Fault>> = const { RefCell::new(None) });

    pub(super) fn take() -> Option<Fault> {
        NEXT.take()
    }

    /// The next [`commit`] of this thread reports a failure, but is `stored` or rolled back.
    /// `then` happens before anyone can look at the outcome.
    pub(crate) fn fail_next_commit(stored: bool, then: impl FnOnce() + 'static) {
        NEXT.set(Some(Box::new(move |tx| {
            if stored {
                tx.commit()?;
            } else {
                tx.rollback()?;
            }
            then();
            Err(anyhow::anyhow!("Ein-/Ausgabefehler").context(CommitFailed))
        })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!is_open(&error));
        let rows: i64 = db
            .query_row("SELECT count(*) FROM b", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
        // SQLite has ended the transaction itself.
        let tx = db.transaction().unwrap();
        tx.execute_batch("ROLLBACK").unwrap();
        let error = commit(tx).unwrap_err();
        assert!(is_open(&error));
        let tx = db.transaction().unwrap();
        tx.execute_batch("INSERT INTO a VALUES (1)").unwrap();
        commit(tx).unwrap();
    }
}
