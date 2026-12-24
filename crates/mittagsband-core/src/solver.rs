//! Explicitly authorized HiGHS installation, verified offline cache and archive handling.
use crate::context::Context;
use anyhow::{Context as _, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
pub const VERSION: &str = "1.15.1";
#[derive(Debug)]
pub struct ConsentRequired;
impl std::fmt::Display for ConsentRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HiGHS-Download erfordert ausdrückliche Zustimmung")
    }
}
impl std::error::Error for ConsentRequired {}
/// Why an installation is missing or unusable; attached as context to the original error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallError {
    /// No connection, or the server refused the file.
    Download,
    /// Received data differs from the published release.
    Checksum,
    /// The installed program no longer matches its checksum.
    Damaged,
    Storage,
}
impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Download => {
                "HiGHS konnte nicht heruntergeladen werden. Bitte die Internetverbindung prüfen; in verwalteten Netzen kann der Download gesperrt sein."
            }
            Self::Checksum => {
                "Die heruntergeladene Datei stimmt nicht mit der offiziellen HiGHS-Version überein und wurde verworfen."
            }
            Self::Damaged => "Die vorhandene HiGHS-Installation ist beschädigt.",
            Self::Storage => {
                "HiGHS konnte nicht gespeichert werden. Bitte freien Speicherplatz, Schreibrechte und Virenschutz prüfen."
            }
        })
    }
}
impl std::error::Error for InstallError {}
#[derive(Clone, Debug)]
pub struct Manifest {
    pub archive: String,
    pub archive_sha256: String,
    pub executable_sha256: String,
}
pub fn manifest(platform: &str) -> Result<Manifest> {
    let (a, b, c) = match platform {
        "linux-amd64" => (
            "highs-1.15.1-x86_64-linux-gnu-static-mit.tar.gz",
            "5b05b157e512390b6bcc14517f2c68736b89aae286ab89fd0666c3c80a1569bc",
            "118b77ee1728a85adfaf857f61c8dcc04855879d58019a08f823f171816d689c",
        ),
        "windows-amd64" => (
            "highs-1.15.1-x86_64-windows-static-mit.zip",
            "b6cb06d5488cd5f3fd241873ee01378aed4a58195d31488e118b5e960d2808d7",
            "79d5b0825d79bd58a51ebb996579b9a9108857286c4aa2c9c112efacc71809aa",
        ),
        "darwin-arm64" => (
            "highs-1.15.1-arm-apple-static-mit.tar.gz",
            "eb3ce11352ad977bb59d970ee81e864de525c827ea2511b2295bd8074af056b7",
            "d412a14d71b59c3ef3fef614e8089000963b8b637920c49b40018b85c645b8a2",
        ),
        _ => bail!("nicht unterstützte Solverplattform {}", platform),
    };
    Ok(Manifest {
        archive: a.into(),
        archive_sha256: b.into(),
        executable_sha256: c.into(),
    })
}
pub fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        a => a,
    };
    format!("{os}-{arch}")
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
#[derive(Clone)]
pub struct Provider {
    pub data_dir: PathBuf,
    pub platform: String,
    pub client: reqwest::Client,
}
impl Provider {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            platform: platform(),
            client: reqwest::Client::builder()
                // Nur Stillstand begrenzen: Langsame Leitungen dürfen länger brauchen.
                .connect_timeout(Duration::from_secs(20))
                .read_timeout(Duration::from_secs(30))
                .build()
                .expect("HTTP-Client"),
        }
    }
    pub fn directory(&self) -> PathBuf {
        self.data_dir
            .join("solvers")
            .join("highs")
            .join(VERSION)
            .join(&self.platform)
    }
    pub fn filename(&self) -> &str {
        if self.platform.starts_with("windows-") {
            "highs.exe"
        } else {
            "highs"
        }
    }
    pub fn installed(&self) -> Result<Option<PathBuf>> {
        let m = manifest(&self.platform)?;
        self.installed_manifest(&m)
    }
    fn installed_manifest(&self, m: &Manifest) -> Result<Option<PathBuf>> {
        let path = self.directory().join(self.filename());
        let data = match fs::read(&path) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(anyhow::Error::new(e)
                    .context(format!("HiGHS-Cache lesen: {}", path.display()))
                    .context(InstallError::Damaged));
            }
        };
        if hash(&data) != m.executable_sha256 {
            return Err(anyhow!("beschädigter HiGHS-Cache: Prüfsumme stimmt nicht")
                .context(InstallError::Damaged));
        }
        Ok(Some(path))
    }
    fn get(&self, ctx: &Context, url: &str) -> Result<Vec<u8>> {
        ctx.check()?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let result = runtime.block_on(async {
            let request = async {
                let mut response = self.client.get(url).send().await?;
                if response.status() != reqwest::StatusCode::OK {
                    bail!("Download fehlgeschlagen: {}", response.status())
                }
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await? {
                    if bytes.len().saturating_add(chunk.len()) > 128 << 20 {
                        bail!("Download überschreitet die maximale Archivgröße")
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(bytes)
            };
            tokio::pin!(request);
            loop {
                ctx.check()?;
                tokio::select! {
                    result = &mut request => {ctx.check()?;return result},
                    _ = tokio::time::sleep(Duration::from_millis(10)) => {}
                }
            }
        });
        // Eine hängende Namensauflösung darf den Abbruch nicht aufhalten.
        runtime.shutdown_background();
        result
    }

    pub fn install(&self, ctx: &Context, consent: bool) -> Result<PathBuf> {
        if let Ok(Some(path)) = self.installed() {
            return Ok(path);
        }
        if !consent {
            return Err(ConsentRequired.into());
        }
        let m = manifest(&self.platform)?;
        self.install_using(ctx, consent, &m, |ctx, url| {
            let result = self.get(ctx, url);
            // Abbruch und Zeitlimit sind keine Downloadfehler.
            ctx.check()?;
            result.context(InstallError::Download)
        })
    }
    fn install_using(
        &self,
        ctx: &Context,
        consent: bool,
        m: &Manifest,
        mut get: impl FnMut(&Context, &str) -> Result<Vec<u8>>,
    ) -> Result<PathBuf> {
        if let Ok(Some(path)) = self.installed_manifest(m) {
            return Ok(path);
        }
        if !consent {
            return Err(ConsentRequired.into());
        }
        ctx.check()?;
        let archive = get(
            ctx,
            &format!(
                "https://github.com/ERGO-Code/HiGHS/releases/download/v{VERSION}/{}",
                m.archive
            ),
        )?;
        if hash(&archive) != m.archive_sha256 {
            return Err(
                anyhow!("HiGHS-Archivprüfsumme stimmt nicht; Installation abgebrochen")
                    .context(InstallError::Checksum),
            );
        }
        let (program, mut notices) = unpack(&archive, &m.archive, self.filename())?;
        if hash(&program) != m.executable_sha256 {
            return Err(
                anyhow!("HiGHS-Programmprüfsumme stimmt nicht").context(InstallError::Checksum)
            );
        }
        for url in [
            format!(
                "https://raw.githubusercontent.com/ERGO-Code/HiGHS/v{VERSION}/THIRD_PARTY_NOTICES.md"
            ),
            "https://raw.githubusercontent.com/CLIUtils/CLI11/v2.5.0/LICENSE".into(),
        ] {
            let data = get(ctx, &url)?;
            notices.extend_from_slice(format!("\n{url}\n").as_bytes());
            notices.extend(data)
        }
        ctx.check()?;
        self.store(ctx, m, &program, &notices)
            .context(InstallError::Storage)
    }
    fn store(
        &self,
        ctx: &Context,
        m: &Manifest,
        program: &[u8],
        notices: &[u8],
    ) -> Result<PathBuf> {
        let destination = self.directory();
        let parent = destination.parent().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        #[cfg(not(unix))]
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        }
        let stage = tempfile::Builder::new()
            .prefix(".install-")
            .tempdir_in(parent)?;
        for (name, data, executable) in [
            (self.filename(), program, true),
            ("LICENSES.txt", notices, false),
        ] {
            write_private(&stage.path().join(name), data, executable)?
        }
        ctx.check()?;
        // Ein anderer Prozess kann inzwischen fertig sein; Geprüftes nicht ersetzen.
        if let Ok(Some(path)) = self.installed_manifest(m) {
            return Ok(path);
        }
        publish_installation(stage.path(), &destination, |from, to| fs::rename(from, to))?;
        self.installed_manifest(m)?
            .context("Solverinstallation fehlt nach Übernahme")
    }
}
fn publish_installation(
    stage: &Path,
    destination: &Path,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<()> {
    let parent = destination
        .parent()
        .context("Solververzeichnis ohne Elternverzeichnis")?;
    let previous = tempfile::Builder::new()
        .prefix(".previous-")
        .tempdir_in(parent)?;
    let backup = previous.path().join("installation");
    let had_previous = destination.exists();
    if had_previous {
        rename(destination, &backup)?
    }
    if let Err(install_error) = rename(stage, destination) {
        if had_previous && let Err(rollback_error) = rename(&backup, destination) {
            let retained = previous.keep();
            bail!(
                "Solverinstallation fehlgeschlagen: {install_error}; Wiederherstellung fehlgeschlagen: {rollback_error}; bisherige Installation erhalten unter {}",
                retained.join("installation").display()
            )
        }
        return Err(install_error.into());
    }
    Ok(())
}

fn write_private(path: &Path, b: &[u8], executable: bool) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if executable { 0o700 } else { 0o600 });
    }
    #[cfg(not(unix))]
    let _ = executable;
    options.open(path)?.write_all(b)?;
    Ok(())
}
/// Reads only regular files into memory; archive paths are never written to disk.
pub fn unpack(data: &[u8], archive_name: &str, program_name: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut files = BTreeMap::new();
    let keep = |name: &str| {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        base == program_name
            || base.to_lowercase().starts_with("license")
            || base.to_lowercase().starts_with("copying")
    };
    let mut add = |name: String, reader: &mut dyn Read| -> Result<()> {
        let mut b = Vec::new();
        reader.take((64 << 20) + 1).read_to_end(&mut b)?;
        if b.len() > 64 << 20 {
            bail!("ungültiger Archiveintrag")
        }
        if files.insert(name, b).is_some() {
            bail!("doppelter Archiveintrag")
        }
        Ok(())
    };
    if archive_name.ends_with(".zip") {
        let mut z = zip::ZipArchive::new(Cursor::new(data))?;
        for i in 0..z.len() {
            let mut f = z.by_index(i)?;
            let name = f.name()?.into_owned();
            if f.is_dir() || !keep(&name) || f.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000)
            {
                continue;
            }
            add(name, &mut f)?
        }
    } else {
        let g = flate2::read::GzDecoder::new(data);
        let mut t = tar::Archive::new(g);
        for e in t.entries()? {
            let mut e = e?;
            let name = e.path()?.to_string_lossy().into_owned();
            if !e.header().entry_type().is_file() || !keep(&name) {
                continue;
            }
            add(name, &mut e)?
        }
    }
    let mut program = None;
    let mut notices = Vec::new();
    for (name, b) in files {
        if name.rsplit(['/', '\\']).next() == Some(program_name) {
            if program.is_some() {
                bail!("mehrere Solverprogramme im Archiv")
            }
            program = Some(b)
        } else {
            notices.extend_from_slice(format!("{name}\n").as_bytes());
            notices.extend(b)
        }
    }
    Ok((program.context("Solverprogramm fehlt im Archiv")?, notices))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn archive(program: &[u8]) -> Vec<u8> {
        let g = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut t = tar::Builder::new(g);
        for (name, data) in [
            ("bin/highs", program),
            ("share/LICENSE.txt", b"synthetic license".as_slice()),
        ] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            t.append_data(&mut h, name, data).unwrap()
        }
        t.into_inner().unwrap().finish().unwrap()
    }
    #[test]
    fn approved_install_offline_reuse_and_bad_checksum_preservation() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Provider::new(dir.path().into());
        p.platform = "linux-amd64".into();
        let program = b"synthetic nonexecuted test program";
        let data = archive(program);
        let m = Manifest {
            archive: "test.tar.gz".into(),
            archive_sha256: hash(&data),
            executable_sha256: hash(program),
        };
        let ctx = Context::background();
        let mut calls = 0;
        let path = p
            .install_using(&ctx, true, &m, |_, _| {
                calls += 1;
                Ok(if calls == 1 {
                    data.clone()
                } else {
                    b"synthetic notice".to_vec()
                })
            })
            .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(fs::read(&path).unwrap(), program);
        let mut files: Vec<_> = fs::read_dir(p.directory())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        assert_eq!(files, ["LICENSES.txt", p.filename()]);
        assert_eq!(
            p.install_using(&ctx, false, &m, |_, _| panic!("network on offline reuse"))
                .unwrap(),
            path
        );
        fs::write(&path, b"corrupt").unwrap();
        let damaged = p.installed_manifest(&m).unwrap_err();
        assert_eq!(damaged.downcast_ref(), Some(&InstallError::Damaged));
        let err = p
            .install_using(&ctx, false, &m, |_, _| panic!("network without consent"))
            .unwrap_err();
        assert!(err.is::<ConsentRequired>());
        let err = p
            .install_using(&ctx, true, &m, |_, _| Ok(b"wrong archive".to_vec()))
            .unwrap_err();
        assert_eq!(err.downcast_ref(), Some(&InstallError::Checksum));
        assert_eq!(fs::read(&path).unwrap(), b"corrupt");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o700
            )
        }
    }
    #[test]
    fn no_network_without_consent() {
        let dir = tempfile::tempdir().unwrap();
        let p = Provider::new(dir.path().into());
        assert!(
            p.install(&Context::background(), false)
                .unwrap_err()
                .is::<ConsentRequired>()
        );
        assert!(!p.directory().exists())
    }
    #[test]
    fn cancellation_and_transport_errors_propagate() {
        let dir = tempfile::tempdir().unwrap();
        let p = Provider::new(dir.path().into());
        let ctx = Context::background();
        ctx.cancel();
        assert!(
            p.get(&ctx, "https://solver.invalid/test")
                .unwrap_err()
                .is::<crate::context::Cancelled>()
        );
        let m = manifest(&p.platform).unwrap();
        let err = p
            .install_using(&Context::background(), true, &m, |_, _| {
                anyhow::bail!("synthetic transport failure")
            })
            .unwrap_err();
        assert!(err.to_string().contains("synthetic transport failure"))
    }
}
#[cfg(test)]
mod download_tests {
    use super::*;
    use std::{net::TcpListener, thread, time::Instant};
    fn server(response: &'static [u8], delay: Duration) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/archive", listener.local_addr().unwrap());
        let worker = thread::spawn(move || {
            let (mut connection, _) = listener.accept().unwrap();
            connection
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut request = [0u8; 4096];
            let _ = connection.read(&mut request);
            thread::sleep(delay);
            let _ = connection.write_all(response);
        });
        (url, worker)
    }
    #[test]
    fn download_http_errors_and_cancel_during_response() {
        let dir = tempfile::tempdir().unwrap();
        let p = Provider::new(dir.path().into());
        let (url, worker) = server(
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            Duration::ZERO,
        );
        assert!(
            p.get(&Context::background(), &url)
                .unwrap_err()
                .to_string()
                .contains("503")
        );
        worker.join().unwrap();
        let (url, worker) = server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            Duration::from_millis(400),
        );
        let ctx = Context::background();
        let cancel = ctx.clone();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            cancel.cancel()
        });
        let start = Instant::now();
        assert!(
            p.get(&ctx, &url)
                .unwrap_err()
                .is::<crate::context::Cancelled>()
        );
        assert!(start.elapsed() < Duration::from_millis(300));
        canceller.join().unwrap();
        worker.join().unwrap();
    }
    struct SlowResolver;
    impl reqwest::dns::Resolve for SlowResolver {
        fn resolve(&self, _: reqwest::dns::Name) -> reqwest::dns::Resolving {
            Box::pin(async {
                tokio::task::spawn_blocking(|| thread::sleep(Duration::from_secs(2))).await?;
                Err("synthetic resolver failure".into())
            })
        }
    }
    #[test]
    fn blocked_name_resolution_does_not_delay_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Provider::new(dir.path().into());
        p.client = reqwest::Client::builder()
            .no_proxy()
            .dns_resolver(std::sync::Arc::new(SlowResolver))
            .build()
            .unwrap();
        let ctx = Context::background();
        let cancel = ctx.clone();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            cancel.cancel()
        });
        let start = Instant::now();
        assert!(
            p.get(&ctx, "http://solver.invalid/archive")
                .unwrap_err()
                .is::<crate::context::Cancelled>()
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        canceller.join().unwrap();
    }
    #[test]
    fn download_deadline_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let p = Provider::new(dir.path().into());
        let (url, worker) = server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            Duration::from_millis(200),
        );
        let ctx = Context::background().with_timeout(Duration::from_millis(50));
        assert!(
            p.get(&ctx, &url)
                .unwrap_err()
                .is::<crate::context::DeadlineExceeded>()
        );
        worker.join().unwrap();
    }
}
#[cfg(test)]
mod publish_tests {
    use super::*;
    #[test]
    fn failed_publication_and_failed_rollback_preserve_original_backup() {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("stage");
        let dest = dir.path().join("platform");
        fs::create_dir(&stage).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("highs"), b"previous verified installation").unwrap();
        let mut calls = 0;
        let error = publish_installation(&stage, &dest, |from, to| {
            calls += 1;
            if calls == 1 {
                fs::rename(from, to)
            } else {
                Err(std::io::Error::other("synthetic rename failure"))
            }
        })
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("bisherige Installation erhalten unter")
        );
        let backup = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".previous-")
            })
            .unwrap();
        assert_eq!(
            fs::read(backup.join("installation/highs")).unwrap(),
            b"previous verified installation"
        );
        assert!(stage.exists())
    }
    #[test]
    fn failed_publication_rolls_original_back() {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("stage");
        let dest = dir.path().join("platform");
        fs::create_dir(&stage).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("highs"), b"original").unwrap();
        let mut calls = 0;
        assert!(
            publish_installation(&stage, &dest, |from, to| {
                calls += 1;
                if calls == 2 {
                    Err(std::io::Error::other("synthetic publication failure"))
                } else {
                    fs::rename(from, to)
                }
            })
            .is_err()
        );
        assert_eq!(fs::read(dest.join("highs")).unwrap(), b"original")
    }
}
