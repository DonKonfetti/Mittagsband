//! Einrichtung des MCP-Servers in KI-Agenten: erkennen, eintragen, Stand abfragen, entfernen.
//! Die Dateien der Agenten ändert nur deren eigenes Programm. Was es ausführt, steht vorher in
//! einem [`Plan`], dem der Benutzer zustimmt.
//!
//! Den Eintrag in Claude Code liest Mittagsband selbst: `claude mcp get` startet unter Umständen
//! den eingetragenen Server, nennt auch Einträge mit anderem Geltungsbereich und trennt die
//! Argumente nicht.
use crate::{application::Error, config, context::Context};
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::File,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

/// Vor jeder Einrichtung anzuzeigen.
pub const PRIVACY: &str = "Der Agent überträgt, was er aus der Planung liest, an seinen Anbieter: Namen, Klassen, Stammgruppen, Geschlecht und Merkmale von Kindern. Ob das zulässig ist, muss die Schule vorher klären. Bis dahin nur erfundene Daten verwenden.";

/// Unter diesem Namen steht der Server im Agenten.
const NAME: &str = "mittagsband";
const SERVER: &str = if cfg!(windows) {
    "mittagsband-mcp.exe"
} else {
    "mittagsband-mcp"
};
/// So lange darf ein Aufruf des Agentenprogramms dauern.
const PATIENCE: Duration = Duration::from_secs(30);
/// Mehr Ausgabe braucht keine Auswertung.
const MAX_OUTPUT: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Client {
    ClaudeCode,
    Codex,
}

impl Client {
    pub const ALL: [Self; 2] = [Self::ClaudeCode, Self::Codex];

    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex und ChatGPT-Desktop",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|client| client.id() == id)
    }

    fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Install,
    Uninstall,
}

/// Vorhandener Eintrag, wie ihn der Agent nennt.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub command: String,
    pub args: Vec<String>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    /// Das Programm des Agenten ist nicht auffindbar.
    NotFound,
    NotInstalled,
    /// Dieses Programm mit dieser Planung.
    Installed {
        entry: Entry,
    },
    /// Eine andere Datei, eine andere Planung oder abgeschaltet; `None`: Angaben nicht lesbar.
    Differs {
        entry: Option<Entry>,
    },
    /// Der Agent antwortet nicht wie erwartet.
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    pub client: Client,
    pub name: &'static str,
    #[serde(flatten)]
    pub state: State,
    /// Der Stand in Worten.
    pub text: String,
}

/// Eintrag zum Einfügen von Hand.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Manual {
    pub file: String,
    pub text: String,
}

/// Was eine Einrichtung oder Entfernung ausführt. [`Setup::apply`] führt genau das aus.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plan {
    pub client: Client,
    pub name: &'static str,
    pub action: Action,
    /// Befehle zum Anzeigen. Leer: nichts zu tun, oder es gibt nur `manual`.
    pub commands: Vec<String>,
    /// Was der Benutzer außerdem wissen muss.
    pub notes: Vec<String>,
    /// Statt der Befehle, wenn das Programm des Agenten fehlt.
    pub manual: Option<Manual>,
    #[serde(skip)]
    program: PathBuf,
    #[serde(skip)]
    steps: Vec<Vec<String>>,
    #[serde(skip)]
    allowed: Option<Vec<String>>,
    #[serde(skip)]
    before: State,
    /// Der vollständige bisherige Eintrag, auch mit Angaben, die Mittagsband nicht kennt.
    #[serde(skip)]
    source: String,
    /// Programm und Argumente, die nach der Einrichtung eingetragen sein müssen.
    #[serde(skip)]
    wanted: Vec<String>,
}

/// Optionen des Servers in einem Eintrag.
#[derive(Debug, Default, PartialEq)]
struct Options {
    directory: Option<String>,
    allowed: Vec<String>,
}

impl Options {
    /// `None`, wenn dort etwas anderes steht als die Einrichtung schreibt.
    fn parse(args: &[String]) -> Option<Self> {
        let mut options = Self::default();
        for pair in args.chunks(2) {
            match pair {
                [key, value] if key == "--data-dir" => options.directory = Some(value.clone()),
                [key, value] if key == "--allow-dir" => options.allowed.push(value.clone()),
                _ => return None,
            }
        }
        Some(options)
    }

    fn arguments(&self) -> Vec<String> {
        let directory = self.directory.iter().map(|value| ("--data-dir", value));
        let allowed = self.allowed.iter().map(|value| ("--allow-dir", value));
        directory
            .chain(allowed)
            .flat_map(|(key, value)| [key.to_string(), value.clone()])
            .collect()
    }
}

struct Answer {
    success: bool,
    output: String,
    errors: String,
}

impl Answer {
    fn message(&self) -> String {
        let text = [&self.errors, &self.output]
            .into_iter()
            .map(|text| text.trim())
            .find(|text| !text.is_empty())
            .unwrap_or("keine Meldung");
        text.chars().take(600).collect()
    }
}

/// Der Server neben dem eigenen Programm und die Orte, an denen Agenten installiert sein können.
pub struct Setup {
    server: PathBuf,
    /// Fehlt beim üblichen Ordner; dann findet ihn der Server selbst.
    directory: Option<PathBuf>,
    /// Der übliche Ordner für die Planung.
    default: PathBuf,
    /// Dateien, in denen die Agenten ihre Einträge führen.
    claude: PathBuf,
    codex: PathBuf,
    search: Vec<PathBuf>,
}

impl Setup {
    /// `directory` ist der Datenordner des aufrufenden Programms.
    pub fn new(directory: &Path) -> Result<Self> {
        let program = std::env::current_exe().context("Eigenes Programm ermitteln")?;
        // Eine Verknüpfung auf das Programm hat den Server nicht neben sich. Unter Windows ergäbe
        // das Auflösen Pfade der Form `\\?\C:\…`, mit denen nicht jedes Programm zurechtkommt.
        let program = if cfg!(windows) {
            program
        } else {
            program.canonicalize().unwrap_or(program)
        };
        let default = config::directory("")?;
        let home = default.parent().unwrap_or(&default).to_path_buf();
        Ok(Self {
            server: program.with_file_name(SERVER),
            directory: (directory != default).then(|| directory.to_path_buf()),
            search: search_path(&home),
            claude: agent_folder("CLAUDE_CONFIG_DIR", &home).join(".claude.json"),
            codex: agent_folder("CODEX_HOME", &home.join(".codex")).join("config.toml"),
            default,
        })
    }

    /// Wo der Server liegt oder liegen müsste.
    pub fn server(&self) -> &Path {
        &self.server
    }

    pub fn status(&self, ctx: &Context, client: Client) -> Result<Status> {
        let (state, _) = self.state(ctx, client)?;
        Ok(Status {
            client,
            name: client.name(),
            text: self.describe(&state),
            state,
        })
    }

    /// Ändert nichts. `allowed` sind weitere Austauschordner; ohne Angabe bleiben die bisherigen.
    pub fn prepare(
        &self,
        ctx: &Context,
        client: Client,
        action: Action,
        allowed: Option<Vec<String>>,
    ) -> Result<Plan> {
        let (before, source) = self.state(ctx, client)?;
        if let State::Failed { message } = &before {
            return Err(Error::new("agent_failed", message).into());
        }
        let mut plan = Plan {
            client,
            name: client.name(),
            action,
            commands: vec![],
            notes: vec![],
            manual: None,
            program: self.program(client).unwrap_or_default(),
            steps: vec![],
            allowed,
            before,
            source,
            wanted: vec![],
        };
        match action {
            Action::Install => self.plan_install(&mut plan)?,
            Action::Uninstall => self.plan_uninstall(&mut plan)?,
        }
        let program = plan.program.to_string_lossy().into_owned();
        plan.commands = (plan.steps.iter())
            .map(|step| line(std::iter::once(&program).chain(step)))
            .collect();
        Ok(plan)
    }

    fn plan_install(&self, plan: &mut Plan) -> Result<()> {
        let server = self.checked_server()?;
        let previous = match &plan.before {
            State::Installed { entry } | State::Differs { entry: Some(entry) } => {
                Options::parse(&entry.args)
            }
            _ => None,
        };
        let previous = previous.unwrap_or_default().allowed;
        if matches!(plan.before, State::Installed { .. })
            && plan.allowed.as_ref().is_none_or(|new| *new == previous)
        {
            return Ok(());
        }
        let directory = self.directory.as_deref().map(text).transpose()?;
        let options = Options {
            directory: directory.map(Into::into),
            allowed: plan.allowed.clone().unwrap_or(previous),
        };
        for folder in &options.allowed {
            if !Path::new(folder).is_absolute() {
                let message = format!("Für --allow-dir ist ein vollständiger Pfad nötig: {folder}");
                return Err(Error::new("invalid", &message).into());
            }
        }
        let arguments = options.arguments();
        plan.wanted = vec![server.into()];
        plan.wanted.extend(arguments.iter().cloned());
        let mut add = words(match plan.client {
            Client::ClaudeCode => &["mcp", "add", "--scope", "user", NAME, "--"],
            Client::Codex => &["mcp", "add", NAME, "--"],
        });
        add.extend(plan.wanted.iter().cloned());
        match &plan.before {
            State::NotFound => {
                plan.manual = Some(self.manual(plan.client, server, &arguments)?);
                return Ok(());
            }
            State::Installed { .. } | State::Differs { .. } => {
                plan.notes.push(self.replaced(&plan.before));
                plan.notes.push("Eigene Einstellungen zu diesem Eintrag, etwa dauerhafte Freigaben oder Zeitlimits, können dabei entfallen.".into());
                // Claude Code lehnt einen vorhandenen Namen ab, Codex ersetzt ihn.
                if plan.client == Client::ClaudeCode {
                    plan.steps.push(remove(plan.client));
                    plan.notes.push("Scheitert das Eintragen, stellt Mittagsband den bisherigen Eintrag wieder her.".into());
                }
            }
            _ => {}
        }
        plan.steps.push(add);
        Ok(())
    }

    fn plan_uninstall(&self, plan: &mut Plan) -> Result<()> {
        match &plan.before {
            State::NotFound => {
                let message = format!(
                    "Das Programm „{}“ wurde nicht gefunden. Falls es einen Eintrag „{NAME}“ gibt, lässt er sich in dieser Datei von Hand entfernen: {}",
                    plan.client.program(),
                    self.file(plan.client).display()
                );
                Err(Error::new("agent_missing", &message).into())
            }
            State::NotInstalled => Ok(()),
            before => {
                plan.notes.push(self.replaced(before));
                plan.steps.push(remove(plan.client));
                Ok(())
            }
        }
    }

    /// Führt den gezeigten Plan aus, wenn er noch zum Stand des Agenten passt.
    pub fn apply(&self, ctx: &Context, plan: &Plan) -> Result<()> {
        if self.prepare(ctx, plan.client, plan.action, plan.allowed.clone())? != *plan {
            return Err(Error::new(
                "conflict",
                "Der Eintrag im Agenten hat sich inzwischen geändert. Bitte noch einmal beginnen.",
            )
            .into());
        }
        if plan.steps.is_empty() {
            return Ok(());
        }
        let result = self.execute(ctx, plan);
        // Auch nach einem Abbruch oder Fehler zählt, was der Agent jetzt eingetragen hat.
        let now = self.state(&Context::background(), plan.client);
        let now = now.map(|(state, _)| state);
        let done = now.as_ref().is_ok_and(|now| match (plan.action, now) {
            (Action::Install, State::Installed { entry }) => std::iter::once(&entry.command)
                .chain(&entry.args)
                .eq(&plan.wanted),
            (Action::Uninstall, now) => *now == State::NotInstalled,
            _ => false,
        });
        if done {
            return Ok(());
        }
        let lost = plan.action == Action::Install && plan.before != State::NotInstalled;
        let lost = lost && now.is_ok_and(|now| now == State::NotInstalled);
        let error = result.err().unwrap_or_else(|| {
            agent_failed(plan.client, "Der Eintrag entspricht danach nicht dem Plan.").into()
        });
        if !lost {
            return Err(error);
        }
        let message = match self.restore(plan) {
            Some(source) if source == plan.source => {
                "Der neue Eintrag ließ sich nicht anlegen, der bisherige ist wiederhergestellt."
            }
            // Ein anderer Aufruf kam dazwischen, oder der Agent hat Angaben verworfen.
            Some(_) => {
                "Der neue Eintrag ließ sich nicht anlegen, und der jetzige entspricht nicht ganz dem bisherigen. Bitte den Eintrag im Agenten prüfen."
            }
            None => {
                "Der bisherige Eintrag ist entfernt, der neue ließ sich aber nicht anlegen. Bitte noch einmal einrichten."
            }
        };
        Err(error.context(Error::new("agent_failed", message)))
    }

    /// Trägt den bisherigen Eintrag mit allen Angaben wieder ein, auch nach einem Abbruch, und
    /// nennt den Eintrag, der danach dort steht.
    fn restore(&self, plan: &Plan) -> Option<String> {
        if plan.client != Client::ClaudeCode {
            return None;
        }
        let ctx = Context::background();
        // Über die Eingabe, denn ein Eintrag kann Zugangsdaten enthalten.
        let add = words(&["mcp", "add-json", "--scope", "user", NAME, "-"]);
        // Ob es geklappt hat, zeigt der Eintrag und nicht die Antwort.
        let _ = self.run(&ctx, plan.client, &plan.program, &add, &plan.source);
        let (_, source) = self.state(&ctx, plan.client).ok()?;
        Some(source).filter(|source| !source.is_empty())
    }

    fn execute(&self, ctx: &Context, plan: &Plan) -> Result<()> {
        for step in &plan.steps {
            let answer = self.run(ctx, plan.client, &plan.program, step, "")?;
            if !answer.success {
                return Err(agent_failed(plan.client, &answer.message()).into());
            }
        }
        Ok(())
    }

    fn checked_server(&self) -> Result<&str> {
        let place = self.server.display();
        if !self.server.is_file() {
            let message = format!(
                "Der MCP-Server fehlt. Er gehört in denselben Ordner wie dieses Programm: {place}"
            );
            return Err(Error::new("server_missing", &message).into());
        }
        // macOS startet eine frisch geladene App aus einem Ordner, den es danach nicht mehr gibt.
        if (self.server.components()).any(|part| part.as_os_str() == "AppTranslocation") {
            return Err(Error::new(
                "server_missing",
                "macOS führt Mittagsband gerade aus einem vorübergehenden Ordner aus. Bitte die App in den Ordner „Programme“ verschieben und neu starten.",
            )
            .into());
        }
        text(&self.server)
    }

    fn program(&self, client: Client) -> Option<PathBuf> {
        let name = client.program();
        let files = if cfg!(windows) {
            // npm legt daneben ein gleichnamiges Shellskript ab, das Windows nicht startet.
            vec![format!("{name}.exe"), format!("{name}.cmd")]
        } else {
            vec![name.to_string()]
        };
        (self.search.iter())
            .flat_map(|folder| files.iter().map(|file| folder.join(file)))
            .find(|file| is_program(file) && !is_ambiguous_script(file))
    }

    fn file(&self, client: Client) -> &Path {
        match client {
            Client::ClaudeCode => &self.claude,
            Client::Codex => &self.codex,
        }
    }

    /// Der Stand und der vollständige Eintrag, um spätere Änderungen daran zu erkennen.
    fn state(&self, ctx: &Context, client: Client) -> Result<(State, String)> {
        ctx.check()?;
        let Some(program) = self.program(client) else {
            return Ok((State::NotFound, String::new()));
        };
        let found = match client {
            Client::ClaudeCode => claude_entry(&self.claude),
            Client::Codex => self.codex_entry(ctx, &program),
        };
        let (entry, source) = match found {
            Ok(Some(found)) => found,
            Ok(None) => return Ok((State::NotInstalled, String::new())),
            Err(error) => {
                // Nur Störungen des Agenten gehören zum Stand, nicht der Abbruch durch den Benutzer.
                ctx.check()?;
                let message = match error.downcast_ref::<Error>() {
                    Some(known) => known.message.clone(),
                    None => format!("{error:#}"),
                };
                return Ok((State::Failed { message }, String::new()));
            }
        };
        let state = match entry {
            Some(entry) if entry.enabled && self.matches(&entry) => State::Installed { entry },
            entry => State::Differs { entry },
        };
        Ok((state, source))
    }

    fn codex_entry(&self, ctx: &Context, program: &Path) -> Result<Option<Found>> {
        let get = words(&["mcp", "get", NAME, "--json"]);
        let answer = self.run(ctx, Client::Codex, program, &get, "")?;
        if !answer.success && answer.message().contains("No MCP server") {
            return Ok(None);
        }
        if !answer.success {
            return Err(agent_failed(Client::Codex, &answer.message()).into());
        }
        // Die Ausgabe verschweigt einzelne Freigaben. Deshalb zählt die ganze Datei; eine fremde
        // Änderung darin kostet höchstens eine zweite Rückfrage.
        let source = std::fs::read(&self.codex).context("Einstellungen von Codex lesen")?;
        let source = String::from_utf8_lossy(&source).into_owned();
        Ok(Some((parse_codex(&answer.output), source)))
    }

    fn matches(&self, entry: &Entry) -> bool {
        same_place(Path::new(&entry.command), &self.server)
            && Options::parse(&entry.args).is_some_and(|options| {
                let own = self.directory.as_deref().unwrap_or(&self.default);
                let entered = options.directory.map(PathBuf::from);
                same_place(entered.as_deref().unwrap_or(&self.default), own)
            })
    }

    fn describe(&self, state: &State) -> String {
        match state {
            State::NotFound => "Auf diesem Rechner nicht gefunden".into(),
            State::NotInstalled => "Nicht eingerichtet".into(),
            State::Installed { .. } => "Eingerichtet".into(),
            State::Differs { entry: None } => "Eingetragen; die Angaben sind nicht lesbar".into(),
            State::Differs { entry: Some(entry) } => {
                let place = Path::new(&entry.command);
                if !entry.enabled {
                    "Eingetragen, aber im Agenten abgeschaltet".into()
                } else if same_place(place, &self.server) {
                    let options = match &entry.args[..] {
                        [] => "der übliche Ordner für die Planung".into(),
                        args => line(args),
                    };
                    format!("Eingetragen mit anderen Angaben: {options}")
                } else if place.is_absolute() && !place.exists() {
                    format!(
                        "Eingetragen, aber das Programm fehlt dort: {}",
                        entry.command
                    )
                } else {
                    format!("Eingetragen ist ein anderes Programm: {}", entry.command)
                }
            }
            State::Failed { message } => format!("Stand nicht abfragbar: {message}"),
        }
    }

    fn replaced(&self, state: &State) -> String {
        match state {
            State::Installed { entry } | State::Differs { entry: Some(entry) } => format!(
                "Bisheriger Eintrag: {}",
                line(std::iter::once(&entry.command).chain(&entry.args))
            ),
            _ => "Der bisherige Eintrag ist nicht lesbar.".into(),
        }
    }

    fn manual(&self, client: Client, server: &str, arguments: &[String]) -> Result<Manual> {
        // JSON-Texte sind auch in TOML gültig.
        let command = serde_json::to_string(server)?;
        let arguments = serde_json::to_string(arguments)?;
        let text = match client {
            Client::ClaudeCode => format!(
                "{{\n  \"mcpServers\": {{\n    \"{NAME}\": {{\"type\": \"stdio\", \"command\": {command}, \"args\": {arguments}}}\n  }}\n}}"
            ),
            Client::Codex => {
                format!("[mcp_servers.{NAME}]\ncommand = {command}\nargs = {arguments}")
            }
        };
        let file = self.file(client).display().to_string();
        Ok(Manual { file, text })
    }

    /// Startet das Programm des Agenten und wartet auf sein Ende.
    fn run(
        &self,
        ctx: &Context,
        client: Client,
        program: &Path,
        arguments: &[String],
        input: &str,
    ) -> Result<Answer> {
        ctx.check()?;
        // Dateien statt Pipes: Ein Kindprozess des Agenten könnte eine Pipe offen halten.
        let (output, errors) = (tempfile::tempfile()?, tempfile::tempfile()?);
        let mut source = tempfile::tempfile()?;
        source.write_all(input.as_bytes())?;
        source.rewind()?;
        let mut command = Command::new(program);
        command
            .args(arguments)
            .stdin(Stdio::from(source))
            .stdout(output.try_clone()?)
            .stderr(errors.try_clone()?)
            // Beide Agenten beachten auch Einstellungen im aktuellen Ordner.
            .current_dir(neutral_folder());
        // Mit npm installierte Agenten brauchen `node`. Ein per Doppelklick gestartetes Programm
        // kennt dessen Ordner unter macOS nicht. Zuerst gilt das `node` neben dem Agenten.
        let folders = program.parent().into_iter();
        if let Ok(path) = std::env::join_paths(folders.chain(self.search.iter().map(|f| &**f))) {
            command.env("PATH", path);
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|error| agent_failed(client, &format!("Start nicht möglich: {error}")))?;
        let limit = ctx.with_timeout(PATIENCE);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if let Err(stopped) = limit.check() {
                stop(&mut child);
                ctx.check()?;
                return Err(stopped.context(agent_failed(client, "Es antwortet nicht.")));
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        Ok(Answer {
            success: status.success(),
            output: read(output)?,
            errors: read(errors)?,
        })
    }
}

fn agent_failed(client: Client, message: &str) -> Error {
    let message = format!("Das Programm „{}“ meldet: {message}", client.program());
    Error::new("agent_failed", &message)
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn line<'a>(words: impl IntoIterator<Item = &'a String>) -> String {
    let words: Vec<_> = words.into_iter().map(|word| quote(word)).collect();
    words.join(" ")
}

/// Beendet auch, was der Agent selbst gestartet hat; mit npm installiert ist er nur ein Starter.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: Der Aufruf bekommt nur Zahlen. Das Kind ist noch nicht abgeholt, seine Nummer
        // und damit die seiner eigenen Gruppe ist also nicht neu vergeben.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new(neutral_folder().join("System32\\taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn remove(client: Client) -> Vec<String> {
    words(match client {
        Client::ClaudeCode => &["mcp", "remove", "--scope", "user", NAME],
        Client::Codex => &["mcp", "remove", NAME],
    })
}

fn read(mut file: File) -> Result<String> {
    let mut bytes = vec![];
    file.rewind()?;
    file.take(MAX_OUTPUT).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| {
        let message = format!(
            "Der Pfad ist nicht als Text darstellbar: {}",
            path.display()
        );
        Error::new("invalid", &message).into()
    })
}

fn same_place(a: &Path, b: &Path) -> bool {
    a == b || same_file::is_same_file(a, b).unwrap_or(false)
}

#[cfg(unix)]
fn is_program(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    file.metadata()
        .is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
}

/// Programme aus dem Microsoft Store sind Verweise, denen Rust nicht folgen kann.
#[cfg(not(unix))]
fn is_program(file: &Path) -> bool {
    file.symlink_metadata().is_ok_and(|data| !data.is_dir())
}

/// Startskripte führt unter Windows `cmd.exe` aus und ersetzt dabei `%NAME%` auch im Pfad.
fn is_ambiguous_script(file: &Path) -> bool {
    let is_script = file.extension().is_some_and(|extension| extension == "cmd");
    is_script && file.to_string_lossy().contains('%')
}

/// Wo ein Agent seine Einstellungen führt. Relative Angaben versteht er von seinem Startordner aus.
fn agent_folder(variable: &str, default: &Path) -> PathBuf {
    match std::env::var_os(variable).filter(|value| !value.is_empty()) {
        Some(folder) => neutral_folder().join(folder),
        None => default.into(),
    }
}

/// Mit `nvm` installierte Fassungen von Node.js, die neueste zuerst.
fn nvm_folders(root: &Path) -> Vec<PathBuf> {
    let versions = std::fs::read_dir(root.join("versions/node"));
    let mut versions: Vec<_> = (versions.into_iter().flatten().flatten())
        .filter_map(|folder| {
            let name = folder.file_name().into_string().ok()?;
            let numbers = name.strip_prefix('v')?.split('.');
            let numbers: Vec<u32> = numbers.map(str::parse).collect::<Result<_, _>>().ok()?;
            Some((numbers, folder.path().join("bin")))
        })
        .collect();
    versions.sort_by(|a, b| b.cmp(a));
    versions.into_iter().map(|(_, folder)| folder).collect()
}

fn neutral_folder() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("SystemRoot").map_or_else(|| "C:\\".into(), PathBuf::from)
    } else {
        "/".into()
    }
}

/// Der Suchpfad und danach die üblichen Orte: Ein per Doppelklick gestartetes Programm kennt den
/// Suchpfad der Shell nicht überall.
fn search_path(home: &Path) -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<_> = std::env::split_paths(&path).collect();
    folders.extend([".local/bin", ".claude/local", ".npm-global/bin"].map(|f| home.join(f)));
    let variable = |name: &str| std::env::var_os(name).filter(|value: &OsString| !value.is_empty());
    if cfg!(windows) {
        folders.extend(variable("APPDATA").map(|data| Path::new(&data).join("npm")));
        folders.extend(
            variable("LOCALAPPDATA")
                .map(|data| Path::new(&data).join("Programs\\OpenAI\\Codex\\bin")),
        );
    } else {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
        let nvm = variable("NVM_DIR").map_or_else(|| home.join(".nvm"), PathBuf::from);
        folders.extend(nvm_folders(&nvm));
        // ChatGPT-Desktop bringt `codex` selbst mit.
        if cfg!(target_os = "macos") {
            let app = "Applications/ChatGPT.app/Contents/Resources";
            folders.extend([Path::new("/").join(app), home.join(app)]);
        } else {
            folders.push("/usr/lib/chatgpt/resources".into());
        }
    }
    // Relative Einträge hingen davon ab, wo das Programm gestartet wurde.
    folders.retain(|folder| folder.is_absolute());
    let mut seen = std::collections::HashSet::new();
    folders.retain(|folder| seen.insert(folder.clone()));
    folders
}

/// Ein gefundener Eintrag, soweit verständlich, und sein vollständiger Text.
type Found = (Option<Entry>, String);

/// Nur der Eintrag für alle Ordner des Benutzers; ihn ändert die Einrichtung mit `--scope user`.
fn claude_entry(file: &Path) -> Result<Option<Found>> {
    #[derive(Deserialize)]
    struct Server {
        #[serde(rename = "type", default)]
        kind: Option<String>,
        command: String,
        #[serde(default)]
        args: Vec<String>,
    }
    let text = match std::fs::read(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Einstellungen von Claude Code lesen"),
    };
    // Claude Code versteht auch eine Datei, die ein Editor mit einer Kennung am Anfang gespeichert hat.
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text);
    let settings: serde_json::Value =
        serde_json::from_slice(text).context("Einstellungen von Claude Code lesen")?;
    let Some(server) = settings.get("mcpServers").and_then(|list| list.get(NAME)) else {
        return Ok(None);
    };
    let entry = Server::deserialize(server).ok();
    let entry = entry.filter(|entry| entry.kind.as_deref().is_none_or(|kind| kind == "stdio"));
    let entry = entry.map(|entry| Entry {
        command: entry.command,
        args: entry.args,
        enabled: true,
    });
    Ok(Some((entry, server.to_string())))
}

fn parse_codex(output: &str) -> Option<Entry> {
    #[derive(Deserialize)]
    struct Server {
        #[serde(default = "enabled")]
        enabled: bool,
        transport: Transport,
    }
    #[derive(Deserialize)]
    struct Transport {
        command: String,
        #[serde(default)]
        args: Vec<String>,
    }
    fn enabled() -> bool {
        true
    }
    let server: Server = serde_json::from_str(output).ok()?;
    Some(Entry {
        command: server.transport.command,
        args: server.transport.args,
        enabled: server.enabled,
    })
}

/// Nur zum Anzeigen, so dass sich der Befehl in eine Shell einfügen lässt.
fn quote(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_./:=\\".contains(c);
    if !word.is_empty() && word.chars().all(plain) && (cfg!(windows) || !word.contains('\\')) {
        word.into()
    } else if cfg!(windows) {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(root: &Path) -> Setup {
        Setup {
            server: root.join(SERVER),
            directory: None,
            default: root.join("home/.mittagsband"),
            claude: root.join("home/.claude.json"),
            codex: root.join("home/config.toml"),
            search: vec![root.join("agenten")],
        }
    }

    fn code(error: &anyhow::Error) -> String {
        crate::application::describe(error).code
    }

    #[test]
    fn options_keep_their_boundaries_and_reject_foreign_ones() {
        let options = Options {
            directory: Some("/a --allow-dir /b".into()),
            allowed: vec!["/c d".into(), "/e".into()],
        };
        assert_eq!(Options::parse(&options.arguments()), Some(options));
        assert_eq!(Options::parse(&[]), Some(Options::default()));
        for foreign in [&["--db", "/x"][..], &["planung"], &["--data-dir"]] {
            assert_eq!(Options::parse(&words(foreign)), None, "{foreign:?}");
        }
    }

    /// Einstellungen von Claude Code 2.1.358 und Ausgabe von Codex 0.180.0.
    #[test]
    fn entries_of_both_agents_are_read() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join(".claude.json");
        let read = |text: &str| {
            std::fs::write(&file, text).unwrap();
            claude_entry(&file)
        };
        assert_eq!(claude_entry(&file).unwrap(), None);
        // Einträge, die nur für einen Ordner gelten, gehören nicht dazu.
        let local = r#"{"projects":{"/":{"mcpServers":{"mittagsband":{"command":"/fremd"}}}}}"#;
        assert_eq!(read(local).unwrap(), None);
        let own = r#"{"mcpServers":{"mittagsband":{"type":"stdio","command":"/x","args":["--data-dir","/a b"],"env":{"A":"b"}}}}"#;
        let (entry, source) = read(own).unwrap().unwrap();
        let entry = entry.unwrap();
        assert_eq!(entry.command, "/x");
        assert_eq!(entry.args, ["--data-dir", "/a b"]);
        assert!(source.contains(r#""env":{"A":"b"}"#), "{source}");
        assert!(read(&format!("\u{feff}{own}")).unwrap().is_some());
        let remote =
            r#"{"mcpServers":{"mittagsband":{"type":"http","url":"https://example.org"}}}"#;
        assert_eq!(read(remote).unwrap().unwrap().0, None);
        assert!(read("{").is_err());

        let codex = r#"{"name":"mittagsband","enabled":false,"transport":{"type":"stdio","command":"/x","args":["--data-dir","/a b"],"env":null}}"#;
        let entry = parse_codex(codex).unwrap();
        assert_eq!(entry.args, ["--data-dir", "/a b"]);
        assert!(!entry.enabled);
        assert_eq!(parse_codex(r#"{"transport":{"type":"http"}}"#), None);
    }

    #[test]
    fn agents_installed_with_nvm_are_found() {
        let root = tempfile::tempdir().unwrap();
        for version in ["v9.1.0", "v24.2.0", "v24.10.1", "system"] {
            std::fs::create_dir_all(root.path().join("versions/node").join(version)).unwrap();
        }
        let folders = nvm_folders(root.path());
        let versions = ["v24.10.1", "v24.2.0", "v9.1.0"];
        let folder = |name| root.path().join("versions/node").join(name).join("bin");
        assert_eq!(folders, versions.map(folder));
        assert!(nvm_folders(&root.path().join("fehlt")).is_empty());
        assert!(is_ambiguous_script(Path::new("C:/%A%/claude.cmd")));
        assert!(!is_ambiguous_script(Path::new("C:/A/claude.cmd")));
    }

    #[test]
    fn missing_agent_yields_the_entry_to_paste() {
        let root = tempfile::tempdir().unwrap();
        let mut setup = setup(root.path());
        let ctx = Context::background();
        let install = |setup: &Setup, client| setup.prepare(&ctx, client, Action::Install, None);

        let missing = install(&setup, Client::Codex).unwrap_err();
        assert_eq!(code(&missing), "server_missing");
        assert!(missing.to_string().contains(SERVER));

        std::fs::write(&setup.server, "").unwrap();
        setup.directory = Some(root.path().join("eigene \"Planung\""));
        for client in Client::ALL {
            assert_eq!(setup.status(&ctx, client).unwrap().state, State::NotFound);
            let plan = install(&setup, client).unwrap();
            assert!(plan.commands.is_empty());
            let manual = plan.manual.unwrap();
            // Der TOML-Eintrag unterscheidet sich nur im Rahmen.
            let values = match client {
                Client::ClaudeCode => {
                    let json: serde_json::Value = serde_json::from_str(&manual.text).unwrap();
                    json["mcpServers"][NAME].clone()
                }
                Client::Codex => {
                    let mut lines = manual.text.lines();
                    assert_eq!(lines.next(), Some("[mcp_servers.mittagsband]"));
                    let value = |line: &str, key: &str| -> serde_json::Value {
                        serde_json::from_str(line.strip_prefix(key).unwrap()).unwrap()
                    };
                    serde_json::json!({
                        "command": value(lines.next().unwrap(), "command = "),
                        "args": value(lines.next().unwrap(), "args = "),
                    })
                }
            };
            assert_eq!(values["command"], setup.server.to_str().unwrap());
            let own = setup.directory.as_ref().unwrap().to_str().unwrap();
            assert_eq!(values["args"], serde_json::json!(["--data-dir", own]));
            let removal = setup.prepare(&ctx, client, Action::Uninstall, None);
            assert_eq!(code(&removal.unwrap_err()), "agent_missing");
        }

        setup.server = root.path().join("AppTranslocation").join(SERVER);
        std::fs::create_dir(setup.server.parent().unwrap()).unwrap();
        std::fs::write(&setup.server, "").unwrap();
        let moved = install(&setup, Client::Codex).unwrap_err();
        assert!(moved.to_string().contains("„Programme“"));
    }

    #[cfg(unix)]
    fn script(setup: &Setup, name: &str, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        let file = setup.search[0].join(name);
        std::fs::create_dir_all(&setup.search[0]).unwrap();
        std::fs::create_dir_all(setup.codex.parent().unwrap()).unwrap();
        std::fs::write(&file, format!("#!/bin/sh\n{text}\n")).unwrap();
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_hanging_agent_is_stopped_with_its_children() {
        let root = tempfile::tempdir().unwrap();
        let setup = setup(root.path());
        let late = root.path().join("spaet");
        let text = format!(
            "(/bin/sleep 1; echo x > {}) &\nwait",
            quote(late.to_str().unwrap())
        );
        script(&setup, "codex", &text);
        let started = std::time::Instant::now();
        let ctx = Context::background().with_timeout(Duration::from_millis(200));
        let error = setup.status(&ctx, Client::Codex).unwrap_err();
        assert_eq!(code(&error), "time_limit");
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!late.exists());
    }

    /// Beim Beenden bricht die Oberfläche eine laufende Einrichtung ab.
    #[cfg(unix)]
    #[test]
    fn a_cancelled_replacement_restores_the_whole_entry() {
        let root = tempfile::tempdir().unwrap();
        let setup = setup(root.path());
        std::fs::write(&setup.server, "").unwrap();
        let adding = root.path().join("laeuft");
        let [file, mark] = [&setup.claude, &adding].map(|path| quote(path.to_str().unwrap()));
        let wrap = |server: &str| format!(r#"{{"mcpServers":{{"mittagsband":{server}}}}}"#);
        let old = r#"{"args":[],"command":"/alt","env":{"A":"b"}}"#;
        let other = wrap(r#"{"args":[],"command":"/alt"}"#);
        for (restore, message) in [
            ("$(/bin/cat)", "ist wiederhergestellt"),
            (
                r#"{"args":[],"command":"/alt"}"#,
                "nicht ganz dem bisherigen",
            ),
        ] {
            let restored = if restore.starts_with('$') {
                format!(r#"echo "{{\"mcpServers\":{{\"mittagsband\":{restore}}}}}" > {file}"#)
            } else {
                format!("echo '{other}' > {file}; exit 1")
            };
            let text = format!(
                "case $2 in\nremove) /bin/rm {file};;\nadd) echo > {mark}; exec /bin/sleep 60;;\nadd-json) {restored};;\nesac"
            );
            script(&setup, "claude", &text);
            std::fs::write(&setup.claude, wrap(old)).unwrap();
            let ctx = Context::background();
            let plan = setup.prepare(&ctx, Client::ClaudeCode, Action::Install, None);
            let plan = plan.unwrap();
            let error = std::thread::scope(|scope| {
                scope.spawn(|| {
                    let started = std::time::Instant::now();
                    while !adding.exists() && started.elapsed() < Duration::from_secs(20) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    ctx.cancel();
                });
                setup.apply(&ctx, &plan).unwrap_err()
            });
            assert!(error.to_string().contains(message), "{error:#}");
            assert!(adding.exists());
            std::fs::remove_file(&adding).unwrap();
        }
    }

    /// Freigaben und Zeitlimits verschwinden beim Ersetzen; die Zustimmung galt dem gezeigten Stand.
    #[cfg(unix)]
    #[test]
    fn a_change_after_the_preview_is_a_conflict() {
        let root = tempfile::tempdir().unwrap();
        let setup = setup(root.path());
        std::fs::write(&setup.server, "").unwrap();
        let calls = root.path().join("aufrufe");
        let codex = r#"{"transport":{"command":"/alt"}}"#;
        let log = format!(
            "[ $2 = get ] || echo $2 >> {}",
            quote(calls.to_str().unwrap())
        );
        script(&setup, "codex", &format!("{log}\necho '{codex}'"));
        script(&setup, "claude", &log);
        let ctx = Context::background();
        let claude = |more: &str| {
            format!(r#"{{"mcpServers":{{"mittagsband":{{"command":"/alt"{more}}}}}}}"#)
        };
        for (client, before, after) in [
            (Client::Codex, String::new(), "tool_timeout_sec = 9".into()),
            (Client::ClaudeCode, claude(""), claude(r#","timeout":9"#)),
        ] {
            for action in [Action::Install, Action::Uninstall] {
                std::fs::write(setup.file(client), &before).unwrap();
                let plan = setup.prepare(&ctx, client, action, None).unwrap();
                std::fs::write(setup.file(client), &after).unwrap();
                assert_eq!(code(&setup.apply(&ctx, &plan).unwrap_err()), "conflict");
            }
        }
        assert!(!calls.exists());
    }

    #[test]
    fn commands_can_be_pasted_into_a_shell() {
        assert_eq!(quote("--scope"), "--scope");
        if cfg!(windows) {
            assert_eq!(quote(r"C:\Mein Ordner\x.exe"), r#""C:\Mein Ordner\x.exe""#);
            assert_eq!(quote(r"C:\x.exe"), r"C:\x.exe");
        } else {
            assert_eq!(quote("/mein ordner"), "'/mein ordner'");
            assert_eq!(quote("it's"), r"'it'\''s'");
            assert_eq!(quote(r"a\b"), r"'a\b'");
        }
        assert_eq!(Client::parse("codex"), Some(Client::Codex));
        assert_eq!(Client::parse("claude-desktop"), None);
    }
}
