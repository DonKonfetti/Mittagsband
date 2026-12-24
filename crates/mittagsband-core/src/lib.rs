//! Gemeinsame Fachlogik, Persistenz und Anwendungsfälle für CLI und Desktop.
//! Die Bibliothek enthält keine HTTP- oder Oberflächenabhängigkeiten.

pub mod application;
pub mod config;
pub mod context;
pub mod domain;
pub mod feasibility;
pub mod journal;
pub mod model;
pub mod optimization;
pub mod results;
pub mod solver;
pub mod store;
pub mod validation;
