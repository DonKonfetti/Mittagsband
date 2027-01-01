//! Planung sichern und eine Sicherung einspielen, auch auf einem neuen Rechner oder wenn die
//! gespeicherte Datei nicht mehr lesbar ist.
use crate::{
    app::{App, lock},
    logging,
};
use anyhow::{Result, ensure};
use mittagsband_core::{
    application::{self, Current, Error, describe, read_backup},
    context::Context,
    store::Snapshot,
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Geprüfte Sicherung, die auf die Zustimmung des Benutzers wartet.
pub struct Pending {
    /// Bindet die Zustimmung an die gezeigte Vorschau.
    id: String,
    backup: Snapshot,
    /// Gespeicherter Stand, den die Rückfrage zeigt.
    current: Current,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Restored {
    /// Wo der vorherige Stand oder die unlesbare Datei liegt.
    pub kept: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Contents {
    pub years: Vec<i16>,
    pub periods: usize,
    pub students: usize,
    pub courses: usize,
    pub wishes: usize,
    pub allocated: usize,
}

/// Kopie, die Mittagsband vor dem Ersetzen oder Verlust von Daten selbst angelegt hat.
#[derive(Debug, PartialEq, Serialize)]
pub struct Kept {
    pub name: String,
    /// Millisekunden seit 1970; die Oberfläche kennt die Zeitzone.
    pub written: u64,
    pub occasion: String,
}

impl Kept {
    fn of(copy: application::KeptCopy) -> Self {
        let since = copy.written.duration_since(SystemTime::UNIX_EPOCH);
        let millis = since.unwrap_or_default().as_millis();
        let occasions = [
            (BEFORE_RESTORE, "Vor dem Einspielen einer Sicherung"),
            (
                application::BEFORE_LOSS,
                "Bevor ein KI-Agent Daten ersetzte oder löschte",
            ),
            (
                application::BEFORE_ALLOCATION,
                "Bevor ein KI-Agent neu verteilte",
            ),
        ];
        let mut occasions = occasions.into_iter();
        let known = occasions.find(|(prefix, _)| copy.name.starts_with(prefix));
        Self {
            written: u64::try_from(millis).unwrap_or(u64::MAX),
            // Der Benutzer kann auch selbst etwas hineingelegt haben.
            occasion: known.map_or_else(|| copy.name.clone(), |(_, text)| text.into()),
            name: copy.name,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub id: String,
    pub file: String,
    pub backup: Contents,
    /// Fehlt, wenn es keine lesbare Planung gibt.
    pub current: Option<Contents>,
    pub replaces: Replaces,
}

/// Was die Sicherung ersetzen würde.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Replaces {
    /// Keine oder eine völlig leere Planung.
    Nothing,
    Plan,
    Unreadable,
}

impl Contents {
    fn of(snapshot: &Snapshot) -> Self {
        let input = &snapshot.input;
        let mut years: Vec<_> = input.school_years.iter().map(|y| y.start_year).collect();
        years.sort_unstable();
        Self {
            years,
            periods: input.periods.len(),
            students: input.students.len(),
            courses: input.courses.len(),
            wishes: input.wishes.len(),
            allocated: snapshot.allocation_runs.len(),
        }
    }
}

const BEFORE_RESTORE: &str = "vor-dem-Einspielen";

fn context() -> Context {
    Context::background().with_timeout(Duration::from_secs(60))
}

/// Datum und Uhrzeit für Dateinamen kommen aus der Oberfläche, die die Zeitzone kennt.
fn check_stamp(stamp: &str) -> Result<()> {
    let valid = |c: char| c.is_ascii_digit() || c == '-';
    ensure!(
        !stamp.is_empty() && stamp.len() <= 20 && stamp.chars().all(valid),
        "Ungültiger Zeitstempel"
    );
    Ok(())
}

pub fn file_name(stamp: &str) -> Result<String> {
    check_stamp(stamp)?;
    Ok(format!("Mittagsband-Sicherung-{stamp}.json"))
}

/// Verständlich melden, was der Kern nicht schon selbst erklärt.
fn storage(cause: anyhow::Error) -> anyhow::Error {
    match describe(&cause).code.as_str() {
        "internal" | "backup_unreadable" | "backup_invalid" => cause.context(Error::new(
            "backup_storage",
            "Die Sicherung ließ sich hier nicht speichern. Wählen Sie bitte einen anderen Ordner oder Datenträger.",
        )),
        _ => cause,
    }
}

fn not_restored(cause: anyhow::Error) -> anyhow::Error {
    if describe(&cause).code != "internal" {
        return cause;
    }
    cause.context(Error::new(
        "backup_storage",
        "Die Sicherung ließ sich nicht einspielen, es wurde nichts geändert. Prüfen Sie, ob auf dem Datenträger mit der Planung noch Platz ist und ob Sie dort schreiben dürfen.",
    ))
}

fn shown(path: PathBuf) -> String {
    path.display().to_string()
}

impl App {
    /// Speichert den Stand der Datei, also auch Änderungen durch die CLI.
    pub fn save_backup(&self, chosen: &Path) -> Result<String> {
        self.require_own()?;
        // Beim Beenden wartet das Programm darauf.
        let _writing = lock(&self.writing);
        let mut target = chosen.to_path_buf();
        // Nicht jeder Dateidialog ergänzt die Endung; nach einer anderen Datei hat er nicht gefragt.
        let named = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case("json");
        if target.extension().is_some_and(named) {
            self.service.export_backup(&context(), &target)
        } else {
            target.as_mut_os_string().push(".json");
            self.service.export_new_backup(&context(), &target)
        }
        .map_err(storage)?;
        Ok(shown(target))
    }

    /// Sicherung lesen und prüfen; ändert noch nichts. Verglichen wird mit der Datei selbst:
    /// Der angezeigte Stand kann veraltet sein, wenn die CLI etwas geändert hat.
    pub fn read_backup(&self, file: &Path) -> Result<Preview> {
        self.require_own()?;
        let ctx = context();
        let backup = read_backup(&ctx, file)?;
        let current = {
            let _writing = lock(&self.writing);
            self.service.inspect(&ctx)?
        };
        let preview = Preview {
            id: application::new_id()?,
            file: file.display().to_string(),
            backup: Contents::of(&backup),
            current: match &current {
                Current::Readable(snapshot) => Some(Contents::of(snapshot)),
                Current::Unreadable(_) | Current::Missing => None,
            },
            replaces: match &current {
                Current::Readable(old) if **old != Snapshot::default() => Replaces::Plan,
                Current::Unreadable(_) => Replaces::Unreadable,
                _ => Replaces::Nothing,
            },
        };
        *lock(&self.pending) = Some(Pending {
            id: preview.id.clone(),
            backup,
            current,
        });
        Ok(preview)
    }

    /// Die automatischen Kopien, die neueste zuerst.
    pub fn copies(&self) -> Result<Vec<Kept>> {
        self.require_own()?;
        Ok(self.service.copies()?.into_iter().map(Kept::of).collect())
    }

    /// Wie [`Self::read_backup`] für eine automatische Kopie.
    pub fn read_copy(&self, name: &str) -> Result<Preview> {
        self.require_own()?;
        self.read_backup(&self.service.copy_path(name)?)
    }

    /// Liefert die übrigen Kopien.
    pub fn delete_copy(&self, name: &str) -> Result<Vec<Kept>> {
        self.require_own()?;
        self.service.delete_copy(name)?;
        self.copies()
    }

    /// Der Benutzer hat abgelehnt.
    pub fn discard_backup(&self, id: &str) {
        lock(&self.pending).take_if(|p| p.id == id);
    }

    /// Die Sicherung einspielen, deren Vorschau der Benutzer zugestimmt hat.
    pub fn restore_backup(&self, id: &str, stamp: &str) -> Result<Restored> {
        self.require_own()?;
        check_stamp(stamp)?;
        let pending = lock(&self.pending).take_if(|p| p.id == id);
        let Pending {
            backup, current, ..
        } = pending
            .ok_or_else(|| Error::new("conflict", "Bitte wählen Sie die Sicherung noch einmal."))?;
        logging::allow();
        let ctx = context();
        let _writing = lock(&self.writing);
        let old = match current {
            Current::Readable(old) => old,
            seen => {
                self.service
                    .restore_beside(&ctx, &seen, &backup)
                    .map_err(not_restored)?;
                // Ab hier ist sie eingespielt; ob sie sich öffnen lässt, zeigt das Neuladen.
                self.clear();
                let kept = match seen {
                    Current::Unreadable(path) => Some(shown(path)),
                    _ => None,
                };
                return Ok(Restored { kept });
            }
        };
        let name = format!("{BEFORE_RESTORE}-{stamp}");
        let kept = (*old != Snapshot::default())
            .then(|| self.service.keep_copy(&ctx, &old, &name))
            .transpose()
            .map_err(|cause| {
                let message = "Von der jetzigen Planung ließ sich keine Kopie anlegen. Es wurde nichts geändert.";
                match describe(&cause).code.as_str() {
                    "internal" | "backup_unreadable" => {
                        cause.context(Error::new("backup_storage", message))
                    }
                    _ => cause,
                }
            })?
            .map(shown);
        let restored = self.service.restore(&ctx, &old, &backup);
        restored.map_err(|cause| match (&kept, describe(&cause)) {
            (Some(kept), known) if known.code == "unclear" => {
                let message = format!("{} Die vorherige Planung liegt hier: {kept}", known.message);
                cause.context(Error::new("unclear", &message))
            }
            _ => cause,
        })?;
        self.clear();
        Ok(Restored { kept })
    }

    /// Beispieldaten verschwinden beim Schließen; dort wäre eine echte Planung verloren.
    fn require_own(&self) -> Result<()> {
        if self.is_example() {
            return Err(Error::new(
                "invalid",
                "Mit Beispieldaten sind keine Sicherungen möglich.",
            )
            .into());
        }
        Ok(())
    }
}
