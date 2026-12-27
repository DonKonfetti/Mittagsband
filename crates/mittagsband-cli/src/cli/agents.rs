//! `mittagsband mcp`: den Server in KI-Agenten einrichten. Regeln und Texte stehen im Kern.
use super::*;
use mittagsband_core::agents::{Action, Client, PRIVACY, Plan, Setup};

pub(super) fn run(
    ctx: &Context,
    directory: &Path,
    args: &[String],
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    diagnostics: &mut dyn Write,
    interactive: bool,
) -> Result<()> {
    let action = args
        .first()
        .context("mcp erwartet install, status oder uninstall")?;
    let (text, boolean): (&[&str], &[&str]) = match action.as_str() {
        "--help" | "-h" => return Ok(out.write_all(USAGE.as_bytes())?),
        "install" => (&["client", "allow-dir"], &["yes", "dry-run"]),
        "uninstall" => (&["client"], &["yes", "dry-run"]),
        "status" => (&[], &["json"]),
        _ => bail!("mcp erwartet install, status oder uninstall"),
    };
    let flags = parse(&args[1..], text, boolean)?;
    if flags.help {
        return Ok(out.write_all(USAGE.as_bytes())?);
    }
    if !flags.rest.is_empty() {
        bail!("Unerwartete Argumente");
    }
    let setup = Setup::new(directory)?;
    if action == "status" {
        return status(ctx, &setup, out, flags.boolean("json", false)?);
    }
    let client = Client::parse(required(&flags, "client")?)
        .context("--client erwartet claude-code oder codex")?;
    let (action, done) = if action == "install" {
        (Action::Install, "Eingerichtet")
    } else {
        (Action::Uninstall, "Entfernt")
    };
    let allowed = (!flags.folders.is_empty()).then(|| flags.folders.clone());
    let plan = setup.prepare(ctx, client, action, allowed)?;
    if let Some(manual) = &plan.manual {
        writeln!(diagnostics, "{PRIVACY}\n")?;
        writeln!(diagnostics, "Eintrag für {}:", manual.file)?;
        writeln!(out, "{}", manual.text)?;
        bail!(
            "{} wurde nicht gefunden und deshalb nicht eingerichtet; der Eintrag oben lässt sich von Hand einfügen",
            plan.name
        );
    }
    if plan.commands.is_empty() {
        writeln!(out, "{}: {}", plan.name, setup.status(ctx, client)?.text)?;
        return Ok(());
    }
    show(diagnostics, &plan)?;
    if flags.boolean("dry-run", false)? {
        return Ok(());
    }
    confirm(ctx, &flags, input, diagnostics, interactive)?;
    setup.apply(ctx, &plan)?;
    writeln!(
        out,
        "{done}: {}. Den Agenten danach neu starten.",
        plan.name
    )?;
    Ok(())
}

fn show(diagnostics: &mut dyn Write, plan: &Plan) -> Result<()> {
    if plan.action == Action::Install {
        writeln!(diagnostics, "{PRIVACY}\n")?;
    }
    for note in &plan.notes {
        writeln!(diagnostics, "Hinweis: {note}")?;
    }
    writeln!(diagnostics, "Mittagsband führt aus:")?;
    for command in &plan.commands {
        writeln!(diagnostics, "  {command}")?;
    }
    Ok(())
}

fn status(ctx: &Context, setup: &Setup, out: &mut dyn Write, as_json: bool) -> Result<()> {
    let clients = (Client::ALL.into_iter())
        .map(|client| setup.status(ctx, client))
        .collect::<Result<Vec<_>>>()?;
    let (server, found) = (setup.server(), setup.server().is_file());
    if as_json {
        return write_json(
            out,
            &mittagsband_core::json_value!({"server": server.to_string_lossy(), "server_found": found, "clients": clients}),
        );
    }
    let missing = if found { "" } else { " (fehlt)" };
    writeln!(out, "MCP-Server: {}{missing}", server.display())?;
    for client in clients {
        writeln!(out, "{}: {}", client.name, client.text)?;
    }
    Ok(())
}
