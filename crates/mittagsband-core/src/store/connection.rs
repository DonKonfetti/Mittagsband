//! Private database files with cancellation and time limits.
use super::{
    error::{ChangeError, SETTLED, change_error, commit, is_open},
    permissions,
};
use crate::context::Context;
use anyhow::{Context as _, Result, bail};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

pub struct Database {
    db: Mutex<Connection>,
}
impl Database {
    pub fn lock(&self, ctx: &Context) -> Result<std::sync::MutexGuard<'_, Connection>> {
        loop {
            ctx.check()?;
            match self.db.try_lock() {
                Ok(db) => return Ok(db),
                Err(std::sync::TryLockError::Poisoned(_)) => bail!("Datenbanksperre beschädigt"),
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(
                        ctx.remaining()
                            .unwrap_or(Duration::from_millis(5))
                            .min(Duration::from_millis(5)),
                    );
                }
            }
        }
    }
    pub fn open(ctx: &Context, path: &Path) -> Result<Self> {
        ctx.check()?;
        let absolute = std::path::absolute(path).context("Datenbankpfad auflösen")?;
        let path = absolute.as_path();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            permissions::private_directory(parent)?;
        }
        permissions::prepare(path)?;
        let mut db = Connection::open(path).context("SQLite-Datenbank öffnen")?;
        Self::configure(&mut db, ctx)?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=EXTRA;")?;
        #[cfg(windows)]
        db.execute_batch("PRAGMA journal_mode=PERSIST;")?;
        permissions::sidecars(path)?;
        Ok(Self { db: Mutex::new(db) })
    }
    /// Stop waiting and running statements when this context ends.
    pub fn configure(db: &mut Connection, ctx: &Context) -> Result<()> {
        let cancellation = ctx.clone();
        db.progress_handler(1000, Some(move || cancellation.check().is_err()))?;
        let cancellation = ctx.clone();
        let mut started = std::time::Instant::now();
        db.busy_handler(Some(move |attempt| {
            if attempt == 0 {
                started = std::time::Instant::now();
            }
            if cancellation.check().is_err() || started.elapsed() >= Duration::from_secs(5) {
                return false;
            }
            let delay = cancellation
                .remaining()
                .unwrap_or(Duration::from_millis(10))
                .min(Duration::from_millis(10));
            std::thread::sleep(delay);
            cancellation.check().is_ok()
        }))?;
        ctx.check()
    }
}

/// Replace everything in the database atomically. The caller must explicitly authorize deletion
/// with `replace`. An error means that nothing has changed, except for the code `unclear`.
pub fn recreate(ctx: &Context, path: &Path, schema: &str, replace: bool) -> Result<()> {
    let started = Instant::now();
    let database = Database::open(ctx, path)?;
    let mut db = database.lock(ctx)?;
    db.execute_batch("PRAGMA foreign_keys=OFF")?;
    Database::configure(&mut db, ctx)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let before = mark(&tx)?;
    let objects = {
        let mut q=tx.prepare("SELECT type,name FROM sqlite_schema WHERE type IN ('view','table') AND name NOT GLOB 'sqlite_*' ORDER BY CASE WHEN type='view' THEN 0 WHEN rootpage=0 THEN 1 ELSE 2 END")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    if !replace && !objects.is_empty() {
        return Err(change_error("conflict", CREATED_MEANWHILE));
    }
    for (kind, name) in objects {
        ctx.check()?;
        tx.execute_batch(&format!(
            "DROP {kind} IF EXISTS \"{}\"",
            name.replace('"', "\"\"")
        ))?;
    }
    tx.execute_batch(schema)?;
    let created = new_mark(before)?;
    tx.pragma_update(None, "user_version", created)?;
    ctx.check()?;
    let committed = commit(tx);
    // Under Windows an open connection keeps the journal and would block a recovery.
    drop(db);
    drop(database);
    let cause = match committed {
        Err(cause) if is_open(&cause) => cause,
        result => return result,
    };
    let stored = || -> Result<i32> {
        // With write access, so that SQLite can roll back an interrupted change.
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::from_secs(5))?;
        mark(&db)
    };
    let (code, message) = match stored() {
        Ok(stored) if stored == created => {
            crate::journal::failure(SETTLED, started, &cause);
            return Ok(());
        }
        Ok(stored) if stored == before => ("not_saved", NOT_CREATED),
        _ => ("unclear", UNCLEAR),
    };
    Err(cause.context(ChangeError {
        code: code.into(),
        message: message.into(),
    }))
}

/// Tells which attempt has created the database. The contents cannot: other programs may have
/// changed them since, and an empty plan looks the same before and after.
fn mark(db: &Connection) -> Result<i32> {
    Ok(db.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}
fn new_mark(before: i32) -> Result<i32> {
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("Kennung erzeugen: {e}"))?;
        let mark = i32::from_le_bytes(bytes);
        if mark != before {
            return Ok(mark);
        }
    }
}

const CREATED_MEANWHILE: &str = "Die Planung wurde inzwischen an anderer Stelle angelegt.";
const NOT_CREATED: &str = "Die Planung ließ sich nicht anlegen, es wurde nichts geändert. Prüfen Sie, ob auf dem Datenträger noch Platz ist und ob Sie im Datenordner schreiben dürfen.";
const UNCLEAR: &str = "Ob die Planung neu angelegt wurde, ist unklar. Bisherige Daten wären dann gelöscht. Bitte den Stand prüfen.";
