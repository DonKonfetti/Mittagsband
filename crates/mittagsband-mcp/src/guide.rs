//! Handbuch für Agenten. Es fasst Planung und Datenformat zusammen; maßgeblich bleiben diese.
use schemars::JsonSchema;
use serde::Deserialize;

/// Claude Code kürzt nach 4.096 Zeichen, und Codex wertet vor allem die ersten 512 aus. Der erste
/// Absatz muss deshalb allein genügen.
pub const INSTRUCTIONS: &str = include_str!("../guide/instructions.md");

pub const URI: &str = "mittagsband://guide/";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuideQuery {
    /// model: Datenmodell und Wörterbuch. conditions: Bedingungen und Merkmale. wishes: Wünsche. operations: Änderungen planen und speichern. files: Sicherung, Import, Listen als Datei. allocation: Verteilen, abfragen, ersetzen, abbrechen. scoring: Punkte, Ziele der Verteilung und Ausgleich. results: Ergebnisse und Beweislage. workflows: Schrittfolgen für häufige Fragen.
    pub topic: Topic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    Model,
    Conditions,
    Wishes,
    Operations,
    Files,
    Allocation,
    Scoring,
    Results,
    Workflows,
}

impl Topic {
    pub const ALL: [Self; 9] = [
        Self::Model,
        Self::Conditions,
        Self::Wishes,
        Self::Operations,
        Self::Files,
        Self::Allocation,
        Self::Scoring,
        Self::Results,
        Self::Workflows,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Conditions => "conditions",
            Self::Wishes => "wishes",
            Self::Operations => "operations",
            Self::Files => "files",
            Self::Allocation => "allocation",
            Self::Scoring => "scoring",
            Self::Results => "results",
            Self::Workflows => "workflows",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Model => include_str!("../guide/model.md"),
            Self::Conditions => include_str!("../guide/conditions.md"),
            Self::Wishes => include_str!("../guide/wishes.md"),
            Self::Operations => include_str!("../guide/operations.md"),
            Self::Files => include_str!("../guide/files.md"),
            Self::Allocation => include_str!("../guide/allocation.md"),
            Self::Scoring => include_str!("../guide/scoring.md"),
            Self::Results => include_str!("../guide/results.md"),
            Self::Workflows => include_str!("../guide/workflows.md"),
        }
    }

    /// Überschrift der ersten Zeile.
    pub fn title(self) -> &'static str {
        let line = self.text().lines().next().unwrap_or_default();
        line.trim_start_matches('#').trim()
    }
}
