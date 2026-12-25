//! Die Werkzeuge: Name, Beschreibung, Eingabe und der Bericht des Kerns, der sie beantwortet.
use crate::{
    guide::{self, GuideQuery},
    schema,
};
use anyhow::Result;
use mittagsband_core::{
    application::{
        Error, Service,
        reports::{
            AnalysisQuery, CourseQuery, ResultQuery, StudentQuery, WishOptionQuery, WishQuery,
        },
    },
    context::Context,
    domain,
};
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::sync::Arc;

pub struct Entry {
    pub name: &'static str,
    title: &'static str,
    /// Das Wichtigste zuerst: Manche Agenten kürzen.
    description: &'static str,
    schema: fn() -> JsonObject,
    /// Beantwortet einen Aufruf; die Eingabe ist JSON-Text.
    answer: fn(&Service, &Context, &str) -> Result<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

pub const TOOLS: [Entry; 8] = [
    Entry {
        name: "get_overview",
        title: "Übersicht",
        description: "Einstieg in jede Aufgabe: Schuljahre und Perioden mit Kennungen, Anzahlen und Ergebnisstand, Einstellungen, Datenordner und was zu einer fertigen Planung noch fehlt (open_steps). Nennt keine Schüler.",
        schema: schema::of::<NoArguments>,
        answer: |service, ctx, input| {
            let NoArguments {} = arguments(input)?;
            json(&service.overview(ctx)?)
        },
    },
    Entry {
        name: "get_guide",
        title: "Handbuch",
        description: "Handbuch zu einem Thema: Datenmodell, Bedingungen, Wünsche, Punkte und Ziele, Ergebnisse, Schrittfolgen. Lies model, bevor du Daten deutest, und scoring oder results, bevor du eine Verteilung erklärst.",
        schema: schema::of::<GuideQuery>,
        answer: |_, _, input| {
            let query: GuideQuery = arguments(input)?;
            Ok(query.topic.text().into())
        },
    },
    Entry {
        name: "find_students",
        title: "Schüler suchen",
        description: "Schüler einer Periode oder eines Schuljahres nach Name, Klasse, Stammgruppe, Status, Merkmal oder fehlenden Wünschen suchen. Liefert die Kennungen (student_id) für andere Werkzeuge; same_name_exists warnt vor gleichen Namen. total ist die Gesamtzahl der Treffer, weitere folgen mit next_cursor.",
        schema: schema::of::<StudentQuery>,
        answer: |service, ctx, input| {
            json(&service.reader(ctx)?.find_students(&arguments(input)?)?)
        },
    },
    Entry {
        name: "list_courses",
        title: "Kurse und Angebote",
        description: "Kurse einer Periode mit ihren Angeboten je Wochentag: Kennungen, Bedingungen, Plätze (max_participants) und Zahl der Wünsche je Priorität. days nennt je Tag die Teilnehmer und die Summe der Plätze. Wer einen Kurs besucht, steht in get_results.",
        schema: schema::of::<CourseQuery>,
        answer: |service, ctx, input| json(&service.reader(ctx)?.list_courses(&arguments(input)?)?),
    },
    Entry {
        name: "get_wishes",
        title: "Wünsche",
        description: "Eingetragene Wünsche einer Periode, je Schüler und Wochentag eine Liste mit Priorität 1 zuerst; einschränkbar auf Schüler, Tag oder Angebot. Schüler ohne Wunsch fehlen hier und stehen in find_students mit without_wishes.",
        schema: schema::of::<WishQuery>,
        answer: |service, ctx, input| json(&service.reader(ctx)?.wishes(&arguments(input)?)?),
    },
    Entry {
        name: "get_wish_options",
        title: "Wählbare Angebote",
        description: "Alle Angebote für einen einzelnen Schüler je Wochentag, zulässige zuerst; bei unzulässigen steht der Grund. Enthält auch seine bisherigen Wünsche. total zählt die Angebote, weitere folgen mit next_cursor; ein Tag ohne Angebote zählt wie eines.",
        schema: schema::of::<WishOptionQuery>,
        answer: |service, ctx, input| json(&service.reader(ctx)?.wish_options(&arguments(input)?)?),
    },
    Entry {
        name: "analyze_period",
        title: "Machbarkeit prüfen",
        description: "Prüft, ob an jedem Tag alle Teilnehmer gleichzeitig einen zulässigen Platz finden können, unabhängig von Wünschen und Ergebnis. Bei einem Engpass: fehlende Plätze, betroffene Klassen und die einzigen Angebote, die diesen Schülern offenstehen. Namen nur mit students_on_weekday.",
        schema: schema::of::<AnalysisQuery>,
        answer: |service, ctx, input| json(&service.reader(ctx)?.analyze(ctx, &arguments(input)?)?),
    },
    Entry {
        name: "get_results",
        title: "Ergebnisse",
        description: "Gespeicherte Verteilung einer Periode in einer von vier Ansichten (view): Kennzahlen ohne Namen, Kurslisten, Schülerlisten oder Nachweis der Berechnung. Steht warning in der Antwort, gib die Liste nicht als aktuell aus.",
        schema: schema::of::<ResultQuery>,
        answer: |service, ctx, input| json(&service.reader(ctx)?.results(ctx, &arguments(input)?)?),
    },
];

impl Entry {
    /// Wie `answer`, aber nie nach Abbruch oder Zeitlimit; nicht jeder Schritt prüft beides selbst.
    pub fn run(&self, service: &Service, ctx: &Context, input: &str) -> Result<String> {
        let result = (self.answer)(service, ctx, input);
        ctx.check()?;
        result
    }

    pub fn describe(&self) -> Tool {
        // Fehlende Hinweise gelten bei MCP als „zerstörend“ und „nach außen gerichtet“.
        let hints = ToolAnnotations::from_raw(
            Some(self.title.into()),
            Some(true),
            Some(false),
            Some(true),
            Some(false),
        );
        Tool::new(self.name, self.description, Arc::new((self.schema)())).with_annotations(hints)
    }
}

/// Über den Text, damit Zahlen genau so ankommen, wie der Agent sie geschrieben hat.
fn arguments<T: DeserializeOwned>(input: &str) -> Result<T> {
    let read = || domain::from_json_value(&domain::parse_json_value(input)?);
    read().map_err(|error| {
        let message = format!("Die Angaben passen nicht zum Werkzeug: {error}");
        Error::new("invalid", &message).into()
    })
}

fn json(value: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string(value)?)
}

/// Fachfehler als Ergebnis, damit der Agent sie lesen und seine Angaben berichtigen kann.
#[derive(Serialize)]
pub struct Failure {
    #[serde(flatten)]
    error: Error,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
}

impl Failure {
    pub fn new(error: Error) -> Self {
        let hint = match (error.code.as_str(), error.field.as_deref()) {
            ("not_found", Some("period_id" | "start_year")) => {
                "Kennungen der Perioden und Schuljahre stehen in get_overview."
            }
            ("not_found", Some("student_id")) => {
                "Kennungen der Schüler liefert find_students; mit period_id nur die Teilnehmer."
            }
            ("not_found", Some("course_id" | "offer_id" | "weekday")) => {
                "Kurse, Angebote und Tage der Periode stehen in list_courses."
            }
            ("not_initialized", _) => {
                "Der Benutzer legt die Planung in der Oberfläche oder mit „mittagsband init“ an. Der Server kann das nicht."
            }
            _ => return Self { error, hint: None },
        };
        Self {
            error,
            hint: Some(hint),
        }
    }

    pub fn text(&self) -> String {
        json(self).unwrap_or_default()
    }
}

/// Alle Themen des Handbuchs, auch als Ressourcen.
pub fn guide_topic(uri: &str) -> Option<guide::Topic> {
    let name = uri.strip_prefix(guide::URI)?;
    guide::Topic::ALL
        .into_iter()
        .find(|topic| topic.name() == name)
}
