//! Changes that are first shown with all their consequences and then saved exactly like that, for
//! programs that cannot show a dialog themselves, such as the MCP server. Preparing changes
//! nothing in the data directory. Before anything gets lost, a backup is written.
use super::{
    Current, Error, Extent, Operation, Review, Service,
    backup::{explain, explain_lock, explain_reading, is_damaged},
    describe, invalid, new_id,
    operations::review_operations,
    reports::{Page, paginate, read_cursor},
    revision,
};
use crate::{
    context::Context,
    model,
    store::{self, Losses, PreparedChange, Snapshot, decode_backup},
};
use anyhow::Result;
use consequences::Origin;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::Read,
    time::{Duration, Instant},
};

mod consequences;
mod summary;
#[cfg(test)]
mod tests;
pub use consequences::{Consequence, Effect};

/// Reading back a saved state has its own time, so that it is not mistaken for a failure.
pub(super) const READ_BACK: Duration = Duration::from_secs(5);

/// A checked change that nobody can alter any more.
#[derive(Clone, Debug)]
pub struct Plan {
    action: Action,
    summary: String,
    losses: Losses,
    destructive: bool,
    unchanged: bool,
    stale_periods: Vec<String>,
    consequences: Vec<Consequence>,
    replacement: Option<Replacement>,
    /// Binds cursors to this plan.
    origin: String,
}

#[derive(Clone, Debug)]
enum Action {
    Change {
        review: Box<Review>,
        /// Final IDs of the provisional ones.
        created: BTreeMap<String, String>,
    },
    Restore {
        backup: Box<Snapshot>,
        /// What was stored when the plan was made.
        seen: Current,
    },
}

/// Size of the whole plan before and after restoring a backup.
#[derive(Clone, Debug, Serialize)]
pub struct Replacement {
    /// Missing if there is no readable plan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Extent>,
    pub after: Extent,
}

/// The result of a saved plan.
#[derive(Clone, Debug, Serialize)]
pub struct Applied {
    /// `saved`, or `already_stored` if there was nothing left to do.
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<&'static str>,
    /// Missing if the saved state could not be read again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub created: BTreeMap<String, String>,
    /// State before the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    /// Damaged database that was left where it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damaged_file: Option<String>,
}

impl Plan {
    /// One text that names everything important, for the question whether to save the plan. It
    /// names no students.
    pub fn summary(&self) -> &str {
        &self.summary
    }
    pub fn losses(&self) -> Losses {
        self.losses
    }
    /// Whether stored data disappears or a whole plan is replaced.
    pub fn is_destructive(&self) -> bool {
        self.destructive
    }
    /// Whether there is nothing to save.
    pub fn is_unchanged(&self) -> bool {
        self.unchanged
    }
    pub fn replacement(&self) -> Option<&Replacement> {
        self.replacement.as_ref()
    }
    /// Periods whose result becomes stale.
    pub fn stale_periods(&self) -> &[String] {
        &self.stale_periods
    }
    /// Number of consequences of each kind.
    pub fn counts(&self) -> BTreeMap<Effect, usize> {
        let mut counts = BTreeMap::new();
        for consequence in &self.consequences {
            *counts.entry(consequence.effect).or_default() += 1;
        }
        counts
    }

    /// The most important ones first.
    pub fn consequences(
        &self,
        effect: Option<Effect>,
        cursor: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Page<&Consequence>> {
        let origin = match effect {
            Some(effect) => format!("{}{}", self.origin, effect as u8),
            None => self.origin.clone(),
        };
        let start = match cursor.map(read_cursor).transpose()? {
            Some((start, bound)) if bound == origin => start,
            None => 0,
            Some(_) => {
                let message = "Der Cursor gehört zu einem anderen Plan oder Filter.";
                return Err(Error::new("invalid", message).at("cursor").into());
            }
        };
        let rows = self.consequences.iter();
        let rows = rows.filter(|c| effect.is_none_or(|wanted| wanted == c.effect));
        paginate(rows.collect(), start, &origin, limit, |row| row)
    }
}

impl Service {
    /// Check a list of operations. `base_revision` names the state the caller has seen.
    pub fn plan_changes(
        &self,
        ctx: &Context,
        base_revision: &str,
        operations: &[Operation],
    ) -> Result<Plan> {
        let expected = self.expected(ctx, base_revision)?;
        let result = review_operations(ctx, &expected, operations, |input| {
            let change = store::prepare(ctx, &expected, input).map_err(invalid)?;
            Ok(Review::new(&expected, change))
        })?;
        let losses = result.losses();
        let consequences = consequences::list(result.review(), Origin::Operations(&result));
        let created = result.created().clone();
        self::change(ctx, result.into_review(), created, losses, consequences)
    }

    /// Check planning data in the file format that are to be merged into the stored ones.
    pub fn plan_import(
        &self,
        ctx: &Context,
        base_revision: &str,
        source: impl Read,
        strict: bool,
    ) -> Result<Plan> {
        let expected = self.expected(ctx, base_revision)?;
        // The outermost text alone does not tell what is wrong with the file.
        let input = model::decode_import(ctx, source).map_err(|cause| match describe(&cause) {
            known if known.code == "internal" => {
                let message = format!("{cause:#}");
                cause.context(Error::new("invalid", &message))
            }
            _ => cause,
        })?;
        let change = store::prepare_import(ctx, &expected, &input, strict).map_err(invalid)?;
        let review = Review::new(&expected, change);
        let losses = review.losses();
        let consequences = consequences::list(&review, Origin::Import);
        self::change(ctx, review, BTreeMap::new(), losses, consequences)
    }

    /// Check a backup that is to replace everything. Also works without a plan or with a damaged
    /// one.
    pub fn plan_restore(&self, ctx: &Context, source: impl Read) -> Result<Plan> {
        // Saving would refuse it, but only after the user has agreed.
        let backup = decode_backup(ctx, source).and_then(|backup| {
            store::check_depth(&backup.input)?;
            Ok(backup)
        });
        let backup = backup.map_err(|cause| {
            let known = describe(&cause);
            if known.code != "internal" {
                return cause;
            }
            let message = format!(
                "Diese Datei ist keine vollständige Sicherung von Mittagsband oder sie ist beschädigt: {cause:#}"
            );
            cause.context(Error::new("backup_invalid", &message))
        })?;
        let seen = self.inspect_read_only(ctx)?;
        let (before, change, unchanged) = match &seen {
            Current::Readable(old) => (
                Some(Extent::of(old)),
                Some(Review::new(old, PreparedChange::replacement(old, &backup)?)),
                old.same_records(&backup),
            ),
            Current::Unreadable(_) | Current::Missing => (None, None, false),
        };
        let losses = change.as_ref().map(Review::losses).unwrap_or_default();
        let consequences = match &change {
            _ if unchanged => vec![],
            Some(change) => consequences::list(change, Origin::Backup),
            // Nothing readable to compare with, so everything in the backup is new.
            None => {
                let empty = Snapshot::default();
                let change = PreparedChange::replacement(&empty, &backup)?;
                consequences::list(&Review::new(&empty, change), Origin::Backup)
            }
        };
        let destructive = match &seen {
            Current::Readable(old) => **old != Snapshot::default() && !unchanged,
            Current::Unreadable(_) => true,
            Current::Missing => false,
        };
        let replacement = Replacement {
            before,
            after: Extent::of(&backup),
        };
        ctx.check()?;
        Ok(Plan {
            summary: if unchanged {
                summary::UNCHANGED.into()
            } else {
                summary::of_restore(&seen, &replacement, destructive)
            },
            losses,
            destructive,
            unchanged,
            stale_periods: change.map_or(vec![], |c| c.effects().stale_periods.clone()),
            consequences,
            replacement: Some(replacement),
            origin: new_id()?[..12].into(),
            action: Action::Restore {
                backup: Box::new(backup),
                seen,
            },
        })
    }

    /// Save exactly this plan. If the stored state already equals it, because of an earlier attempt
    /// or another program, that is success too, but the answer says that this call did nothing. An error means that nothing was saved,
    /// except for the code `unclear`.
    pub fn apply_plan(&self, ctx: &Context, plan: &Plan) -> Result<Applied> {
        let mut applied = Applied {
            status: "saved",
            message: None,
            revision: None,
            created: BTreeMap::new(),
            backup: None,
            damaged_file: None,
        };
        let (expected, next) = match &plan.action {
            Action::Change { review, created } => {
                applied.created.clone_from(created);
                (review.change.expected(), review.snapshot())
            }
            Action::Restore { backup, seen } => match seen {
                Current::Readable(old) => (&**old, &**backup),
                seen => {
                    if let Err(cause) = self.restore_beside(ctx, seen, backup) {
                        let same = |now: &Current| now == seen;
                        return self.refused(cause, same, backup, applied);
                    }
                    if let Current::Unreadable(path) = seen {
                        applied.damaged_file = Some(path.display().to_string());
                    }
                    applied.revision = self.stored_revision(backup);
                    return Ok(applied);
                }
            },
        };
        let current = self.read_only(ctx).map_err(explain_reading)?;
        if current != *expected || plan.unchanged {
            if !current.same_records(next) {
                return Err(conflict(&current));
            }
            applied.status = "already_stored";
            applied.message = Some(ALREADY_STORED);
            applied.revision = revision(&current).ok();
            return Ok(applied);
        }
        let same = |now: &Current| matches!(now, Current::Readable(s) if **s == *expected);
        // Before the copy, so that a refused attempt leaves none behind.
        let _lock = match &plan.action {
            Action::Restore { .. } => match self.lock_for_restore() {
                Ok(lock) => Some(lock),
                Err(cause) => return self.refused(cause, same, next, applied),
            },
            Action::Change { .. } => None,
        };
        if plan.destructive {
            let copy = self.keep_copy(ctx, expected, &copy_name(super::BEFORE_LOSS));
            let copy = copy.map_err(|cause| not_saved(cause, COPY_FAILED))?;
            applied.backup = Some(copy.display().to_string());
        }
        let saved = match &plan.action {
            Action::Change { review, .. } => {
                let database = self.open(ctx).map_err(explain);
                database.and_then(|database| database.commit(ctx, &review.change))
            }
            Action::Restore { backup, .. } => self.restore_locked(ctx, expected, backup),
        };
        if let Err(cause) = saved {
            // The copy stays, even if nothing got lost: a backup is never deleted.
            return self.after_failure(cause, expected, next, applied);
        }
        applied.revision = self.stored_revision(next);
        Ok(applied)
    }

    fn after_failure(
        &self,
        cause: anyhow::Error,
        expected: &Snapshot,
        next: &Snapshot,
        mut applied: Applied,
    ) -> Result<Applied> {
        if describe(&cause).code == "conflict" {
            let same = |now: &Current| matches!(now, Current::Readable(s) if **s == *expected);
            return self.refused(cause, same, next, applied);
        }
        self.settle(cause, expected, next, applied.backup.as_deref())?;
        applied.revision = self.stored_revision(next);
        Ok(applied)
    }

    /// Create an empty plan; `false` if there is one already. It never replaces anything.
    pub fn create_plan(&self, ctx: &Context) -> Result<(bool, Option<String>)> {
        // Asked first, because an existing plan must not be touched at all.
        if self.stored().map_err(explain)?.is_none()
            && (self.init(ctx)).map_err(|cause| not_saved(cause, CREATE_FAILED))?
        {
            return Ok((true, self.stored_revision(&Snapshot::default())));
        }
        let current = self.read_only(ctx).map_err(explain_reading)?;
        Ok((false, Some(revision(&current)?)))
    }

    /// The stored state, provided that the caller knows it.
    pub(super) fn expected(&self, ctx: &Context, base_revision: &str) -> Result<Snapshot> {
        let current = self.read_only(ctx).map_err(explain_reading)?;
        if revision(&current)? != base_revision {
            return Err(conflict(&current));
        }
        Ok(current)
    }

    /// Like [`Service::inspect`], but changes nothing in the data directory.
    fn inspect_read_only(&self, ctx: &Context) -> Result<Current> {
        let Some(path) = self.stored().map_err(explain)? else {
            return Ok(Current::Missing);
        };
        match self.read_only(ctx) {
            Ok(snapshot) => Ok(Current::Readable(Box::new(snapshot))),
            Err(cause) if is_damaged(&cause) => Ok(Current::Unreadable(path)),
            Err(cause) => Err(explain(cause)),
        }
    }

    /// Nothing was saved. A conflict can have three reasons: another program holds the lock and
    /// the plan still fits, it has stored just this state, or a different one.
    fn refused(
        &self,
        cause: anyhow::Error,
        same: impl Fn(&Current) -> bool,
        next: &Snapshot,
        mut applied: Applied,
    ) -> Result<Applied> {
        let error = describe(&cause);
        if error.code != "conflict" {
            return Err(not_saved(cause, RESTORE_FAILED));
        }
        let ctx = Context::background().with_timeout(READ_BACK);
        match self.inspect_read_only(&ctx) {
            Ok(now) if same(&now) => {
                Err(cause.context(Error::new("database_in_use", &error.message)))
            }
            Ok(Current::Readable(now)) if now.same_records(next) => {
                applied.status = "already_stored";
                // A copy made before this attempt is still a good backup.
                applied.message = Some(if applied.backup.is_some() {
                    STORED_MEANWHILE
                } else {
                    ALREADY_STORED
                });
                applied.revision = revision(&now).ok();
                Ok(applied)
            }
            _ => Err(cause),
        }
    }

    /// What became of a change. Only an error of the last step leaves that open.
    pub(super) fn outcome(
        &self,
        saved: Result<Snapshot>,
        expected: &Snapshot,
        next: &Snapshot,
    ) -> Result<Snapshot> {
        match saved {
            Err(cause) if store::is_open(&cause) => self.settle(cause, expected, next, None),
            saved => saved.map_err(explain_lock),
        }
    }

    /// Saving reported an error. Only the stored state tells what that means.
    fn settle(
        &self,
        cause: anyhow::Error,
        expected: &Snapshot,
        next: &Snapshot,
        backup: Option<&str>,
    ) -> Result<Snapshot> {
        let started = Instant::now();
        let code = describe(&cause).code;
        if !["internal", "time_limit", "canceled"].contains(&code.as_str()) {
            return Err(cause);
        }
        let ctx = Context::background().with_timeout(READ_BACK);
        match self.read_only(&ctx) {
            Ok(stored) if stored.same_records(next) => {
                crate::journal::failure(store::SETTLED, started, &cause);
                Ok(stored)
            }
            // A failed last step is the reason, even if someone has canceled meanwhile.
            Ok(stored) if stored == *expected && store::is_open(&cause) => {
                Err(cause.context(Error::new("not_saved", SAVE_FAILED)))
            }
            Ok(stored) if stored == *expected => Err(not_saved(explain(cause), SAVE_FAILED)),
            _ => {
                let copy = backup.map_or(String::new(), |path| {
                    format!(" Der vorherige Stand liegt hier: {path}")
                });
                let message = format!(
                    "Ob die Änderung gespeichert wurde, ist unklar. Bitte den Stand neu lesen.{copy}"
                );
                Err(cause.context(Error::new("unclear", &message)))
            }
        }
    }

    /// Of a state that was just saved, unless another program has changed it since.
    pub(super) fn stored_revision(&self, saved: &Snapshot) -> Option<String> {
        let ctx = Context::background().with_timeout(READ_BACK);
        let stored = self.read_only(&ctx).ok()?;
        stored.same_records(saved).then(|| revision(&stored).ok())?
    }
}

const ALREADY_STORED: &str = "Die Planung enthielt genau diesen Stand schon, durch einen früheren Aufruf oder ein anderes Programm. Dieser Aufruf hat nichts gespeichert und keine Sicherung angelegt.";
const STORED_MEANWHILE: &str = "Ein anderes Programm hat genau diesen Stand inzwischen gespeichert. Dieser Aufruf hat nichts gespeichert, aber vorher eine Sicherung angelegt.";
pub(super) const COPY_FAILED: &str = "Von der jetzigen Planung ließ sich keine Sicherung anlegen. Es wurde nichts geändert. Prüfen Sie, ob auf dem Datenträger noch Platz ist und ob Sie im Datenordner schreiben dürfen.";
const SAVE_FAILED: &str = "Die Änderung ließ sich nicht speichern, die Planung ist unverändert. Prüfen Sie, ob auf dem Datenträger noch Platz ist und ob Sie im Datenordner schreiben dürfen.";
const RESTORE_FAILED: &str = "Die Sicherung ließ sich nicht einspielen, es wurde nichts geändert. Prüfen Sie, ob auf dem Datenträger noch Platz ist und ob Sie im Datenordner schreiben dürfen.";
const CREATE_FAILED: &str =
    "Die Planung ließ sich nicht anlegen. Prüfen Sie, ob Sie im Datenordner schreiben dürfen.";

/// Explain what the core does not already explain itself.
pub(super) fn not_saved(cause: anyhow::Error, message: &'static str) -> anyhow::Error {
    match describe(&cause).code.as_str() {
        "internal" | "database_unreadable" | "backup_unreadable" | "backup_invalid" => {
            cause.context(Error::new("not_saved", message))
        }
        _ => cause,
    }
}

fn conflict(current: &Snapshot) -> anyhow::Error {
    let message = "Die Planung wurde inzwischen geändert. Es wurde nichts gespeichert. Bitte neu lesen und neu planen.";
    let error = Error::new("conflict", message);
    match revision(current) {
        Ok(revision) => error.about("base_revision", revision).into(),
        Err(_) => error.into(),
    }
}

/// The time zone of the user is not known here.
pub(super) fn copy_name(occasion: &str) -> String {
    let now = jiff::Timestamp::now().as_second();
    let now = jiff::Timestamp::from_second(now).unwrap_or_default();
    let digits = now
        .to_string()
        .replace([':', 'T'], "-")
        .replace('Z', "-UTC");
    format!("{occasion}-{digits}")
}

fn change(
    ctx: &Context,
    review: Review,
    created: BTreeMap<String, String>,
    losses: Losses,
    consequences: Vec<Consequence>,
) -> Result<Plan> {
    let unchanged = review.snapshot().same_records(review.change.expected());
    let summary = if unchanged {
        summary::of_nothing(&consequences)
    } else {
        summary::of_change(&review, losses, &consequences)
    };
    ctx.check()?;
    Ok(Plan {
        summary,
        losses,
        destructive: !losses.is_empty(),
        unchanged,
        stale_periods: review.effects().stale_periods.clone(),
        consequences,
        replacement: None,
        origin: new_id()?[..12].into(),
        action: Action::Change {
            review: Box::new(review),
            created,
        },
    })
}
