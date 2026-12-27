//! `mittagsband mcp` gegen nachgebildete Agentenprogramme, nie gegen echte.
//!
//! Dieses Testprogramm spielt selbst `claude` und `codex`: Es liegt unter diesen Namen im
//! Suchpfad und verhält sich dann wie Claude Code 2.1.358 und Codex 0.180.0. Das geht auf allen
//! Plattformen ohne Shell und braucht ein eigenes `main`.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output},
};

const EXE: &str = std::env::consts::EXE_SUFFIX;

fn main() -> ExitCode {
    let own = PathBuf::from(std::env::args_os().next().unwrap());
    match own.file_stem().and_then(|name| name.to_str()) {
        Some(name @ ("claude" | "codex")) => agent(name),
        _ => {
            for (name, test) in [
                (
                    "installs_reports_and_removes",
                    installs_reports_and_removes as fn(),
                ),
                (
                    "shows_everything_and_asks_first",
                    shows_everything_and_asks_first,
                ),
                ("replaces_a_moved_server", replaces_a_moved_server),
                (
                    "keeps_or_replaces_exchange_folders",
                    keeps_or_replaces_exchange_folders,
                ),
                (
                    "reports_failures_of_the_agent",
                    reports_failures_of_the_agent,
                ),
                ("rejects_wrong_arguments", rejects_wrong_arguments),
                #[cfg(windows)]
                ("works_with_npm_launchers", works_with_npm_launchers),
            ] {
                test();
                println!("test {name} ... ok");
            }
            ExitCode::SUCCESS
        }
    }
}

/// Claude Code führt seine Einträge in `.claude.json`; diese Datei liest Mittagsband selbst. Bei
/// Codex liegt der Eintrag hier als JSON-Liste aus Programm und Optionen in `config.toml`.
fn agent(name: &str) -> ExitCode {
    let home = PathBuf::from(std::env::var_os("TEST_AGENT_HOME").unwrap());
    let entry = home.join(file(name));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let calls = home.join(format!("{name}-calls"));
    let earlier = fs::read_to_string(&calls).unwrap_or_default();
    fs::write(&calls, format!("{earlier}{}\n", words.join(" "))).unwrap();
    let failing = fs::read_to_string(home.join("fail")).unwrap_or_default();
    if failing.split(' ').any(|step| words[1] == step) {
        // Auch ein Eintrag, den niemand versteht, ist kein Erfolg.
        if failing.contains("garbled") {
            fs::write(entry, r#"{"mcpServers":{"mittagsband":{"type":"http"}}}"#).unwrap();
        }
        eprintln!("Einstellungen beschädigt");
        return ExitCode::FAILURE;
    }
    let claude = name == "claude";
    let stored = fs::read_to_string(&entry).ok();
    match words.as_slice() {
        [
            "mcp",
            "add",
            "--scope",
            "user",
            "mittagsband",
            "--",
            rest @ ..,
        ] if claude => {
            if stored.is_some() {
                eprintln!("MCP server mittagsband already exists in user config");
                return ExitCode::FAILURE;
            }
            fs::write(entry, claude_settings(rest)).unwrap();
        }
        ["mcp", "add-json", "--scope", "user", "mittagsband", "-"] if claude => {
            assert!(stored.is_none());
            let server = std::io::read_to_string(std::io::stdin()).unwrap();
            fs::write(
                entry,
                format!(r#"{{"mcpServers":{{"mittagsband":{server}}}}}"#),
            )
            .unwrap();
        }
        ["mcp", "add", "mittagsband", "--", rest @ ..] if !claude => {
            fs::write(entry, serde_json::to_string(rest).unwrap()).unwrap();
        }
        ["mcp", "remove", "--scope", "user", "mittagsband"] if claude && stored.is_some() => {
            fs::remove_file(entry).unwrap()
        }
        ["mcp", "remove", "mittagsband"] if !claude && stored.is_some() => {
            fs::remove_file(entry).unwrap()
        }
        ["mcp", "get", "mittagsband", "--json"] if !claude && stored.is_some() => {
            let words: Vec<String> = serde_json::from_str(&stored.unwrap()).unwrap();
            println!(
                "{}",
                serde_json::json!({
                    "name": "mittagsband",
                    "enabled": !home.join("disabled").exists(),
                    "transport": {"type": "stdio", "command": words[0], "args": words[1..]},
                })
            );
        }
        // `claude mcp get` würde einen eingetragenen Server starten.
        ["mcp", "get", ..] if !claude => {
            eprintln!("No MCP server named \"mittagsband\".");
            return ExitCode::FAILURE;
        }
        other => panic!("unerwarteter Aufruf: {other:?}"),
    }
    ExitCode::SUCCESS
}

fn file(agent: &str) -> &'static str {
    if agent == "claude" {
        ".claude.json"
    } else {
        "config.toml"
    }
}

fn claude_settings(entry: &[&str]) -> String {
    let server =
        serde_json::json!({"type": "stdio", "command": entry[0], "args": entry[1..], "env": {}});
    serde_json::json!({"mcpServers": {"mittagsband": server}}).to_string()
}

/// Mittagsband und die Agenten in einem eigenen Ordner mit Leerzeichen im Namen.
struct Desk {
    root: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let desk = Self { root };
        for folder in ["Mein Programm", "agenten", "home"] {
            fs::create_dir(desk.path(folder)).unwrap();
        }
        let cli = env!("CARGO_BIN_EXE_mittagsband");
        place(Path::new(cli), &desk.program());
        fs::write(desk.server(), "").unwrap();
        for name in ["claude", "codex"] {
            let agent = desk.path("agenten").join(format!("{name}{EXE}"));
            place(&std::env::current_exe().unwrap(), &agent);
        }
        desk
    }

    fn path(&self, name: &str) -> PathBuf {
        // Unter macOS liegt der temporäre Ordner hinter einer Verknüpfung.
        let root = self.root.path();
        if cfg!(windows) {
            root.join(name)
        } else {
            root.canonicalize().unwrap().join(name)
        }
    }

    fn program(&self) -> PathBuf {
        self.path("Mein Programm").join(format!("mittagsband{EXE}"))
    }

    fn server(&self) -> PathBuf {
        self.path("Mein Programm")
            .join(format!("mittagsband-mcp{EXE}"))
    }

    fn run(&self, args: &[&str]) -> Output {
        let home = self.path("home");
        Command::new(self.program())
            .args(args)
            // Echte Agenten sind so weder erreichbar noch mit ihren Einstellungen verbunden.
            .env("PATH", self.path("agenten"))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("CLAUDE_CONFIG_DIR", &home)
            .env("CODEX_HOME", &home)
            .env("TEST_AGENT_HOME", &home)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        let errors = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{args:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn fails(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        String::from_utf8(output.stderr).unwrap()
    }

    fn entry(&self, agent: &str) -> Option<Vec<String>> {
        let text = fs::read_to_string(self.path("home").join(file(agent))).ok()?;
        let stored: Value = serde_json::from_str(&text).unwrap();
        if agent == "codex" {
            return Some(serde_json::from_value(stored).unwrap());
        }
        let server = &stored["mcpServers"]["mittagsband"];
        let args: Vec<String> = serde_json::from_value(server["args"].clone()).unwrap();
        let command = server["command"].as_str().unwrap().to_string();
        Some(std::iter::once(command).chain(args).collect())
    }

    fn enter(&self, agent: &str, entry: &[&str]) {
        let text = if agent == "claude" {
            claude_settings(entry)
        } else {
            serde_json::to_string(entry).unwrap()
        };
        self.set(file(agent), &text);
    }

    fn state(&self, client: &str) -> Value {
        let status: Value = serde_json::from_str(&self.ok(&["mcp", "status", "--json"])).unwrap();
        assert_eq!(status["server"], self.server().to_str().unwrap());
        let clients = status["clients"].as_array().unwrap();
        clients
            .iter()
            .find(|c| c["client"] == client)
            .unwrap()
            .clone()
    }

    /// Alle bisherigen Aufrufe außer Abfragen.
    fn changes(&self, agent: &str) -> Vec<String> {
        let calls = self.path("home").join(format!("{agent}-calls"));
        let calls = fs::read_to_string(calls).unwrap_or_default();
        let changes = calls.lines().filter(|line| !line.starts_with("mcp get"));
        changes.map(Into::into).collect()
    }

    fn set(&self, file: &str, content: &str) {
        fs::write(self.path("home").join(file), content).unwrap();
    }
}

fn place(source: &Path, target: &Path) {
    if fs::hard_link(source, target).is_err() {
        fs::copy(source, target).unwrap();
    }
}

const BOTH: [(&str, &str); 2] = [("claude-code", "claude"), ("codex", "codex")];

fn installs_reports_and_removes() {
    let desk = Desk::new();
    let server = desk.server().to_str().unwrap().to_string();
    let own = desk.path("Meine Planung").to_str().unwrap().to_string();
    for (client, agent) in BOTH {
        assert_eq!(desk.state(client)["state"], "not_installed");
        let out = desk.ok(&["mcp", "install", "--client", client, "--yes"]);
        assert!(out.starts_with("Eingerichtet"), "{out}");
        assert_eq!(desk.entry(agent).unwrap(), std::slice::from_ref(&server));
        assert_eq!(desk.state(client)["state"], "installed");

        // Ein zweites Mal ändert nichts und fragt auch nicht.
        let before = desk.changes(agent);
        desk.ok(&["mcp", "install", "--client", client]);
        assert_eq!(desk.changes(agent), before);

        // Eine andere Planung ist ein anderer Eintrag.
        let args = [
            "--data-dir",
            &own,
            "mcp",
            "install",
            "--client",
            client,
            "--yes",
        ];
        desk.ok(&args);
        assert_eq!(desk.entry(agent).unwrap(), [&server, "--data-dir", &own]);
        let state = desk.state(client);
        assert_eq!(state["state"], "differs");
        assert!(state["text"].as_str().unwrap().contains(&own));
        let same = desk.ok(&["--data-dir", &own, "mcp", "status"]);
        assert!(same.contains(": Eingerichtet"), "{same}");

        let out = desk.ok(&["mcp", "uninstall", "--client", client, "--yes"]);
        assert!(out.starts_with("Entfernt"), "{out}");
        assert_eq!(desk.entry(agent), None);
        let out = desk.ok(&["mcp", "uninstall", "--client", client]);
        assert!(out.contains("Nicht eingerichtet"), "{out}");
    }
    // Die Einrichtung legt weder Planung noch Protokoll an.
    assert!(!desk.path("home").join(".mittagsband").exists());
    assert!(!Path::new(&own).exists());
}

fn shows_everything_and_asks_first() {
    let desk = Desk::new();
    for (client, agent) in BOTH {
        for (args, ok) in [
            (
                &["mcp", "install", "--client", client, "--dry-run"][..],
                true,
            ),
            // Ohne Terminal kann niemand zustimmen.
            (&["mcp", "install", "--client", client], false),
        ] {
            let output = desk.run(args);
            assert_eq!(output.status.success(), ok);
            assert!(output.stdout.is_empty());
            let shown = String::from_utf8(output.stderr).unwrap();
            assert!(shown.contains("muss die Schule vorher klären"), "{shown}");
            assert!(shown.contains("mcp add"), "{shown}");
            assert!(shown.contains(desk.server().to_str().unwrap()), "{shown}");
        }
        assert_eq!(desk.changes(agent), [""; 0]);
    }
}

fn replaces_a_moved_server() {
    let desk = Desk::new();
    let old = desk
        .path("alt")
        .join("mittagsband-mcp")
        .to_str()
        .unwrap()
        .to_string();
    for (client, agent) in BOTH {
        desk.enter(agent, &[&old]);
        let state = desk.state(client);
        assert_eq!(state["state"], "differs");
        assert!(state["text"].as_str().unwrap().contains("fehlt dort"));
        let shown = desk.run(&["mcp", "install", "--client", client, "--dry-run"]);
        let shown = String::from_utf8(shown.stderr).unwrap();
        assert!(
            shown.contains(&old) && shown.contains("Freigaben"),
            "{shown}"
        );
        desk.ok(&["mcp", "install", "--client", client, "--yes"]);
        assert_eq!(
            desk.entry(agent).unwrap(),
            [desk.server().to_str().unwrap()]
        );
    }
    assert_eq!(desk.changes("claude").len(), 2);
    assert_eq!(desk.changes("codex").len(), 1);

    desk.set("disabled", "");
    assert!(
        desk.state("codex")["text"]
            .as_str()
            .unwrap()
            .contains("abgeschaltet")
    );
}

fn keeps_or_replaces_exchange_folders() {
    let desk = Desk::new();
    let server = desk.server().to_str().unwrap().to_string();
    let [a, b] = ["Listen A", "B"].map(|name| desk.path(name).to_str().unwrap().to_string());
    for (client, agent) in BOTH {
        let install = ["mcp", "install", "--client", client, "--yes"];
        let with = |folders: &[&str]| {
            let mut args = install.to_vec();
            args.extend(folders.iter().flat_map(|folder| ["--allow-dir", folder]));
            desk.ok(&args)
        };
        with(&[&a, &b]);
        let both = [&server, "--allow-dir", &a, "--allow-dir", &b];
        assert_eq!(desk.entry(agent).unwrap(), both);
        assert_eq!(desk.state(client)["state"], "installed");
        // Ohne Angabe bleiben die Ordner, auch wenn sich die Planung ändert.
        with(&[]);
        assert_eq!(desk.entry(agent).unwrap(), both);
        let own = desk.path("Planung").to_str().unwrap().to_string();
        let mut other = vec!["--data-dir", &own];
        other.extend(install);
        desk.ok(&other);
        let entry = desk.entry(agent).unwrap();
        assert_eq!(entry[1..3], ["--data-dir", &own]);
        assert_eq!(entry[3..], both[1..]);
        with(&[&b]);
        assert_eq!(desk.entry(agent).unwrap(), [&server, "--allow-dir", &b]);
        let relative = [
            "mcp",
            "install",
            "--client",
            client,
            "--allow-dir",
            "Listen",
        ];
        assert!(desk.fails(&relative).contains("vollständiger Pfad"));
    }
}

fn reports_failures_of_the_agent() {
    let desk = Desk::new();
    let old = ["alt", "--data-dir", "x"];
    for (client, agent) in BOTH {
        let install = ["mcp", "install", "--client", client, "--yes"];
        if agent == "claude" {
            desk.set(file(agent), "beschädigt");
            assert!(desk.fails(&install).contains("lesen"));
            fs::remove_file(desk.path("home").join(file(agent))).unwrap();
        }
    }
    for (client, agent) in BOTH {
        let install = ["mcp", "install", "--client", client, "--yes"];
        let uninstall = ["mcp", "uninstall", "--client", client, "--yes"];
        desk.enter(agent, &old);
        desk.set("fail", "remove");
        assert!(desk.fails(&uninstall).contains("beschädigt"));
        assert_eq!(desk.entry(agent).unwrap(), old);

        // Scheitert das Ersetzen, ist der bisherige Eintrag danach wieder da.
        desk.set("fail", "add");
        let message = desk.fails(&install);
        assert!(message.contains("beschädigt"), "{message}");
        assert_eq!(desk.entry(agent).unwrap(), old);
        let claude = agent == "claude";
        assert_eq!(message.contains("wiederhergestellt"), claude, "{message}");
        if claude {
            desk.set("fail", "add garbled");
            assert!(desk.fails(&install).contains("beschädigt"));
            desk.enter(agent, &old);
            desk.set("fail", "add add-json");
            let message = desk.fails(&install);
            assert!(message.contains("ist entfernt"), "{message}");
            assert_eq!(desk.entry(agent), None);
        }

        fs::remove_file(desk.path("home").join("fail")).unwrap();
        desk.ok(&install);
        assert_eq!(desk.state(client)["state"], "installed");
        // Entfernen geht auch ohne Server, Einrichten nicht.
        fs::remove_file(desk.server()).unwrap();
        desk.ok(&uninstall);
        assert!(desk.fails(&install).contains("Der MCP-Server fehlt"));
        assert!(desk.ok(&["mcp", "status"]).contains("(fehlt)"));
        fs::write(desk.server(), "").unwrap();
    }
    let install = ["mcp", "install", "--client", "codex", "--yes"];
    desk.set("fail", "get");
    let state = desk.state("codex");
    assert_eq!(state["state"], "failed");
    assert!(state["text"].as_str().unwrap().contains("beschädigt"));
    assert!(desk.fails(&install).contains("beschädigt"));
    assert_eq!(
        desk.changes("codex").last().unwrap(),
        "mcp remove mittagsband"
    );
}
fn rejects_wrong_arguments() {
    let desk = Desk::new();
    for args in [
        &["mcp"][..],
        &["mcp", "update"],
        &["mcp", "install"],
        &["mcp", "install", "--client", "claude-desktop"],
        &["mcp", "install", "--client", "codex", "extra"],
        &["mcp", "uninstall", "--client", "codex", "--allow-dir", "/x"],
        &["mcp", "status", "--client", "codex"],
        &["--db", "x.sqlite", "mcp", "status"],
    ] {
        desk.fails(args);
    }
    assert!(desk.ok(&["mcp", "--help"]).contains("mcp install"));
}

/// npm legt unter Windows Startskripte mit der Endung `.cmd` an.
#[cfg(windows)]
fn works_with_npm_launchers() {
    let desk = Desk::new();
    let (agents, real) = (desk.path("agenten"), desk.path("echt"));
    fs::create_dir(&real).unwrap();
    for (client, agent) in BOTH {
        let file = format!("{agent}.exe");
        fs::rename(agents.join(&file), real.join(&file)).unwrap();
        fs::write(agents.join(agent), "#!/bin/sh\n").unwrap();
        let launcher = format!("@\"%~dp0..\\echt\\{file}\" %*\r\n");
        fs::write(agents.join(format!("{agent}.cmd")), launcher).unwrap();
        desk.ok(&["mcp", "install", "--client", client, "--yes"]);
        assert_eq!(
            desk.entry(agent).unwrap(),
            [desk.server().to_str().unwrap()]
        );
        assert_eq!(desk.state(client)["state"], "installed");
    }
}
