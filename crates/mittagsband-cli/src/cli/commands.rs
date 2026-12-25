use super::*;

pub(super) fn prepare(
    ctx: &Context,
    app: &Service,
    old: &Snapshot,
    command: &str,
    action: &str,
    flags: &Flags,
) -> Result<(Plan, Value, Option<application::Review>)> {
    let revision = application::revision(old)?;
    if command == "apply" {
        let value = load(required(flags, "input")?)?;
        let raw = if value.as_object().is_some_and(|o| o.contains_key("plan")) {
            &value["plan"]
        } else {
            &value
        };
        let plan: Plan = domain::from_json_value(raw)?;
        if plan.plan_version != 1 {
            bail!("Unbekannte Planversion");
        }
        return Ok((plan, Value::Null, None));
    }
    if command == "restore" {
        let value = load(required(flags, "input")?)?;
        let target: Snapshot = domain::from_json_value(&value)
            .context("Ein vollständiges Backup wird erwartet; Planungseingaben mit import laden")?;
        target.validate(ctx)?;
        return Ok((
            Plan {
                plan_version: 1,
                expected_revision: revision,
                target: Target::Backup(target),
            },
            Value::Null,
            None,
        ));
    }
    let (review, preview) = match command {
        "import" => {
            let review = app.prepare_import(
                ctx,
                old,
                File::open(required(flags, "input")?)?,
                flags.boolean("strict", false)?,
            )?;
            (review, Value::Null)
        }
        "replace-input" => {
            if flags.text("revision").is_empty() && !flags.boolean("dry-run", false)? {
                bail!(
                    "Vollständiger Ersatz benötigt --revision HASH oder einen geprüften Plan über apply"
                );
            }
            let data =
                model::decode_import(ctx, File::open(required(flags, "input")?)?)?.into_dataset();
            {
                let review = app.prepare_change(ctx, old, data)?;
                if !review.effects().rejected_wishes.is_empty() {
                    bail!(
                        "Vollständiger Ersatz enthält ungültige neue Wünsche; Eingaben korrigieren"
                    );
                }
                (review, Value::Null)
            }
        }
        "school-year" => {
            let year: i16 = flags
                .integer("year", 0)?
                .try_into()
                .context("Ungültiges Startjahr")?;
            match action {
                "create" => {
                    allowed(flags, &["year", "copy-previous", "rows"])?;
                    let mut draft =
                        app.draft_school_year(ctx, year, flags.boolean("copy-previous", false)?)?;
                    if !flags.text("rows").is_empty() {
                        patch_rows(&mut draft, &load(flags.text("rows"))?)?;
                    }
                    let rows:Vec<_>=draft.rows().iter().map(|r|mittagsband_core::json_value!({"student_id":r.student_id(),"name":r.name(),"selected":r.selected,"grade":r.grade,"home_group":r.home_group,"status":r.status,"display_status":r.display_status(),"attributes":r.attributes})).collect();
                    let preview = mittagsband_core::json_value!({"start_year":draft.start_year(),"source_year":draft.source_year(),"rows":rows});
                    (app.prepare_school_year(ctx, &draft)?, preview)
                }
                "delete" => {
                    allowed(flags, &["year"])?;
                    (app.prepare_delete_school_year(ctx, old, year)?, Value::Null)
                }
                _ => bail!("school-year erwartet create oder delete"),
            }
        }
        "period" => match action {
            "create" => {
                allowed(
                    flags,
                    &[
                        "year",
                        "name",
                        "start",
                        "end",
                        "source",
                        "days",
                        "scores",
                        "max-wishes",
                        "offers",
                    ],
                )?;
                let year: i16 = flags
                    .integer("year", 0)?
                    .try_into()
                    .context("Ungültiges Startjahr")?;
                let source = (!flags.text("source").is_empty()).then(|| flags.text("source"));
                let mut draft = app.draft_period(ctx, year, source)?;
                draft.period.name = required(flags, "name")?.into();
                draft.period.start = required(flags, "start")?.into();
                draft.period.end = required(flags, "end")?.into();
                if flags.values.contains_key("days") {
                    draft.set_weekdays(if flags.text("days").is_empty() {
                        vec![]
                    } else {
                        flags
                            .text("days")
                            .split(',')
                            .map(str::parse)
                            .collect::<std::result::Result<_, _>>()?
                    })?;
                }
                if flags.values.contains_key("scores") {
                    draft.period.scores = flags
                        .text("scores")
                        .split(',')
                        .map(domain::Score::new)
                        .collect::<Result<_>>()?;
                }
                draft.period.max_wishes = flags.integer("max-wishes", draft.period.max_wishes)?;
                if !flags.text("offers").is_empty() {
                    patch_offers(&mut draft, &load(flags.text("offers"))?)?;
                }
                let offers:Vec<_>=draft.offers().iter().map(|o|mittagsband_core::json_value!({"id":o.id(),"source_offer_id":o.source_offer_id(),"course_id":o.course_id(),"weekday":o.weekday,"selected":o.selected,"variant":o.variant,"conditions":o.conditions})).collect();
                let preview = mittagsband_core::json_value!({"period":draft.period,"source_period":draft.source_period(),"weekdays":draft.weekdays(),"offers":offers});
                (app.prepare_period(ctx, &draft)?, preview)
            }
            "delete" => {
                allowed(flags, &["period"])?;
                (
                    app.prepare_delete_period(ctx, old, required(flags, "period")?)?,
                    Value::Null,
                )
            }
            _ => bail!("period erwartet create oder delete"),
        },
        "participant" => {
            allowed(flags, &["period", "student"])?;
            if !["add", "remove"].contains(&action) {
                bail!("participant erwartet add oder remove");
            }
            (
                app.prepare_participation(
                    ctx,
                    old,
                    required(flags, "period")?,
                    required(flags, "student")?,
                    action == "add",
                )?,
                Value::Null,
            )
        }
        _ => bail!("Unbekannter Änderungsbefehl"),
    };
    let plan = Plan {
        plan_version: 1,
        expected_revision: revision,
        target: Target::Input(review.snapshot().input.clone()),
    };
    Ok((plan, preview, Some(review)))
}

fn allowed(flags: &Flags, fields: &[&str]) -> Result<()> {
    for key in flags.values.keys() {
        if !fields.contains(&key.as_str())
            && !["yes", "json", "dry-run", "revision"].contains(&key.as_str())
        {
            bail!("Option --{key} ist für diesen Unterbefehl nicht zulässig");
        }
    }
    Ok(())
}
fn patches<'a>(value: &'a Value, fields: &[&str], id: &str) -> Result<Vec<&'a Value>> {
    let rows = value
        .as_array()
        .context("Eine JSON-Liste mit Bearbeitungen wird erwartet")?;
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let object = row
            .as_object()
            .context("Jede Bearbeitung muss ein Objekt sein")?;
        if object.keys().any(|key| !fields.contains(&key.as_str())) {
            bail!("Unbekanntes Feld in Bearbeitung");
        }
        let key = row[id]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Kennung der Bearbeitung fehlt")?;
        if !seen.insert(key) {
            bail!("Mehrfache Bearbeitung für {key}");
        }
    }
    Ok(rows.iter().collect())
}
fn patch_rows(draft: &mut application::SchoolYearDraft, value: &Value) -> Result<()> {
    for patch in patches(
        value,
        &[
            "student_id",
            "selected",
            "grade",
            "home_group",
            "status",
            "attributes",
        ],
        "student_id",
    )? {
        let id = patch["student_id"]
            .as_str()
            .context("Schülerkennung fehlt")?;
        let row = draft
            .rows_mut()
            .iter_mut()
            .find(|r| r.student_id() == id)
            .context("Schüler ist nicht in dieser Übernahmevorschau enthalten")?;
        let fields = patch.as_object().context("Objekt fehlt")?;
        if let Some(value) = fields.get("selected") {
            row.selected = value
                .as_bool()
                .context("selected muss true oder false sein")?;
        }
        if let Some(value) = fields.get("grade") {
            row.grade = value.as_i64().context("grade muss eine ganze Zahl sein")?;
        }
        if let Some(value) = fields.get("home_group") {
            let text = if value.is_null() {
                Some("")
            } else {
                value.as_str()
            };
            row.home_group = text
                .context("home_group muss Text oder null sein")?
                .trim()
                .into();
        }
        if let Some(value) = fields.get("status") {
            row.status = domain::from_json_value(value)?;
        }
        if let Some(value) = fields.get("attributes") {
            row.attributes = value
                .as_object()
                .context("attributes muss ein Objekt sein")?
                .clone();
        }
    }
    Ok(())
}
fn patch_offers(draft: &mut application::PeriodDraft, value: &Value) -> Result<()> {
    for patch in patches(
        value,
        &[
            "source_offer_id",
            "selected",
            "weekday",
            "variant",
            "conditions",
        ],
        "source_offer_id",
    )? {
        let id = patch["source_offer_id"]
            .as_str()
            .context("Angebotskennung fehlt")?;
        let row = draft
            .offers_mut()
            .iter_mut()
            .find(|o| o.source_offer_id() == id)
            .context("Angebot ist nicht in dieser Übernahmevorschau enthalten")?;
        let fields = patch.as_object().context("Objekt fehlt")?;
        if let Some(value) = fields.get("selected") {
            row.selected = value
                .as_bool()
                .context("selected muss true oder false sein")?;
        }
        if let Some(value) = fields.get("weekday") {
            row.weekday = if value.is_null() {
                None
            } else {
                Some(
                    value
                        .as_i64()
                        .context("weekday muss eine ganze Zahl oder null sein")?,
                )
            };
        }
        if let Some(value) = fields.get("variant") {
            row.variant = value.as_str().context("variant muss Text sein")?.into();
        }
        if let Some(value) = fields.get("conditions") {
            row.conditions = domain::from_json_value(value)?;
        }
    }
    Ok(())
}
