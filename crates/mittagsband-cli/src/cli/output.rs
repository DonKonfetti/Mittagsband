use super::*;
use mittagsband_core::store::Effects;

pub(super) fn needs_confirmation(e: &Effects) -> bool {
    !e.deleted_students.is_empty()
        || !e.deleted_school_years.is_empty()
        || !e.deleted_periods.is_empty()
        || !e.deleted_days.is_empty()
        || !e.deleted_offers.is_empty()
        || !e.removed_participations.is_empty()
        || !e.removed_student_years.is_empty()
        || !e.removed_wishes.is_empty()
        || !e.removed_allocations.is_empty()
        || !e.removed_period_results.is_empty()
        || !e.removed_values.is_empty()
}
pub(super) fn show_effects(out: &mut dyn Write, e: &Effects) -> Result<()> {
    if needs_confirmation(e) {
        writeln!(
            out,
            "Folgen: {} Schüler, {} Schuljahre, {} Perioden, {} Tage, {} Angebote, {} Teilnahmen, {} Schuljahresdatensätze, {} Wünsche, {} Zuteilungen, {} Periodenmittel und {} Feldwerte werden entfernt.",
            e.deleted_students.len(),
            e.deleted_school_years.len(),
            e.deleted_periods.len(),
            e.deleted_days.len(),
            e.deleted_offers.len(),
            e.removed_participations.len(),
            e.removed_student_years.len(),
            e.removed_wishes.len(),
            e.removed_allocations.len(),
            e.removed_period_results.len(),
            e.removed_values.len()
        )?;
    }
    for value in &e.removed_values {
        writeln!(out, "Hinweis: {value}")?;
    }
    for wish in &e.rejected_wishes {
        writeln!(out, "Warnung: {wish}")?;
    }
    for adjustment in &e.priority_adjustments {
        writeln!(out, "Hinweis: {adjustment}")?;
    }
    for id in &e.stale_periods {
        writeln!(out, "Hinweis: Ergebnisse der Periode {id} werden veraltet.")?;
    }
    Ok(())
}
pub(super) fn finish(
    out: &mut dyn Write,
    flags: &Flags,
    old: &Snapshot,
    next: &Snapshot,
    command: &str,
) -> Result<()> {
    let created_periods: Vec<_> = next
        .input
        .periods
        .iter()
        .filter(|p| !old.input.periods.iter().any(|o| o.id == p.id))
        .map(|p| p.id.as_str())
        .collect();
    let created_school_years: Vec<_> = next
        .input
        .school_years
        .iter()
        .filter(|p| {
            !old.input
                .school_years
                .iter()
                .any(|o| o.start_year == p.start_year)
        })
        .map(|p| p.start_year)
        .collect();
    if flags.boolean("json", false)? {
        return write_json(
            out,
            &mittagsband_core::json_value!({"status":"saved","revision":application::revision(next)?,"created_periods":created_periods,"created_school_years":created_school_years}),
        );
    }
    if command == "import" {
        writeln!(out, "Import abgeschlossen.")?;
    } else {
        writeln!(out, "Änderung gespeichert.")?;
    }
    for id in created_periods {
        writeln!(out, "Neue Periode: {id}")?;
    }
    Ok(())
}
pub(super) fn write_analysis(
    out: &mut dyn Write,
    report: &mittagsband_core::feasibility::Report,
) -> Result<()> {
    let mut value = domain::to_json_value(report)?;
    value["schema_version"] = mittagsband_core::json_value!(model::SCHEMA_VERSION);
    write_json(out, &value)
}
pub(super) fn write_snapshot_results(
    ctx: &Context,
    out: &mut dyn Write,
    snapshot: &Snapshot,
    period: &str,
    as_json: bool,
) -> Result<()> {
    let report = application::result_report(ctx, snapshot, period)?;
    let (participants_count, day_count, partial) = application::report_coverage(snapshot, &report);
    if !as_json {
        writeln!(
            out,
            "Teilnehmerliste: {} Schüler. Fehlende Periodenmittel werden als nicht vorhanden ausgegeben.",
            participants_count
        )?;
        write_results(out, &report, partial)?;
        for p in snapshot
            .input
            .participations
            .iter()
            .filter(|p| p.period_id == period)
        {
            if !report
                .student_lists
                .iter()
                .any(|s| s.student_id == p.student_id)
            {
                let student = snapshot
                    .input
                    .students
                    .iter()
                    .find(|s| s.id == p.student_id)
                    .context("Schüler fehlt")?;
                writeln!(
                    out,
                    "  {} [{}]: Periodenmittel nicht vorhanden; keine verbliebenen Zuteilungen.",
                    student.display_name(),
                    student.id
                )?;
            }
        }
        return Ok(());
    }
    let mut value = domain::to_json_value(&report)?;
    value["schema_version"] = mittagsband_core::json_value!(model::SCHEMA_VERSION);
    let mut seen = std::collections::HashSet::new();
    for row in value["student_lists"]
        .as_array_mut()
        .context("Schülerlisten fehlen")?
    {
        if row["allocations"]
            .as_array()
            .is_none_or(|a| a.len() != day_count)
        {
            row["fulfilled_wishes"] = Value::Null;
        }
        seen.insert(
            row["student_id"]
                .as_str()
                .context("Schülerkennung fehlt")?
                .to_owned(),
        );
    }
    let start_year = (snapshot.input.periods.iter())
        .find(|p| p.id == period)
        .map(|p| p.start_year);
    let participants: Vec<_> = snapshot
        .input
        .participations
        .iter()
        .filter(|p| p.period_id == period)
        .collect();
    for p in &participants {
        if !seen.contains(&p.student_id) {
            let student = snapshot
                .input
                .students
                .iter()
                .find(|s| s.id == p.student_id)
                .context("Schüler fehlt")?;
            let mut row = mittagsband_core::json_value!({"student_id":student.id,"first_name":student.first_name,"last_name":student.last_name,"name":student.display_name(),"period_score":null,"fulfilled_wishes":null,"allocations":[]});
            // Left out if empty, like in the report itself.
            let year = (snapshot.input.student_years.iter())
                .find(|y| y.student_id == p.student_id && Some(y.start_year) == start_year);
            if let Some(year) = year.filter(|y| !y.home_group.is_empty()) {
                row["home_group"] = mittagsband_core::json_value!(year.home_group);
            }
            value["student_lists"]
                .as_array_mut()
                .context("Schülerlisten fehlen")?
                .push(row);
        }
    }
    value["student_lists"]
        .as_array_mut()
        .context("Schülerlisten fehlen")?
        .sort_by(|a, b| a["student_id"].as_str().cmp(&b["student_id"].as_str()));
    value["partial"] = mittagsband_core::json_value!(partial);
    if partial {
        for field in [
            "students_without_fulfilled_wish",
            "total_score",
            "weighted_fairness",
        ] {
            value["value"][field] = Value::Null;
        }
        for field in [
            "students_without_fulfilled_wish",
            "students_without_valid_wishes",
            "students_with_valid_wishes_but_none_fulfilled",
        ] {
            value["statistics"][field] = Value::Null;
        }
    }
    value["statistics"]["participants"] = mittagsband_core::json_value!(participants.len());
    value["statistics"]["missing_period_scores"] = mittagsband_core::json_value!(
        participants
            .len()
            .saturating_sub(report.period_results.len())
    );
    write_json(out, &value)
}
