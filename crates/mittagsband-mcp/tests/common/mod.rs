//! Ein einfacher Client, der jede Zeile auf `stdout` streng als JSON-RPC-Nachricht prüft.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(30);

pub struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: Option<JoinHandle<String>>,
    /// Angaben, die `2026-07-28` in jeder Anfrage verlangt.
    meta: Option<Value>,
    next: i64,
}

impl Client {
    /// Startet den Server und baut die Verbindung nach der angegebenen Fassung auf.
    pub fn connect(program: &mut Command, directory: &Path, version: &str) -> (Self, Value) {
        let mut child = program
            .arg("--data-dir")
            .arg(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, lines) = mpsc::channel();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        thread::spawn(move || {
            for line in stdout.lines() {
                // Auch ungültiges UTF-8 fällt so als Fehler im Test auf.
                let _ = sender.send(line.unwrap_or_else(|e| e.to_string()));
            }
        });
        let mut stderr = child.stderr.take().unwrap();
        let stderr = thread::spawn(move || {
            let mut text = vec![];
            stderr.read_to_end(&mut text).unwrap();
            String::from_utf8_lossy(&text).into_owned()
        });
        let mut client = Self {
            stdin: child.stdin.take(),
            child,
            lines,
            stderr: Some(stderr),
            meta: None,
            next: 0,
        };
        let program = json!({"name": "test", "version": "1"});
        let info = if version == "2026-07-28" {
            client.meta = Some(json!({
                "io.modelcontextprotocol/protocolVersion": version,
                "io.modelcontextprotocol/clientInfo": program,
                "io.modelcontextprotocol/clientCapabilities": {},
            }));
            client.request("server/discover", json!({}))
        } else {
            let capabilities =
                json!({"protocolVersion": version, "capabilities": {}, "clientInfo": program});
            let info = client.request("initialize", capabilities);
            client.send(
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
            );
            info
        };
        (client, info["result"].clone())
    }

    pub fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
    }

    /// Schickt eine Anfrage ab, ohne auf die Antwort zu warten; liefert ihre Nummer.
    pub fn start(&mut self, method: &str, mut params: Value) -> i64 {
        self.next += 1;
        if let Some(meta) = &self.meta {
            params["_meta"] = meta.clone();
        }
        let message =
            json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        self.send(&message.to_string());
        self.next
    }

    pub fn receive(&self) -> Value {
        let line = self.lines.recv_timeout(PATIENCE).expect("Antwort fehlt");
        let message: Value =
            serde_json::from_str(&line).unwrap_or_else(|_| panic!("Kein JSON auf stdout: {line}"));
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
        message
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.start(method, params);
        let answer = self.receive();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    /// Ergebnis eines Werkzeugs als Text und ob es ein Fehler ist.
    pub fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let answer = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("Ergebnis fehlt: {answer}"));
        (text.into(), result["isError"] == true)
    }

    /// Schließt die Standardeingabe. Der Server muss sich von selbst und ohne weitere Ausgabe
    /// beenden. Liefert `stderr`.
    pub fn finish(mut self) -> String {
        self.wait();
        assert_eq!(
            self.lines.recv(),
            Err(mpsc::RecvError),
            "Unerwartete Ausgabe"
        );
        self.stderr.take().unwrap().join().unwrap()
    }

    /// Wie `finish`, während noch ein Aufruf läuft; dessen Antwort darf noch eintreffen.
    #[allow(dead_code, reason = "nicht jede Testdatei braucht es")]
    pub fn abandon(mut self) {
        self.wait();
    }

    fn wait(&mut self) {
        drop(self.stdin.take());
        let end = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < end, "Der Server endet nicht.");
            thread::sleep(Duration::from_millis(10));
        };
        assert!(status.success(), "{status}");
    }
}

impl Drop for Client {
    /// Nach einem Fehlschlag bleibt kein Server zurück.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
