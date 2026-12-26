//! Die Werkzeuge: Name, Beschreibung, Eingabe und der Vorgang des Kerns dahinter.
use crate::{
    guide::{self, GuideQuery},
    plans::{Known, Plans},
    schema,
};
use anyhow::Result;
use mittagsband_core::{
    application::{
        Applied, Consequence, Effect, Error, Exchange, ExportQuery, OperationError,
        OperationErrors, Plan, Replacement, Service, decode_operations, describe,
        reports::{
            AnalysisQuery, CourseQuery, Overview, ResultQuery, StudentQuery, WishOptionQuery,
            WishQuery,
        },
    },
    context::Context,
    domain::{self, JsonValue},
    journal,
    store::Losses,
};
use rmcp::model::{JsonObject, MetaObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, sync::Arc};

/// Längere Antworten zeigt Claude Code dem Modell nicht mehr vollständig.
const LONGEST: usize = 40_000;

/// Womit die Werkzeuge arbeiten.
pub struct Desk {
    pub service: Service,
    pub plans: Plans,
    pub exchange: Exchange,
}

/// Danach richten sich die Freigaben der Agenten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Ändert nichts, auch wenn dabei ein Plan entsteht.
    Read,
    /// Legt Neues an und lässt Vorhandenes in Ruhe.
    Add,
    /// Überschreibt vorhandene Werte.
    Change,
    /// Entfernt Daten.
    Destroy,
}

impl Access {
    /// Ob nach Abbruch oder Zeitlimit etwas gespeichert sein kann.
    pub fn writes(self) -> bool {
        self != Self::Read
    }
}

pub struct Entry {
    pub name: &'static str,
    title: &'static str,
    pub access: Access,
    /// Das Wichtigste zuerst: Manche Agenten kürzen.
    description: &'static str,
    schema: fn() -> JsonObject,
    /// Beantwortet einen Aufruf; die Eingabe ist JSON-Text.
    answer: fn(&Desk, &Context, &str) -> Result<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

/// Die Operationen prüft der Kern einzeln und nennt die Stelle jedes Fehlers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeRequest {
    base_revision: String,
    operations: JsonValue,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ImportRequest {
    /// revision aus get_overview oder der letzten Antwort; schützt vor inzwischen geänderten Daten.
    base_revision: String,
    /// JSON-Datei in austausch oder einem freigegebenen Ordner aus get_overview.
    file: Option<String>,
    /// Statt file die Planungsdaten selbst, siehe get_guide files.
    #[schemars(with = "Option<BTreeMap<String, serde_json::Value>>")]
    data: Option<JsonValue>,
    /// true: Ein unzulässiger Wunsch verhindert den ganzen Import. Sonst wird er ausgelassen und in den Folgen genannt.
    strict: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RestoreRequest {
    /// Sicherung (.json) in austausch, sicherungen oder einem freigegebenen Ordner; für sicherungen den vollständigen Pfad.
    file: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanQuery {
    plan_id: String,
    /// Nur diese Folgen: lost entfernt, rejected unzulässig, left_out ausgelassen, stale veraltet, notice Hinweis, changed geändert, taken_over übernommen, created neu.
    effect: Option<Effect>,
    /// next_cursor der vorigen Seite, sonst weglassen.
    cursor: Option<String>,
    /// Einträge je Seite, 1 bis 200, sonst 50.
    #[schemars(range(min = 1, max = 200))]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ApplyRequest {
    plan_id: String,
    /// summary des Plans, wörtlich; der Benutzer liest sie in der Freigabe.
    summary: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DestructiveRequest {
    plan_id: String,
    /// summary des Plans, wörtlich; der Benutzer liest sie in der Freigabe.
    summary: String,
    /// losses des Plans, unverändert; {} beim Ersetzen durch eine Sicherung ohne Verluste.
    expected_losses: Losses,
}

#[derive(Serialize)]
struct Start {
    #[serde(flatten)]
    overview: Overview,
    exchange_directories: Vec<String>,
}

/// Antwort auf jede Vorschau und auf `get_plan`.
#[derive(Serialize)]
struct Preview<'a> {
    status: &'static str,
    plan_id: &'a str,
    expires_in_seconds: u64,
    /// Werkzeug, das diesen Plan speichert.
    /// Fehlt, wenn es nichts zu speichern gibt.
    #[serde(skip_serializing_if = "Option::is_none")]
    requires: Option<&'static str>,
    summary: &'a str,
    losses: Losses,
    #[serde(skip_serializing_if = "Option::is_none")]
    replacement: Option<&'a Replacement>,
    stale_periods: &'a [String],
    consequences_by_effect: BTreeMap<Effect, usize>,
    total: usize,
    items: Vec<&'a Consequence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
    next_step: &'static str,
}

pub const TOOLS: [Entry; 16] = [
    Entry {
        name: "get_overview",
        title: "Übersicht",
        access: Access::Read,
        description: "Einstieg in jede Aufgabe: Schuljahre und Perioden mit Kennungen, Anzahlen und Ergebnisstand, revision für Änderungen, Einstellungen, Ordner und was zu einer fertigen Planung noch fehlt (open_steps). Nennt keine Schüler.",
        schema: schema::of::<NoArguments>,
        answer: |desk, ctx, input| {
            let NoArguments {} = arguments(input)?;
            let directories = desk.exchange.directories();
            json(&Start {
                overview: desk.service.overview(ctx)?,
                exchange_directories: directories.map(|d| d.display().to_string()).collect(),
            })
        },
    },
    Entry {
        name: "get_guide",
        title: "Handbuch",
        access: Access::Read,
        description: "Handbuch zu einem Thema: Datenmodell, Bedingungen, Wünsche, Änderungen (operations), Dateien, Punkte und Ziele, Ergebnisse, Schrittfolgen. Lies model, bevor du Daten deutest, operations vor der ersten Änderung und scoring oder results, bevor du eine Verteilung erklärst.",
        schema: schema::of::<GuideQuery>,
        answer: |_, _, input| {
            let query: GuideQuery = arguments(input)?;
            Ok(query.topic.text().into())
        },
    },
    Entry {
        name: "find_students",
        title: "Schüler suchen",
        access: Access::Read,
        description: "Schüler einer Periode oder eines Schuljahres nach Name, Klasse, Stammgruppe, Status, Merkmal oder fehlenden Wünschen suchen. Liefert die Kennungen (student_id) für andere Werkzeuge; same_name_exists warnt vor gleichen Namen. total ist die Gesamtzahl der Treffer, weitere folgen mit next_cursor.",
        schema: schema::of::<StudentQuery>,
        answer: |desk, ctx, input| {
            json(
                &desk
                    .service
                    .reader(ctx)?
                    .find_students(&arguments(input)?)?,
            )
        },
    },
    Entry {
        name: "list_courses",
        title: "Kurse und Angebote",
        access: Access::Read,
        description: "Kurse einer Periode mit ihren Angeboten je Wochentag: Kennungen, Bedingungen, Plätze (max_participants) und Zahl der Wünsche je Priorität. days nennt je Tag die Teilnehmer und die Summe der Plätze. Wer einen Kurs besucht, steht in get_results.",
        schema: schema::of::<CourseQuery>,
        answer: |desk, ctx, input| {
            json(&desk.service.reader(ctx)?.list_courses(&arguments(input)?)?)
        },
    },
    Entry {
        name: "get_wishes",
        title: "Wünsche",
        access: Access::Read,
        description: "Eingetragene Wünsche einer Periode, je Schüler und Wochentag eine Liste mit Priorität 1 zuerst; einschränkbar auf Schüler, Tag oder Angebot. Schüler ohne Wunsch fehlen hier und stehen in find_students mit without_wishes.",
        schema: schema::of::<WishQuery>,
        answer: |desk, ctx, input| json(&desk.service.reader(ctx)?.wishes(&arguments(input)?)?),
    },
    Entry {
        name: "get_wish_options",
        title: "Wählbare Angebote",
        access: Access::Read,
        description: "Alle Angebote für einen einzelnen Schüler je Wochentag, zulässige zuerst; bei unzulässigen steht der Grund. Enthält auch seine bisherigen Wünsche. total zählt die Angebote, weitere folgen mit next_cursor; ein Tag ohne Angebote zählt wie eines.",
        schema: schema::of::<WishOptionQuery>,
        answer: |desk, ctx, input| {
            json(&desk.service.reader(ctx)?.wish_options(&arguments(input)?)?)
        },
    },
    Entry {
        name: "analyze_period",
        title: "Machbarkeit prüfen",
        access: Access::Read,
        description: "Prüft, ob an jedem Tag alle Teilnehmer gleichzeitig einen zulässigen Platz finden können, unabhängig von Wünschen und Ergebnis. Bei einem Engpass: fehlende Plätze, betroffene Klassen und die einzigen Angebote, die diesen Schülern offenstehen. Namen nur mit students_on_weekday.",
        schema: schema::of::<AnalysisQuery>,
        answer: |desk, ctx, input| {
            json(&desk.service.reader(ctx)?.analyze(ctx, &arguments(input)?)?)
        },
    },
    Entry {
        name: "get_results",
        title: "Ergebnisse",
        access: Access::Read,
        description: "Gespeicherte Verteilung einer Periode in einer von vier Ansichten (view): Kennzahlen ohne Namen, Kurslisten, Schülerlisten oder Nachweis der Berechnung. Steht warning in der Antwort, gib die Liste nicht als aktuell aus.",
        schema: schema::of::<ResultQuery>,
        answer: |desk, ctx, input| {
            json(&desk.service.reader(ctx)?.results(ctx, &arguments(input)?)?)
        },
    },
    Entry {
        name: "prepare_changes",
        title: "Änderungen prüfen",
        access: Access::Read,
        description: "Prüft Änderungen an Schuljahren, Perioden, Schülern, Kursen, Angeboten und Wünschen und zeigt ihre Folgen, speichert aber nichts. Höchstens 500 Operationen; sie wirken nacheinander und gelten ganz oder gar nicht. Neue Datensätze erhalten eine vorläufige Kennung (ref, etwa \"new:schach\"), auf die spätere Operationen verweisen. Nenne dem Benutzer die Folgen und übernimm den Plan erst nach seiner Zustimmung mit dem Werkzeug aus requires. Lies vorher get_guide operations.",
        schema: || schema::operations().0,
        answer: |desk, ctx, input| {
            let request: ChangeRequest = arguments(input)?;
            let operations = decode_operations(&request.operations)?;
            let plan = (desk.service).plan_changes(ctx, &request.base_revision, &operations)?;
            preview(desk, plan)
        },
    },
    Entry {
        name: "prepare_import",
        title: "Import prüfen",
        access: Access::Read,
        description: "Prüft, was beim Zusammenführen von Planungsdaten im JSON-Format von Mittagsband geschieht, speichert aber nichts. Für große Mengen und Dateien aus einem Export; für einzelne Änderungen prepare_changes. Genau eines von file und data angeben. Format: get_guide files.",
        schema: schema::of::<ImportRequest>,
        answer: |desk, ctx, input| {
            let request: ImportRequest = arguments(input)?;
            let (base, strict) = (&request.base_revision, request.strict.unwrap_or(false));
            let plan = match (request.file, request.data) {
                (Some(file), None) => {
                    let file = desk.exchange.open(&file)?;
                    desk.service.plan_import(ctx, base, file, strict)?
                }
                (None, Some(data)) => {
                    let data = json(&data)?;
                    (desk.service).plan_import(ctx, base, data.as_bytes(), strict)?
                }
                _ => {
                    let message = "Genau eine der Angaben file und data ist nötig.";
                    return Err(Error::new("invalid", message).at("file").into());
                }
            };
            preview(desk, plan)
        },
    },
    Entry {
        name: "prepare_restore",
        title: "Sicherung prüfen",
        access: Access::Read,
        description: "Prüft eine vollständige Sicherung, die die ganze Planung ersetzen soll, speichert aber nichts. replacement vergleicht den Umfang vorher und nachher, items nennt jede Änderung gegenüber der jetzigen Planung. Auch ohne vorhandene Planung und bei einer beschädigten möglich.",
        schema: schema::of::<RestoreRequest>,
        answer: |desk, ctx, input| {
            let request: RestoreRequest = arguments(input)?;
            let file = desk.exchange.open_backup(&request.file)?;
            preview(desk, desk.service.plan_restore(ctx, file)?)
        },
    },
    Entry {
        name: "get_plan",
        title: "Folgen eines Plans",
        access: Access::Read,
        description: "Folgen eines vorbereiteten Plans seitenweise und nach Art gefiltert (effect), etwa alle Verluste. Nötig, wenn die Vorschau einen next_cursor hatte. Zeigt auch, ob der Plan schon gespeichert ist.",
        schema: schema::of::<PlanQuery>,
        answer: |desk, _, input| {
            let query: PlanQuery = arguments(input)?;
            match desk.plans.get(&query.plan_id)? {
                Known::Saved(applied) => json(&applied),
                Known::Open(plan, left) => show(&query, &plan, left.as_secs()),
            }
        },
    },
    Entry {
        name: "apply_plan",
        title: "Plan speichern",
        access: Access::Change,
        description: "Speichert einen Plan ohne Datenverlust, nachdem der Benutzer zugestimmt hat. Lehnt Pläne ab, die Daten entfernen. Liefert die neue revision und unter created die endgültigen Kennungen. Erneuter Aufruf nach verlorener Antwort ist unschädlich.",
        schema: schema::of::<ApplyRequest>,
        answer: |desk, ctx, input| {
            let ApplyRequest { plan_id, summary } = arguments(input)?;
            apply(desk, ctx, &plan_id, &summary, None)
        },
    },
    Entry {
        name: "apply_destructive_plan",
        title: "Plan mit Datenverlust speichern",
        access: Access::Destroy,
        description: "Speichert einen Plan, der Daten entfernt oder die ganze Planung ersetzt. Nur nachdem der Benutzer genau diesen Verlusten zugestimmt hat. Vorher entsteht eine Sicherung; ihr Pfad steht in backup.",
        schema: schema::of::<DestructiveRequest>,
        answer: |desk, ctx, input| {
            let request: DestructiveRequest = arguments(input)?;
            let losses = Some(request.expected_losses);
            apply(desk, ctx, &request.plan_id, &request.summary, losses)
        },
    },
    Entry {
        name: "initialize_planning",
        title: "Planung anlegen",
        access: Access::Add,
        description: "Legt eine leere Planung an, wenn get_overview not_initialized meldet und der Benutzer eine möchte. Eine vorhandene bleibt unverändert.",
        schema: schema::of::<NoArguments>,
        answer: |desk, ctx, input| {
            let NoArguments {} = arguments(input)?;
            let _writing = desk.plans.write(ctx)?;
            journal::allow();
            let (created, revision) = desk.service.create_plan(ctx)?;
            let status = if created {
                "created"
            } else {
                "already_initialized"
            };
            json(&serde_json::json!({"status": status, "revision": revision}))
        },
    },
    Entry {
        name: "export_file",
        title: "Datei schreiben",
        access: Access::Add,
        description: "Schreibt eine Sicherung, Planungsdaten oder Kurs- und Schülerlisten einer Verteilung (CSV für Excel) in eine neue lokale Datei und nennt nur Pfad und Umfang, keine Inhalte. Ersetzt nie eine Datei.",
        schema: schema::of::<ExportQuery>,
        answer: |desk, ctx, input| {
            let query: ExportQuery = arguments(input)?;
            let _writing = desk.plans.write(ctx)?;
            json(&desk.service.export_file(ctx, &desk.exchange, &query)?)
        },
    },
];

fn preview(desk: &Desk, plan: Plan) -> Result<String> {
    // Nicht übernommene Wünsche gehören auch dann in die Antwort, wenn sonst nichts zu tun ist.
    if plan.is_unchanged() && plan.counts().is_empty() {
        return json(&serde_json::json!({"status": "unchanged", "summary": plan.summary()}));
    }
    let (plan_id, plan) = desk.plans.add(plan)?;
    let query = PlanQuery {
        plan_id,
        effect: None,
        cursor: None,
        limit: None,
    };
    show(&query, &plan, desk.plans.lifetime().as_secs())
}

fn show(query: &PlanQuery, plan: &Plan, left: u64) -> Result<String> {
    let page = plan.consequences(query.effect, query.cursor.as_deref(), query.limit)?;
    let (requires, next_step) = if plan.is_unchanged() {
        (
            None,
            "Es gibt nichts zu speichern. Nenne dem Benutzer die Folgen, vor allem abgelehnte Wünsche und ihren Grund.",
        )
    } else if plan.is_destructive() {
        (
            Some("apply_destructive_plan"),
            "Noch nichts gespeichert. Nenne dem Benutzer, was verloren geht, und frage ihn, bevor du speicherst.",
        )
    } else {
        (
            Some("apply_plan"),
            "Noch nichts gespeichert. Nenne dem Benutzer die Folgen und speichere, wenn er zustimmt. Hat er genau diese Änderungen schon ausdrücklich freigegeben, speichere gleich.",
        )
    };
    json(&Preview {
        status: if plan.is_unchanged() {
            "unchanged"
        } else {
            "planned"
        },
        plan_id: &query.plan_id,
        expires_in_seconds: left,
        requires,
        summary: plan.summary(),
        losses: plan.losses(),
        replacement: plan.replacement(),
        stale_periods: plan.stale_periods(),
        consequences_by_effect: plan.counts(),
        total: page.total,
        items: page.items,
        next_cursor: page.next_cursor,
        next_step,
    })
}

fn apply(
    desk: &Desk,
    ctx: &Context,
    id: &str,
    summary: &str,
    losses: Option<Losses>,
) -> Result<String> {
    let applied: Applied = (desk.plans).apply(&desk.service, ctx, id, summary, losses)?;
    json(&applied)
}

impl Entry {
    /// Wie `answer`, aber beim Lesen nie nach Abbruch oder Zeitlimit; nicht jeder Schritt prüft
    /// beides selbst. Was gespeichert ist, wird dagegen auch verspätet gemeldet.
    pub fn run(&self, desk: &Desk, ctx: &Context, input: &str) -> Result<String> {
        let result = (self.answer)(desk, ctx, input);
        if !self.access.writes() {
            ctx.check()?;
        }
        result
    }

    pub fn describe(&self) -> Tool {
        // Fehlende Hinweise gelten bei MCP als „zerstörend“ und „nach außen gerichtet“.
        let hints = ToolAnnotations::from_raw(
            Some(self.title.into()),
            Some(self.access == Access::Read),
            Some(matches!(self.access, Access::Change | Access::Destroy)),
            // Ein Plan wird nur einmal gespeichert, eine Planung nur einmal angelegt. Ein zweiter
            // Export meldet dagegen die vorhandene Datei.
            Some(self.name != "export_file"),
            Some(false),
        );
        let mut description = self.description.to_owned();
        if self.name == "prepare_changes" {
            description +=
                "\n\nPflichtfelder und [freiwillige] je op; andere weglassen, auch kein null:\n";
            description += &schema::operations().1;
        }
        let tool =
            Tool::new(self.name, description, Arc::new((self.schema)())).with_annotations(hints);
        if self.access != Access::Destroy {
            return tool;
        }
        // Claude Code fragt damit auch dann, wenn sonst alles freigegeben ist.
        let ask = ("anthropic/requiresUserInteraction".into(), true.into());
        tool.with_meta(MetaObject(JsonObject::from_iter([ask])))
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
    /// Alle fehlerhaften Operationen, soweit sie in eine Antwort passen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    errors: Vec<OperationError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    errors_total: Option<usize>,
}

impl Failure {
    pub fn new(error: Error) -> Self {
        Self {
            hint: hint(&error),
            error,
            errors: vec![],
            errors_total: None,
        }
    }

    /// Ein schreibendes Werkzeug hat nicht mehr gemeldet, wie es ausging.
    pub fn unclear(tool: &Entry) -> Self {
        let error = Error::new("unclear", "Ob etwas gespeichert wurde, ist unklar.");
        let hint = match tool.name {
            "initialize_planning" => {
                "Denselben Aufruf wiederholen; er legt nichts doppelt an. Oder mit get_overview nachsehen."
            }
            "export_file" => {
                "Denselben Aufruf wiederholen. Meldet er file_exists, ist die Datei wahrscheinlich schon vollständig geschrieben; sag das dem Benutzer."
            }
            _ => return Self::new(error),
        };
        Self {
            hint: Some(hint),
            ..Self::new(error)
        }
    }

    pub fn of(error: &anyhow::Error) -> Self {
        let Some(operations) = error.downcast_ref::<OperationErrors>() else {
            return Self::new(describe(error));
        };
        let mut errors = vec![];
        let mut length = 0;
        for error in operations.iter() {
            let mut error = error.clone();
            if error.hint.is_none() {
                error.hint = hint(&error.error).map(Into::into);
            }
            length += json(&error).map_or(0, |text| text.len());
            if length > LONGEST && !errors.is_empty() {
                break;
            }
            errors.push(error);
        }
        let message = "Operationen sind fehlerhaft. Es ist kein Plan entstanden. operation_index zählt ab 0; alle übrigen Operationen unverändert mitschicken.";
        Self {
            errors_total: Some(operations.len()),
            errors,
            ..Self::new(Error::new("invalid", message).at("operations"))
        }
    }

    pub fn text(&self) -> String {
        json(self).unwrap_or_default()
    }
}

fn hint(error: &Error) -> Option<&'static str> {
    // Felder einer Operation sind Pfade wie `students[1].student_id`.
    let field = error.field.as_deref().map(|field| {
        let last = field.rsplit('.').next().unwrap_or(field);
        last.split('[').next().unwrap_or(last)
    });
    Some(match (error.code.as_str(), field) {
        ("not_found", Some("period_id" | "source_period_id" | "start_year" | "source_year")) => {
            "Kennungen der Perioden und Schuljahre stehen in get_overview."
        }
        ("not_found", Some("student_id")) => {
            "Kennungen der Schüler liefert find_students; mit period_id nur die Teilnehmer."
        }
        ("not_found", Some("course_id" | "offer_id" | "source_offer_id" | "weekday")) => {
            "Kurse, Angebote und Tage der Periode stehen in list_courses."
        }
        ("not_found" | "path_not_allowed", Some("file")) => {
            "Ordner für Dateien stehen in get_overview unter exchange_directories. Bitte den Benutzer, die Datei dorthin zu legen."
        }
        ("conflict", _) => {
            "Daten neu lesen; die aktuelle revision steht in get_overview. Dann neu planen und die Folgen erneut nennen."
        }
        ("database_in_use", _) => {
            "Kurz warten und denselben Aufruf wiederholen. Ein Plan bleibt dabei gültig."
        }
        ("plan_unknown", _) => {
            "Kam auf einen früheren Aufruf mit dieser plan_id keine Antwort, zeigt get_overview, ob er gespeichert hat. Sonst neu planen."
        }
        ("data_loss", _) => {
            "Nenne dem Benutzer summary und losses und hole seine Zustimmung ein, bevor du apply_destructive_plan aufrufst."
        }
        ("unclear", _) => {
            "Denselben Aufruf mit derselben plan_id wiederholen; er speichert nichts doppelt. Oder mit get_overview nachsehen."
        }
        ("not_initialized", _) => {
            "Möchte der Benutzer eine neue Planung, lege sie mit initialize_planning an; eine Sicherung prüft prepare_restore."
        }
        ("database_damaged", _) => {
            "Sag dem Benutzer Bescheid. Hat er eine Sicherung, prüft sie prepare_restore; die beschädigte Datei bleibt liegen."
        }
        _ => return None,
    })
}

/// Alle Themen des Handbuchs, auch als Ressourcen.
pub fn guide_topic(uri: &str) -> Option<guide::Topic> {
    let name = uri.strip_prefix(guide::URI)?;
    guide::Topic::ALL
        .into_iter()
        .find(|topic| topic.name() == name)
}
