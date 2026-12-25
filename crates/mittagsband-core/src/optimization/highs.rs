use super::*;
use std::time::Duration;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};
/// Fixed, so that repeated runs find the same allocation.
pub(super) const RANDOM_SEED: i32 = 20261006;
/// Executes an explicitly supplied or already verified executable. Never downloads.
#[derive(Clone, Debug)]
pub struct Highs {
    pub path: PathBuf,
}
fn private_write(path: &Path, data: &[u8]) -> AnyResult<()> {
    use std::fs::OpenOptions;
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(data)?;
    Ok(())
}
pub fn validate_request(r: &Request) -> AnyResult<()> {
    if r.goal >= 3
        || r.model.variables < 1
        || r.model.variables > 2_000_000
        || !r.seconds.is_finite()
        || r.seconds <= 0.0
    {
        bail!("ungültiger Solverauftrag")
    }
    for goal in &r.model.goals {
        if goal.len() != r.model.variables {
            bail!("unvollständige Solverkoeffizienten")
        }
        let mut sum = 0u64;
        for &c in goal {
            if c.unsigned_abs() >= 1_000_000_000_000_000 {
                bail!("Solverkoeffizient außerhalb des sicheren Bereichs")
            }
            sum += c.unsigned_abs();
            if sum > (1 << 53) - 1 {
                bail!("Solverkoeffizientensumme außerhalb des sicheren Bereichs")
            }
        }
    }
    // Last row that used the variable; the LP format adds up repeated terms, the C interface rejects them.
    let mut last_row = vec![usize::MAX; r.model.variables];
    for (i, row) in r.model.rows.iter().chain(&r.frozen).enumerate() {
        if row.operator != "=" && row.operator != "<=" {
            bail!("unbekannter Solververgleich")
        }
        if row.bound.unsigned_abs() > (1 << 53) - 1 {
            bail!("Solvergrenze außerhalb des sicheren Bereichs")
        }
        let mut sum = 0u64;
        for t in &row.terms {
            if t.variable >= r.model.variables
                || t.coefficient.unsigned_abs() >= 1_000_000_000_000_000
            {
                bail!("ungültiger Solverterm")
            }
            if std::mem::replace(&mut last_row[t.variable], i) == i {
                bail!("doppelter Solverterm")
            }
            sum += t.coefficient.unsigned_abs();
            if sum > (1 << 53) - 1 {
                bail!("Solverzeile außerhalb des sicheren Bereichs")
            }
        }
    }
    verify_rows(&r.model, &r.frozen, &r.start)
}
pub fn write_lp(path: &Path, r: &Request) -> AnyResult<()> {
    use std::fmt::Write as _;
    let mut s = "Minimize\n obj:".to_string();
    let terms = objective_terms(&r.model.goals[r.goal]);
    if terms.is_empty() {
        s.push_str(" +0 x1")
    }
    for t in terms {
        write!(s, " {:+} x{}", t.coefficient, t.variable + 1)?
    }
    s.push_str("\nSubject To\n");
    for (i, row) in r.model.rows.iter().chain(&r.frozen).enumerate() {
        write!(s, " r{}:", i)?;
        for t in &row.terms {
            write!(s, " {:+} x{}", t.coefficient, t.variable + 1)?
        }
        writeln!(s, " {} {}", row.operator, row.bound)?
    }
    s.push_str("Binary\n");
    for i in 0..r.model.variables {
        writeln!(s, " x{}", i + 1)?
    }
    s.push_str("End\n");
    private_write(path, s.as_bytes())
}
pub fn write_start(path: &Path, r: &Request) -> AnyResult<()> {
    use std::fmt::Write as _;
    verify_rows(&r.model, &r.frozen, &r.start).context("ungültige vollständige Startlösung")?;
    let mut s = format!(
        "Model status\nNot Set\n\n# Primal solution values\nFeasible\nObjective {}\n# Columns {}\n",
        cost(&objective_terms(&r.model.goals[r.goal]), &r.start),
        r.model.variables
    );
    for (i, v) in r.start.iter().enumerate() {
        writeln!(s, "x{} {}", i + 1, u8::from(*v))?
    }
    writeln!(s, "# Rows {}", r.model.rows.len() + r.frozen.len())?;
    for (i, row) in r.model.rows.iter().chain(&r.frozen).enumerate() {
        writeln!(s, "r{} {}", i, cost(&row.terms, &r.start))?
    }
    s.push_str("\n# Dual solution values\nNone\n");
    private_write(path, s.as_bytes())
}
/// Value of a binary variable; the solver may miss it by its tolerance.
pub(super) fn binary(v: f64) -> AnyResult<bool> {
    if !v.is_finite() || (v - v.round()).abs() > 1e-7 || !(-1e-7..=1.0 + 1e-7).contains(&v) {
        bail!("nichtbinärer Wert in Solverlösung")
    }
    Ok(v.round() == 1.0)
}
/// Time limit for the solver, leaving a little of the budget for evaluating its result.
pub(super) fn solver_seconds(ctx: &Context, r: &Request) -> AnyResult<f64> {
    let mut seconds = r.seconds;
    if let Some(d) = ctx.remaining() {
        let remain = d.as_secs_f64();
        seconds = seconds.min(remain - (0.2f64).min(remain * 0.05))
    }
    if seconds <= 0.0 {
        return Err(crate::context::DeadlineExceeded.into());
    }
    Ok(seconds)
}
pub fn parse_solution(data: &[u8], variables: usize) -> AnyResult<Solution> {
    if variables > 2_000_000 {
        bail!("ungültige Anzahl von Solvervariablen")
    }
    let text = std::str::from_utf8(data).context("ungültige Solverlösung")?;
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    let mut s = Solution::default();
    let mut seen = vec![false; variables];
    let mut columns_found = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line == "Model status" && i + 1 < lines.len() {
            s.status = lines[i + 1].into()
        }
        if line == "# Primal solution values" && i + 1 < lines.len() {
            s.feasible = lines[i + 1] == "Feasible"
        }
        if let Some(count) = line.strip_prefix("# Columns ")
            && s.feasible
        {
            let count: usize = count
                .parse()
                .context("ungültige Spaltenliste in der Solverlösung")?;
            if count != variables || columns_found {
                bail!("ungültige oder doppelte Spaltenliste in der Solverlösung")
            }
            columns_found = true;
            s.values = vec![false; variables];
            for _ in 0..count {
                i += 1;
                if i >= lines.len() {
                    bail!("abgeschnittene Solverlösung")
                }
                let f: Vec<_> = lines[i].split_whitespace().collect();
                if f.len() != 2 || !f[0].starts_with('x') {
                    bail!("ungültige Solvervariable")
                }
                let id: usize = f[0][1..].parse().context("ungültige Solvervariable")?;
                if id == 0 || id > variables || seen[id - 1] {
                    bail!("unbekannte oder doppelte Solvervariable")
                }
                let v: f64 = f[1].parse().context("nichtbinärer Wert in Solverlösung")?;
                let v = binary(v)?;
                seen[id - 1] = true;
                s.values[id - 1] = v
            }
        }
        i += 1
    }
    if s.status.is_empty() || (s.feasible && !columns_found) {
        bail!("Solverstatus oder Lösungswerte fehlen")
    }
    Ok(s)
}
fn append_log(log: &mut Vec<u8>, bytes: &[u8]) {
    log.extend_from_slice(bytes);
    if log.len() > 65536 {
        log.drain(..log.len() - 65536);
    }
}
#[cfg(unix)]
fn prepare_pipe(pipe: &impl std::os::fd::AsRawFd) -> AnyResult<()> {
    let fd = pipe.as_raw_fd();
    // The pipe is owned by ChildStdout/ChildStderr throughout both calls.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}
#[cfg(windows)]
fn prepare_pipe(_: &impl std::os::windows::io::AsRawHandle) -> AnyResult<()> {
    Ok(())
}
#[cfg(unix)]
fn drain_pipe(pipe: &mut (impl Read + std::os::fd::AsRawFd), log: &mut Vec<u8>) -> AnyResult<bool> {
    let mut buffer = [0u8; 8192];
    for _ in 0..8 {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(n) => append_log(log, &buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(false)
}
#[cfg(windows)]
fn drain_pipe(
    pipe: &mut (impl Read + std::os::windows::io::AsRawHandle),
    log: &mut Vec<u8>,
) -> AnyResult<bool> {
    use windows_sys::Win32::{
        Foundation::{ERROR_BROKEN_PIPE, ERROR_NO_DATA},
        System::Pipes::PeekNamedPipe,
    };
    let mut buffer = [0u8; 8192];
    for _ in 0..8 {
        let mut available = 0;
        // Peek does not consume or wait for bytes; a subsequent read is bounded by availability.
        let ok = unsafe {
            PeekNamedPipe(
                pipe.as_raw_handle(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            if matches!(error.raw_os_error(),Some(e) if e==ERROR_BROKEN_PIPE as i32||e==ERROR_NO_DATA as i32)
            {
                return Ok(true);
            }
            return Err(error.into());
        }
        if available == 0 {
            return Ok(false);
        }
        let n = pipe.read(&mut buffer[..(available as usize).min(8192)])?;
        if n == 0 {
            return Ok(true);
        }
        append_log(log, &buffer[..n]);
    }
    Ok(false)
}
struct ProcessGuard {
    child: std::process::Child,
    terminated: bool,
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
}
impl ProcessGuard {
    fn new(mut child: std::process::Child) -> AnyResult<Self> {
        #[cfg(windows)]
        {
            use std::{mem, os::windows::io::AsRawHandle, ptr};
            use windows_sys::Win32::{Foundation::CloseHandle, System::JobObjects::*};
            unsafe {
                let job = CreateJobObjectW(ptr::null(), ptr::null());
                if job.is_null() {
                    let e = std::io::Error::last_os_error();
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e.into());
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    mem::size_of_val(&info) as u32,
                ) == 0
                    || AssignProcessToJobObject(job, child.as_raw_handle()) == 0
                {
                    let e = std::io::Error::last_os_error();
                    CloseHandle(job);
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e.into());
                }
                Ok(Self {
                    child,
                    job,
                    terminated: false,
                })
            }
        }
        #[cfg(not(windows))]
        {
            let _ = &mut child;
            Ok(Self {
                child,
                terminated: false,
            })
        }
    }
    fn terminate(&mut self) {
        if self.terminated {
            return;
        }
        self.terminated = true;
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job, 1);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Drop for ProcessGuard {
    fn drop(&mut self) {
        self.terminate();
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.job);
        }
    }
}
/// The solver program could not be started at all; attached as context to the system error.
#[derive(Debug)]
pub struct CannotStart;
impl std::fmt::Display for CannotStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HiGHS lässt sich nicht starten")
    }
}
impl std::error::Error for CannotStart {}
impl Backend for Highs {
    fn solve(&self, ctx: &Context, r: &Request) -> AnyResult<Solution> {
        ctx.check()?;
        validate_request(r)?;
        if self.path.as_os_str().is_empty() {
            bail!("ungültiger HiGHS-Pfad")
        }
        let path = fs::canonicalize(&self.path)
            .with_context(|| self.path.display().to_string())
            .context("ungültiger HiGHS-Pfad")
            .context(CannotStart)?;
        let dir = tempfile::Builder::new()
            .prefix("mittagsband-opt-")
            .tempdir()?;
        write_lp(&dir.path().join("model.lp"), r)?;
        write_start(&dir.path().join("start.sol"), r)?;
        private_write(
            &dir.path().join("options.txt"),
            format!("threads = 1\nparallel = off\nrandom_seed = {RANDOM_SEED}\nwrite_solution_to_file = true\nwrite_solution_style = 0\nmip_rel_gap = 0\nmip_abs_gap = 0\nmip_feasibility_tolerance = 1e-9\nprimal_feasibility_tolerance = 1e-9\nsmall_matrix_value = 1e-12\n").as_bytes(),
        )?;
        let seconds = solver_seconds(ctx, r)?;
        let mut cmd = Command::new(path);
        cmd.args([
            "model.lp",
            "--options_file",
            "options.txt",
            "--read_solution_file",
            "start.sol",
            "--solution_file",
            "result.sol",
            "--time_limit",
            &format!("{seconds:.17}"),
        ])
        .current_dir(dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000 | 0x00000200);
        }
        let child = cmd.spawn().context(CannotStart)?;
        let mut process = ProcessGuard::new(child)?;
        let mut out_pipe = process.child.stdout.take().unwrap();
        let mut err_pipe = process.child.stderr.take().unwrap();
        prepare_pipe(&out_pipe)?;
        prepare_pipe(&err_pipe)?;
        let mut log = Vec::new();
        let status = loop {
            ctx.check()?;
            drain_pipe(&mut out_pipe, &mut log)?;
            drain_pipe(&mut err_pipe, &mut log)?;
            if let Some(status) = process.child.try_wait()? {
                break status;
            }
            thread::sleep(Duration::from_millis(10));
        };
        // The executable may have left children holding its pipes. Terminate the
        // complete group before draining, and never wait indefinitely for EOF.
        process.terminate();
        let drain_deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            ctx.check()?;
            let out_done = drain_pipe(&mut out_pipe, &mut log)?;
            let err_done = drain_pipe(&mut err_pipe, &mut log)?;
            if (out_done && err_done) || std::time::Instant::now() >= drain_deadline {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        ctx.check()?;
        if !status.success() {
            bail!(
                "HiGHS-Aufruf fehlgeschlagen: {}; {}",
                status,
                String::from_utf8_lossy(&log)
            )
        }
        let f = fs::File::open(dir.path().join("result.sol")).context("HiGHS-Lösung lesen")?;
        let mut data = Vec::new();
        f.take((64 << 20) + 1).read_to_end(&mut data)?;
        if data.len() > 64 << 20 {
            bail!("HiGHS-Lösung überschreitet die Größenbegrenzung")
        }
        parse_solution(&data, r.model.variables)
    }
}
