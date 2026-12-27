//! Einrichtung des MCP-Servers in KI-Agenten: erkennen, eintragen, Stand abfragen, entfernen.
//! Die Dateien der Agenten ändert nur deren eigenes Programm. Was es ausführt, steht vorher in
//! einem [`Plan`], dem der Benutzer zustimmt.
use crate::{application::Error, config, context::Context};
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::File,
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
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

    fn file(self) -> &'static str {
        match self {
            Self::ClaudeCode => ".claude.json",
            Self::Codex => ".codex/config.toml",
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
    /// Alle Optionen in einer Zeile; Claude Code trennt sie in seiner Ausgabe nicht.
    pub options: String,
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
}

/// Optionen des Servers in einem Eintrag.
#[derive(Debug, Default, PartialEq)]
struct Options {
    directory: Option<String>,
    allowed: Vec<String>,
}

impl Options {
    /// `None`, wenn dort etwas anderes steht als die Einrichtung schreibt.
    fn parse(text: &str) -> Option<Self> {
        let mut options = Self::default();
        let mut rest = text.trim();
        while !rest.is_empty() {
            let (key, value) = rest.split_once(' ')?;
            // Pfade enthalten Leerzeichen; ein Wert endet erst vor der nächsten Option.
            let end = [" --data-dir ", " --allow-dir "]
                .iter()
                .filter_map(|next| value.find(next))
                .min()
                .unwrap_or(value.len());
            let (value, next) = value.split_at(end);
            match key {
                "--data-dir" => options.directory = Some(value.into()),
                "--allow-dir" => options.allowed.push(value.into()),
                _ => return None,
            }
            rest = next.trim_start();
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
    /// So melden beide Programme einen fehlenden Eintrag.
    fn is_unknown_server(&self) -> bool {
        !self.success && self.message().contains("No MCP server")
    }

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
    home: PathBuf,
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
            home,
        })
    }

    /// Wo der Server liegt oder liegen müsste.
    pub fn server(&self) -> &Path {
        &self.server
    }

    pub fn status(&self, ctx: &Context, client: Client) -> Result<Status> {
        let state = match self.program(client) {
            None => State::NotFound,
            Some(program) => self.state(ctx, client, &program)?,
        };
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
        let before = self.status(ctx, client)?.state;
        if let State::Failed { message } = &before {
            return Err(agent_failed(client, message).into());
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
        };
        match action {
            Action::Install => self.plan_install(&mut plan)?,
            Action::Uninstall => self.plan_uninstall(&mut plan)?,
        }
        plan.commands = (plan.steps.iter())
            .map(|step| {
                let program = plan.program.to_string_lossy();
                let words = std::iter::once(&*program).chain(step.iter().map(String::as_str));
                words.map(quote).collect::<Vec<_>>().join(" ")
            })
            .collect();
        Ok(plan)
    }

    fn plan_install(&self, plan: &mut Plan) -> Result<()> {
        let server = self.checked_server()?;
        let previous = match &plan.before {
            State::Installed { entry } | State::Differs { entry: Some(entry) } => {
                Options::parse(&entry.options)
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
        let mut add = words(match plan.client {
            Client::ClaudeCode => &["mcp", "add", "--scope", "user", NAME, "--"],
            Client::Codex => &["mcp", "add", NAME, "--"],
        });
        add.push(server.into());
        add.extend(arguments.iter().cloned());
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
                    self.home.join(plan.client.file()).display()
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
        let now = self
            .status(&Context::background(), plan.client)
            .map(|status| status.state);
        let done = now.as_ref().is_ok_and(|now| match plan.action {
            Action::Install => matches!(
                now,
                State::Installed { .. } | State::Differs { entry: None }
            ),
            Action::Uninstall => *now == State::NotInstalled,
        });
        if done && (result.is_ok() || !now.is_ok_and(|now| now == plan.before)) {
            return Ok(());
        }
        result?;
        Err(agent_failed(plan.client, "Der Eintrag entspricht danach nicht dem Plan.").into())
    }

    fn execute(&self, ctx: &Context, plan: &Plan) -> Result<()> {
        for (index, step) in plan.steps.iter().enumerate() {
            let answer = self.run(ctx, plan.client, &plan.program, step);
            let answer = answer.and_then(|answer| {
                if answer.success {
                    return Ok(());
                }
                Err(agent_failed(plan.client, &answer.message()).into())
            });
            if index > 0 && answer.is_err() {
                return answer.context(Error::new(
                    "agent_failed",
                    "Der bisherige Eintrag ist entfernt, der neue ließ sich aber nicht anlegen. Bitte noch einmal einrichten.",
                ));
            }
            answer?;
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
            .find(|file| is_program(file))
    }

    fn state(&self, ctx: &Context, client: Client, program: &Path) -> Result<State> {
        let get = words(match client {
            Client::ClaudeCode => &["mcp", "get", NAME],
            Client::Codex => &["mcp", "get", NAME, "--json"],
        });
        let answer = match self.run(ctx, client, program, &get) {
            Ok(answer) => answer,
            Err(error) => {
                // Nur Störungen des Agenten gehören zum Stand, nicht der Abbruch durch den Benutzer.
                ctx.check()?;
                let message = match error.downcast_ref::<Error>() {
                    Some(known) => known.message.clone(),
                    None => format!("{error:#}"),
                };
                return Ok(State::Failed { message });
            }
        };
        if answer.is_unknown_server() {
            return Ok(State::NotInstalled);
        }
        if !answer.success {
            let message = answer.message();
            return Ok(State::Failed { message });
        }
        let entry = match client {
            Client::ClaudeCode => claude_entry(&answer.output),
            Client::Codex => codex_entry(&answer.output),
        };
        Ok(match entry {
            Some(entry) if entry.enabled && self.matches(&entry) => State::Installed { entry },
            entry => State::Differs { entry },
        })
    }

    fn matches(&self, entry: &Entry) -> bool {
        same_place(Path::new(&entry.command), &self.server)
            && Options::parse(&entry.options).is_some_and(|options| {
                let default = self.home.join(".mittagsband");
                let own = self.directory.as_deref().unwrap_or(&default);
                let entered = options.directory.map(PathBuf::from);
                same_place(entered.as_deref().unwrap_or(&default), own)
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
                    let options = Some(entry.options.as_str()).filter(|text| !text.is_empty());
                    let options = options.unwrap_or("der übliche Ordner für die Planung");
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
                [entry.command.as_str(), &entry.options].join(" ").trim()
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
        let file = self.home.join(client.file()).display().to_string();
        Ok(Manual { file, text })
    }

    /// Startet das Programm des Agenten ohne Eingabe und wartet auf sein Ende.
    fn run(
        &self,
        ctx: &Context,
        client: Client,
        program: &Path,
        arguments: &[String],
    ) -> Result<Answer> {
        ctx.check()?;
        // Dateien statt Pipes: Ein Kindprozess des Agenten könnte eine Pipe offen halten.
        let (output, errors) = (tempfile::tempfile()?, tempfile::tempfile()?);
        let mut command = Command::new(program);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(errors.try_clone()?)
            // Claude Code beachtet auch Einträge, die nur für den aktuellen Ordner gelten.
            .current_dir(neutral_folder());
        // Mit npm installierte Agenten brauchen `node`. Ein per Doppelklick gestartetes Programm
        // kennt dessen Ordner unter macOS nicht.
        if let Ok(path) = std::env::join_paths(&self.search) {
            command.env("PATH", path);
        }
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
                let _ = child.kill();
                let _ = child.wait();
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

/// `claude mcp get` kennt keine maschinenlesbare Ausgabe.
fn claude_entry(output: &str) -> Option<Entry> {
    let value = |key: &str| {
        let line = output
            .lines()
            .find_map(|line| line.trim_start().strip_prefix(key));
        line.map(|text| text.trim().to_string())
    };
    Some(Entry {
        command: value("Command:")?,
        options: value("Args:").unwrap_or_default(),
        enabled: true,
    })
}

fn codex_entry(output: &str) -> Option<Entry> {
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
        options: server.transport.args.join(" "),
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
            home: root.join("home"),
            search: vec![root.join("agenten")],
        }
    }

    fn code(error: &anyhow::Error) -> String {
        crate::application::describe(error).code
    }

    #[test]
    fn options_survive_spaces_and_reject_foreign_ones() {
        let options = Options {
            directory: Some("/a b/--data-dir".into()),
            allowed: vec!["/c d".into(), "/e".into()],
        };
        let text = options.arguments().join(" ");
        assert_eq!(Options::parse(&text), Some(options));
        assert_eq!(Options::parse(""), Some(Options::default()));
        for foreign in ["--db /x", "planung", "--data-dir"] {
            assert_eq!(Options::parse(foreign), None, "{foreign}");
        }
    }

    /// Ausgaben von Claude Code 2.1.358 und Codex 0.180.0.
    #[test]
    fn entries_of_both_agents_are_read() {
        let claude = "mittagsband:\n  Scope: User config (available in all your projects)\n  Status: ✘ Failed to connect\n  Type: stdio\n  Command: /mein ordner/mittagsband-mcp\n  Args: --data-dir /a b\n\nTo remove this server, run: claude mcp remove mittagsband -s user\n";
        let entry = claude_entry(claude).unwrap();
        assert_eq!(entry.command, "/mein ordner/mittagsband-mcp");
        assert_eq!(entry.options, "--data-dir /a b");
        assert_eq!(
            claude_entry("mittagsband:\n  URL: https://example.org"),
            None
        );

        let codex = r#"{"name":"mittagsband","enabled":false,"transport":{"type":"stdio","command":"/x","args":["--data-dir","/a b"],"env":null}}"#;
        let entry = codex_entry(codex).unwrap();
        assert_eq!(entry.options, "--data-dir /a b");
        assert!(!entry.enabled);
        assert_eq!(codex_entry(r#"{"transport":{"type":"http"}}"#), None);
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
    #[test]
    fn a_hanging_agent_is_stopped() {
        use std::{os::unix::fs::PermissionsExt, time::Instant};
        let root = tempfile::tempdir().unwrap();
        let setup = setup(root.path());
        let file = root.path().join("agenten/codex");
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "#!/bin/sh\nexec /bin/sleep 60\n").unwrap();
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o755)).unwrap();
        let started = Instant::now();
        let ctx = Context::background().with_timeout(Duration::from_millis(200));
        let error = setup.status(&ctx, Client::Codex).unwrap_err();
        assert_eq!(code(&error), "time_limit");
        assert!(started.elapsed() < Duration::from_secs(20));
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
