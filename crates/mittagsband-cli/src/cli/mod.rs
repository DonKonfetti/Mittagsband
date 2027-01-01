use super::*;
use mittagsband_core::{
    domain::{self, JsonValue as Value},
    model,
    store::{self, Snapshot},
};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read};
mod agents;
mod commands;
mod output;
use output::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Target {
    Input(model::Dataset),
    Backup(Snapshot),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    plan_version: u8,
    expected_revision: String,
    target: Target,
}

pub fn run_presented(
    ctx: &Context,
    args: &[String],
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    diagnostics: &mut dyn Write,
    interactive: bool,
    presentation: Option<&terminal::Presentation>,
) -> Result<()> {
    ctx.check()?;
    let global = parse(
        args,
        &["data-dir", "db"],
        &["no-color", "no-progress", "version", "V"],
    )?;
    if let Some(p) = presentation {
        p.enable_native_ansi();
    }

    let version = global.boolean("version", false)?
        || global.boolean("V", false)?
        || global
            .rest
            .first()
            .is_some_and(|command| command == "version");
    if version && !global.help {
        writeln!(out, "mittagsband {}", env!("CARGO_PKG_VERSION"))?;
        return Ok(());
    }
    if global.help || global.rest.is_empty() || global.rest[0] == "help" {
        out.write_all(USAGE.as_bytes())?;
        return Ok(());
    }
    let command = global.rest[0].as_str();
    if command == "licenses" {
        out.write_all(NOTICES.as_bytes())?;
        return Ok(());
    }
    if ![
        "init",
        "import",
        "export",
        "restore",
        "analyze",
        "allocate",
        "results",
        "school-year",
        "period",
        "participant",
        "replace-input",
        "apply",
        "mcp",
    ]
    .contains(&command)
    {
        bail!("unbekannter Befehl {command:?}; Hilfe: mittagsband help");
    }
    let directory = config::directory(global.text("data-dir"))?;
    if command == "mcp" {
        if !global.text("db").is_empty() {
            bail!("Der MCP-Server kennt keine abweichende Datenbankdatei; --data-dir verwenden");
        }
        let rest = &global.rest[1..];
        return agents::run(ctx, &directory, rest, input, out, diagnostics, interactive);
    }
    let app = Service::new(
        directory,
        (!global.text("db").is_empty()).then(|| PathBuf::from(global.text("db"))),
    );
    let rest = &global.rest[1..];
    let cfg = app.configuration()?;
    for key in &cfg.unknown {
        writeln!(
            diagnostics,
            "Warnung: Unbekannte Einstellung {key:?} in {} wird ignoriert.",
            config::FILE
        )?;
    }
    let common = ["yes", "dry-run", "json"];
    let (mut flags, action) = match command {
        "school-year" | "period" | "participant" => {
            let action = rest.first().context("Unterbefehl fehlt")?;
            if matches!(action.as_str(), "--help" | "-h") {
                out.write_all(USAGE.as_bytes())?;
                return Ok(());
            }
            let text: &[&str] = match command {
                "school-year" => &["year", "rows", "revision"],
                "period" => &[
                    "year",
                    "name",
                    "start",
                    "end",
                    "source",
                    "days",
                    "scores",
                    "max-wishes",
                    "offers",
                    "period",
                    "revision",
                ],
                _ => &["period", "student", "revision"],
            };
            (
                parse(
                    &rest[1..],
                    text,
                    &["yes", "dry-run", "json", "copy-previous"],
                )?,
                action.as_str(),
            )
        }
        "init" => (parse(rest, &[], &["force"])?, ""),
        "export" => (parse(rest, &["output"], &["input-only"])?, ""),
        "analyze" | "allocate" => (parse(rest, &["period", "time-budget"], &["json"])?, ""),
        "results" => (parse(rest, &["period"], &["json"])?, ""),
        "import" => (
            parse(
                rest,
                &["input", "revision"],
                &["strict", "yes", "dry-run", "json"],
            )?,
            "",
        ),
        _ => (parse(rest, &["input", "revision"], &common)?, ""),
    };
    if flags.help {
        out.write_all(USAGE.as_bytes())?;
        return Ok(());
    }
    if ["import", "export", "restore", "replace-input", "apply"].contains(&command)
        && flags.rest.len() == 1
    {
        let key = if command == "export" {
            "output"
        } else {
            "input"
        };
        if !flags.text(key).is_empty() {
            bail!("Dateiname mehrfach angegeben");
        }
        flags.values.insert(key.into(), flags.rest.remove(0));
    }
    if !flags.rest.is_empty() {
        bail!("Unerwartete Argumente; Dateinamen mit --input/--output angeben");
    }
    if command == "init" {
        if flags.boolean("force", false)? {
            app.reinitialize(ctx)?;
            writeln!(
                out,
                "Neu initialisiert (alle bisherigen Planungsdaten und Ergebnisse gelöscht): {}",
                app.active_path()?.display()
            )?;
        } else {
            app.init(ctx).map_err(|cause| match application::describe(&cause).code.as_str() {
                // Sie sagen selbst, was aus der Datei geworden ist.
                "not_saved" | "unclear" => cause,
                _ => cause.context("Vorhandene Datei bleibt unverändert. Für neue Planungsdaten eine eigene Datei mit --db wählen"),
            })?;
            writeln!(out, "Initialisiert: {}", app.active_path()?.display())?;
        }
        return Ok(());
    }
    if command == "export" {
        let destination = required(&flags, "output")?;
        let input_only = flags.boolean("input-only", false)?;
        if destination == "-" {
            let snapshot = app.snapshot(ctx)?;
            return if input_only {
                model::encode(ctx, out, &snapshot.input)
            } else {
                store::encode_backup(ctx, out, &snapshot)
            };
        }
        let destination = Path::new(destination);
        let target = if input_only {
            app.export_input(ctx, destination)?
        } else {
            app.export_backup(ctx, destination)?
        };
        writeln!(out, "Exportiert: {}", target.display())?;
        return Ok(());
    }
    if ["analyze", "allocate", "results"].contains(&command) {
        let period = required(&flags, "period")?;
        let as_json = flags.boolean("json", false)?;
        let seconds = flags.integer("time-budget", cfg.time_budget_seconds)?;
        let _activity =
            presentation.map(|p| p.start(ctx, "Planung prüfen und Ergebnisse verarbeiten"));
        if command == "analyze" {
            match app.analyze(ctx, period, seconds) {
                Ok(report) => {
                    if as_json {
                        write_analysis(out, &report)?;
                    } else {
                        for day in report.days {
                            writeln!(
                                out,
                                "Tag {}: {} von {} Schülern vollständig zuteilbar.",
                                day.day_id, day.assigned, day.students
                            )?;
                        }
                        writeln!(
                            out,
                            "Machbarkeit bestätigt; es wurden keine Ergebnisse gespeichert."
                        )?;
                    }
                }
                Err(error) => {
                    if as_json
                        && let Some(infeasible) =
                            error.downcast_ref::<mittagsband_core::feasibility::InfeasibleError>()
                    {
                        write_analysis(out, &infeasible.report)?;
                    }
                    return Err(error);
                }
            }
        } else {
            let snapshot = app.snapshot(ctx)?;
            let snapshot = if command == "allocate" {
                app.allocate(ctx, &snapshot, period, seconds)?
            } else {
                snapshot
            };
            write_snapshot_results(ctx, out, &snapshot, period, as_json)?;
        }
        if let Some(p) = presentation {
            p.check()?;
        }
        return Ok(());
    }
    let old = app.snapshot(ctx)?;
    if !flags.text("revision").is_empty() && flags.text("revision") != application::revision(&old)?
    {
        return Err(application::Error::new(
            "conflict",
            "Revisionskonflikt: Daten wurden geändert; neue Vorschau erstellen",
        )
        .into());
    }
    let (plan, preview, prepared) = commands::prepare(ctx, &app, &old, command, action, &flags)?;
    if plan.expected_revision != application::revision(&old)? {
        return Err(application::Error::new(
            "conflict",
            "Revisionskonflikt: Plan gehört zu einem anderen Datenstand",
        )
        .into());
    }
    match &plan.target {
        Target::Input(data) => {
            let review = match prepared {
                Some(review) => review,
                None => app.prepare_change(ctx, &old, data.clone())?,
            };
            if matches!(command, "replace-input" | "apply")
                && !review.effects().rejected_wishes.is_empty()
            {
                bail!("Vollständiger Ersatz enthält ungültige neue Wünsche; Eingaben korrigieren");
            }
            let envelope = domain::to_json_value(&plan)?;
            if flags.boolean("dry-run", false)? {
                return write_json(
                    out,
                    &mittagsband_core::json_value!({"plan":envelope,"effects":review.effects(),"notices":review.notices(),"preview":preview}),
                );
            }
            show_effects(diagnostics, review.effects())?;
            for notice in review.notices() {
                writeln!(
                    diagnostics,
                    "Hinweis: {} / {}: {}",
                    notice.student_id, notice.period_id, notice.message
                )?;
            }
            let destructive = needs_confirmation(review.effects());
            if command != "import" || destructive {
                confirm(ctx, &flags, input, diagnostics, interactive)?;
            }
            let next = app.commit(ctx, &review)?;
            finish(out, &flags, &old, &next, command)?;
        }
        Target::Backup(snapshot) => {
            snapshot.validate(ctx)?;
            let effects = mittagsband_core::json_value!({
                "replacement": true,
                "before": snapshot_counts(&old),
                "after": snapshot_counts(snapshot)
            });
            if flags.boolean("dry-run", false)? {
                return write_json(
                    out,
                    &mittagsband_core::json_value!({"plan":plan,"preview":preview,"effects":effects,"notices":[]}),
                );
            }
            writeln!(
                diagnostics,
                "Vollständiger Ersatz (vorher / nachher): {}",
                effects
            )?;
            writeln!(
                diagnostics,
                "Wiederherstellung ersetzt den gesamten Bestand: {} Schuljahre / {} Schüler werden durch {} Schuljahre / {} Schüler ersetzt.",
                old.input.school_years.len(),
                old.input.students.len(),
                snapshot.input.school_years.len(),
                snapshot.input.students.len()
            )?;
            confirm(ctx, &flags, input, diagnostics, interactive)?;
            let next = app.restore(ctx, &old, snapshot)?;
            finish(out, &flags, &old, &next, "restore")?;
        }
    }
    Ok(())
}

fn required<'a>(flags: &'a Flags, key: &str) -> Result<&'a str> {
    let value = flags.text(key);
    if value.is_empty() {
        bail!("--{key} ist erforderlich");
    }
    Ok(value)
}
fn load(path: &str) -> Result<Value> {
    let mut bytes = vec![];
    File::open(path)?
        .take((mittagsband_core::domain::MAX_JSON_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > mittagsband_core::domain::MAX_JSON_BYTES {
        bail!("JSON-Datei überschreitet 32 MiB");
    }
    domain::parse_json_value(std::str::from_utf8(&bytes)?)
}
pub(crate) fn confirm(
    ctx: &Context,
    flags: &Flags,
    input: &mut dyn BufRead,
    diagnostics: &mut dyn Write,
    interactive: bool,
) -> Result<()> {
    ctx.check()?;
    if flags.boolean("yes", false)? {
        return Ok(());
    }
    if !interactive {
        bail!("Bestätigung erforderlich: --yes verwenden oder zunächst --dry-run prüfen");
    }
    write!(diagnostics, "Angezeigte Änderungen speichern? [j/N] ")?;
    diagnostics.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    ctx.check()?;
    if !answer.ends_with('\n')
        || !matches!(
            answer.trim().to_lowercase().as_str(),
            "j" | "ja" | "y" | "yes"
        )
    {
        bail!("Änderung nicht bestätigt; nichts gespeichert");
    }
    Ok(())
}

fn snapshot_counts(snapshot: &Snapshot) -> Value {
    mittagsband_core::json_value!({
        "school_years": snapshot.input.school_years.len(),
        "students": snapshot.input.students.len(),
        "student_years": snapshot.input.student_years.len(),
        "periods": snapshot.input.periods.len(),
        "days": snapshot.input.days.len(),
        "courses": snapshot.input.courses.len(),
        "offers": snapshot.input.offers.len(),
        "participations": snapshot.input.participations.len(),
        "wishes": snapshot.input.wishes.len(),
        "allocations": snapshot.allocations.len(),
        "period_results": snapshot.period_results.len(),
        "allocation_runs": snapshot.allocation_runs.len()
    })
}
