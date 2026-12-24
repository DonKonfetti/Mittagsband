//! Command adapter; all planning rules live in mittagsband-core.
mod cli;
pub mod terminal;
pub use cli::run_presented;

use anyhow::{Context as _, Result, bail};
use mittagsband_core::{
    application::{self, Service},
    config,
    context::Context,
    results, solver,
};
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

pub const USAGE: &str = include_str!("usage.txt");
pub const NOTICES: &str = include_str!("../../../licenses/rust-THIRD_PARTY_NOTICES.txt");

#[derive(Default, Debug)]
struct Flags {
    values: BTreeMap<String, String>,
    rest: Vec<String>,
    help: bool,
}
impl Flags {
    fn text(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }
    fn boolean(&self, key: &str, default: bool) -> Result<bool> {
        match self.values.get(key) {
            None => Ok(default),
            Some(v) => match v.as_str() {
                "true" | "1" | "t" | "TRUE" | "True" => Ok(true),
                "false" | "0" | "f" | "FALSE" | "False" => Ok(false),
                _ => bail!("ungültiger Wahrheitswert für --{key}: {v}"),
            },
        }
    }
    fn integer(&self, key: &str, default: i64) -> Result<i64> {
        match self.values.get(key) {
            None => Ok(default),
            Some(v) => v
                .parse()
                .with_context(|| format!("--{key} benötigt eine ganze Zahl")),
        }
    }
}
fn parse(args: &[String], text_flags: &[&str], bool_flags: &[&str]) -> Result<Flags> {
    let mut flags = Flags::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--" {
            flags.rest.extend_from_slice(&args[i + 1..]);
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            flags.rest.extend_from_slice(&args[i..]);
            break;
        }
        let option = arg.trim_start_matches('-');
        let (key, inline) = option
            .split_once('=')
            .map_or((option, None), |(k, v)| (k, Some(v)));
        if key == "h" || key == "help" {
            flags.help = true;
            return Ok(flags);
        }
        let value = if bool_flags.contains(&key) {
            inline.unwrap_or("true").to_string()
        } else if text_flags.contains(&key) {
            if let Some(v) = inline {
                v.to_string()
            } else {
                i += 1;
                args.get(i)
                    .with_context(|| format!("--{key} benötigt einen Wert"))?
                    .clone()
            }
        } else {
            bail!("unbekannte Option --{key}")
        };
        flags.values.insert(key.into(), value);
        i += 1;
    }
    for key in bool_flags {
        flags.boolean(key, false)?;
    }
    Ok(flags)
}

fn write_json(out: &mut dyn Write, value: &impl serde::Serialize) -> Result<()> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)?;
    Ok(())
}

fn run_solver(
    ctx: &Context,
    app: &Service,
    args: &[String],
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    interactive: bool,
    presentation: Option<&terminal::Presentation>,
) -> Result<()> {
    let dir = &app.directory;
    let cfg = app.configuration().context("Konfiguration")?;
    let Some(command) = args.first() else {
        bail!("solver status oder solver install angeben")
    };
    if command == "status" {
        if args.len() != 1 {
            bail!("unerwartete Argumente für solver status");
        }
        if let Some(path) = application::solver_status(dir, &cfg)? {
            writeln!(out, "{}", path.display())?;
        } else {
            writeln!(
                out,
                "HiGHS ist noch nicht installiert. Installation: solver install"
            )?;
        }
        return Ok(());
    }
    if command != "install" {
        bail!("unbekannter Solverbefehl {command}");
    }
    let flags = parse(&args[1..], &[], &["accept-download"])?;
    if flags.help {
        out.write_all(USAGE.as_bytes())?;
        return Ok(());
    }
    if !flags.rest.is_empty() {
        bail!("unerwartete Argumente für solver install");
    }
    let provider = solver::Provider::new(dir.into());
    if let Ok(Some(path)) = provider.installed() {
        if let Some(p) = presentation {
            p.enable_native_ansi();
        }
        writeln!(out, "HiGHS bereits geprüft vorhanden: {}", path.display())?;
        return Ok(());
    }
    let mut accepted = flags.boolean("accept-download", false)?;
    if !accepted && interactive {
        accepted = confirm_download(ctx, input, out, &provider.directory())?;
    }
    if !accepted {
        return Err(anyhow::Error::new(solver::ConsentRequired).context(
            "Ohne Zustimmung wird nichts geladen. Für Skripte: solver install --accept-download",
        ));
    }
    let _activity = presentation.map(|p| p.start(ctx, "HiGHS herunterladen und prüfen"));
    let path = provider.install(ctx, true)?;
    writeln!(out, "HiGHS installiert: {}", path.display())?;
    Ok(())
}

pub fn confirm_download(
    ctx: &Context,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    dir: &Path,
) -> Result<bool> {
    ctx.check()?;
    write!(
        out,
        "HiGHS {} von den offiziellen GitHub-Releases nach {} herunterladen? [j/N] ",
        solver::VERSION,
        dir.display()
    )?;
    out.flush()?;
    let mut answer = String::new();
    let read = input.read_line(&mut answer);
    ctx.check()?;
    read.context("Downloadzustimmung lesen")?;
    if !answer.ends_with('\n') {
        return Ok(false);
    }
    Ok(matches!(
        answer.trim().to_lowercase().as_str(),
        "j" | "ja" | "y" | "yes"
    ))
}

fn score_text(value: Option<&mittagsband_core::domain::Score>) -> &str {
    value.map_or("nicht vorhanden", |s| s.0.as_str())
}
fn priority_text(value: Option<i64>) -> String {
    value.map_or_else(|| "kein Wunsch".into(), |v| v.to_string())
}
fn write_results(out: &mut dyn Write, r: &results::Report, partial: bool) -> Result<()> {
    writeln!(
        out,
        "Periode {}: Ergebnisse {}; Solverstatus {}; Zeitlimit {}; nachgewiesene Ziele {:?}; Zielstatus {:?}.",
        r.period_id, r.result_state, r.status, r.timed_out, r.proven_stages, r.stage_statuses
    )?;
    if r.result_state == "stale" {
        writeln!(
            out,
            "WARNUNG: Ergebnisse sind veraltet; sie gelten nicht als gültige Verteilung oder Fairness-Historie."
        )?;
        writeln!(
            out,
            "Der gespeicherte Laufnachweis gehört zum damaligen Berechnungsstand; er belegt keine aktuelle vollständige Verteilung."
        )?;
    }
    let run = &r.allocation_run;
    writeln!(
        out,
        "Verwendete Scores: {:?} (Wunschmaximum {}).",
        run.scores.iter().map(|s| &s.0).collect::<Vec<_>>(),
        run.max_wishes
    )?;
    writeln!(
        out,
        "Zieldefinition {}: 1 Wunschabdeckung, 2 historische Wunschabdeckung, 3 Gesamtpunktzahl.",
        run.objective_policy
    )?;
    if partial {
        writeln!(
            out,
            "Unvollständige Ergebnisse: Zielwerte und vollständige Wunschkennzahlen sind nicht verfügbar."
        )?;
    } else {
        let s = &r.statistics;
        writeln!(
            out,
            "{} Schüler mit gespeichertem Periodenmittel; durchschnittlicher Score {}; niedrigster Score {}; {} Schüler ohne erfüllten Wunsch; Gesamtscore {}.",
            s.students,
            score_text(s.average_score.as_ref()),
            score_text(s.lowest_score.as_ref()),
            s.students_without_fulfilled_wish,
            r.value.total_score
        )?;
        if let (Some(without), Some(with)) = (
            s.students_without_valid_wishes,
            s.students_with_valid_wishes_but_none_fulfilled,
        ) {
            writeln!(
                out,
                "Davon {without} Schüler ohne gültige Wünsche; {with} Schüler mit gültigen Wünschen, von denen keiner erfüllt wurde."
            )?;
        } else {
            writeln!(
                out,
                "Getrennte Wunschkennzahlen nicht verfügbar: der ursprüngliche Wunschstand ist für diese Ergebnisse nicht belegt."
            )?;
        }
        if r.status != "unknown" {
            writeln!(
                out,
                "Historisch gewichtete Wunschabdeckung: {}.",
                r.value.weighted_fairness
            )?;
        }
    }
    writeln!(out, "Kurslisten je Veranstaltungstag:")?;
    for c in &r.course_lists {
        writeln!(
            out,
            "  Tag {} (Wochentag {}): {} [{}], Angebot {}; Variante {}; Leitung {}",
            c.day_id, c.weekday, c.course_name, c.course_id, c.offer_id, c.variant, c.leader
        )?;
        for s in &c.students {
            writeln!(
                out,
                "    {} [{}]: Priorität {}, Tages-Score {}",
                s.name,
                s.student_id,
                priority_text(s.priority),
                s.score
            )?;
        }
    }
    writeln!(out, "Persönliche Zuteilungen:")?;
    for s in &r.student_lists {
        writeln!(
            out,
            "  {} [{}]: Periodenmittel {}; {} erfüllte Wünsche",
            s.name,
            s.student_id,
            score_text(s.period_score.as_ref()),
            s.fulfilled_wishes
        )?;
        if let Some(h) = r.history.iter().find(|h| h.student_id == s.student_id) {
            writeln!(
                out,
                "    Historischer Mittelwert über Perioden (nur Tage mit Wunsch) {}; Fairnessgewicht {}",
                score_text(h.mean.as_ref()),
                h.weight
            )?;
        }
        for a in &s.allocations {
            writeln!(
                out,
                "    Tag {}: {} [{}], Angebot {}; Variante {}; Priorität {}; Tages-Score {}",
                a.allocation.day_id,
                a.course_name,
                a.course_id,
                a.allocation.offer_id,
                a.variant,
                priority_text(a.allocation.priority),
                a.allocation.score
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
