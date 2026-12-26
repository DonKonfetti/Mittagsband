//! Public errors with stable codes.
use super::OperationErrors;
use crate::{feasibility, store};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Error {
    pub code: String,
    pub message: String,
    /// The form field to correct.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// IDs of the stored records concerned, by the name of the field that takes them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub references: BTreeMap<String, Vec<String>>,
}
impl Error {
    /// `code` steht im Betriebsprotokoll und ist deshalb immer ein fester Text.
    pub fn new(code: &'static str, message: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            field: None,
            references: BTreeMap::new(),
        }
    }

    /// Name a record that helps to correct the mistake.
    pub fn about(mut self, field: &str, id: impl Into<String>) -> Self {
        let ids = self.references.entry(field.into()).or_default();
        ids.push(id.into());
        self
    }

    /// Name the field to correct.
    pub fn at(self, field: impl Into<String>) -> Self {
        let field = Some(field.into());
        Self { field, ..self }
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
    if let Some(operations) = err.downcast_ref::<OperationErrors>() {
        return operations.first().error.clone();
    }
    if let Some(schema) = err.downcast_ref::<store::SchemaError>() {
        return Error::new("schema_incompatible", &schema.to_string());
    }
    if let Some(change) = err.downcast_ref::<store::ChangeError>() {
        return Error {
            code: change.code.clone(),
            message: change.message.clone(),
            field: None,
            references: BTreeMap::new(),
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
