//! Public errors with stable codes.
use crate::{feasibility, optimization, solver, store};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Error {
    pub code: String,
    pub message: String,
    /// The form field to correct.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}
impl Error {
    /// `code` steht im Betriebsprotokoll und ist deshalb immer ein fester Text.
    pub fn new(code: &'static str, message: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            field: None,
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}

/// Public error classification; the caller keeps the original anyhow error chain.
pub fn describe(err: &anyhow::Error) -> Error {
    if let Some(known) = err.downcast_ref::<Error>() {
        return known.clone();
    }
    if let Some(schema) = err.downcast_ref::<store::SchemaError>() {
        return Error::new("schema_incompatible", &schema.to_string());
    }
    if let Some(change) = err.downcast_ref::<store::ChangeError>() {
        return Error {
            code: change.code.clone(),
            message: change.message.clone(),
            field: None,
        };
    }
    if err.is::<feasibility::InfeasibleError>() {
        return Error::new(
            "infeasible",
            "Es gibt nicht genügend zulässige Plätze für alle Schüler.",
        );
    }
    if err.is::<crate::context::Cancelled>() {
        return Error::new("canceled", "Der Vorgang wurde abgebrochen.");
    }
    if err.is::<crate::context::DeadlineExceeded>() {
        return Error::new("time_limit", "Das Zeitbudget ist abgelaufen.");
    }
    if err.is::<solver::ConsentRequired>() {
        return Error::new(
            "consent_required",
            "Für diesen Download ist eine ausdrückliche Zustimmung erforderlich.",
        );
    }
    if let Some(error) = err.downcast_ref::<solver::InstallError>() {
        let code = match error {
            solver::InstallError::Download => "solver_download",
            solver::InstallError::Checksum => "solver_checksum",
            solver::InstallError::Damaged => "solver_damaged",
            solver::InstallError::Storage => "solver_storage",
        };
        return Error::new(code, &error.to_string());
    }
    if err.is::<optimization::CannotStart>() {
        return Error::new(
            "solver_start",
            "HiGHS lässt sich auf diesem Rechner nicht starten. Möglicherweise blockieren der Virenschutz oder die Rechnerverwaltung das Programm.",
        );
    }
    Error::new("internal", "Der Vorgang konnte nicht abgeschlossen werden.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_error_codes_retain_original_error_chain() {
        let cases: Vec<(anyhow::Error, &str)> = vec![
            (
                store::SchemaError {
                    version: Some(4),
                    cause: None,
                }
                .into(),
                "schema_incompatible",
            ),
            (crate::context::Cancelled.into(), "canceled"),
            (crate::context::DeadlineExceeded.into(), "time_limit"),
            (solver::ConsentRequired.into(), "consent_required"),
            (
                store::ChangeError {
                    code: "referenced".into(),
                    message: "verwendet".into(),
                }
                .into(),
                "referenced",
            ),
            (Error::new("invalid", "ungültig").into(), "invalid"),
            (anyhow::anyhow!("private DB path"), "internal"),
        ];
        for (err, code) in cases {
            let wrapped = err.context("Anwendung");
            let public = describe(&wrapped);
            assert_eq!(public.code, code);
            assert!(
                !serde_json::to_string(&public)
                    .unwrap()
                    .contains("private DB path")
            );
        }
    }
}
