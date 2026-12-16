//! Spawn `phantom-fractal --json` once and parse its stdout (G0c, G3c).
//!
//! The path from [`super::discover`] is stat-ed again immediately before the
//! spawn: absolute, a file, named `phantom-fractal`, executable. A failed
//! re-check spawns nothing. There is one spawn per call; `meta.next` is not
//! followed and no Phantom database is read.
//!
//! The child is bounded: it sees only an allowlisted environment, its output is
//! read up to a byte cap, and it is killed if it outlives [`TIMEOUT`]. A slow or
//! noisy binary costs Lapis a typed error, never a hang or an unbounded buffer.
//! On unix the child leads its own process group, and stopping it kills the
//! whole group, so nothing it started outlives it holding the pipes.
//! `process_group` and `killpg` are unix only: on Windows only the direct
//! child is killed, since no Job Object holds what it started.
//! The child is held in a guard whose `Drop` stops it (G5e), so a panic
//! between spawn and the stop paths leaves nothing running either.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::discover;
use super::envelope::{self, EXITS, ParseError, Reply};

/// Why a call produced no [`Reply`]. Every case is reported, never an empty overlay.
#[derive(Debug)]
pub enum RunError {
    /// G0c: the path failed its re-check before spawn. Nothing was spawned.
    Recheck { path: PathBuf, reason: &'static str },
    /// The OS could not start the process.
    Spawn { path: PathBuf, source: std::io::Error },
    /// The process exited outside 0 through 6, or was killed (`None`).
    UnknownStatus { status: Option<i32>, stderr: String },
    /// A non-zero status whose stdout is not an envelope.
    Failed { status: i32, stderr: String },
    /// A zero status whose stdout is not a valid envelope, or an envelope
    /// with an `error.exit` outside 0 through 6.
    Envelope(ParseError),
    /// The process outlived the time limit and was killed.
    Timeout { after: Duration },
    /// The process wrote more than `cap` bytes to `stream` and was killed.
    Overflow { stream: &'static str, cap: usize },
}

#[cfg(test)]
type Hook = Box<dyn Fn()>;

#[cfg(test)]
thread_local! {
    /// Test only (G5e): runs on the calling thread right after spawn, so a
    /// test can panic between spawn and the stop paths.
    pub static AFTER_SPAWN: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
}

/// How long one call may run before the child is killed.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);
/// How long a code-graph call may run before the child is killed.
pub const GRAPH_TIMEOUT: Duration = Duration::from_secs(15);
/// Bytes read from the child's stdout; an envelope is far smaller.
pub const STDOUT_CAP: usize = 1 << 20;
/// Bytes read from a code-graph call's stdout (8 MiB).
pub const GRAPH_STDOUT_CAP: usize = 8 << 20;
/// Bytes read from the child's stderr, which only feeds an error's last line.
pub(crate) const STDERR_CAP: usize = 64 << 10;

/// The settings a `phantom-fractal` child reads itself, so they pass. The
/// `PHANTOM_*` prefix is deliberately not allowlisted: a token named
/// `PHANTOM_SOMETHING_TOKEN` must not reach the child just because a binary
/// might read a Phantom setting.
const CHILD_SETTINGS: [&str; 4] = [
    // crates/phantom-fractal-store/src/lib.rs:779
    "PHANTOM_FRACTAL_DATA",
    // crates/phantom-fractal/src/ops/agents.rs:62
    "PHANTOM_NU",
    // crates/phantom-fractal/src/ops/fresh.rs:67
    "PHANTOM_EXPECTED_HEAD",
    // crates/phantom-fractal/src/ops/fresh.rs:73
    "PHANTOM_EXPECTED_DIRTY",
];

/// The environment a child keeps: the process basics, the locale, and the
/// settings [`CHILD_SETTINGS`] lists. Everything else, tokens included, is
/// cleared.
fn keep_env(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    matches!(name.as_ref(), "PATH" | "HOME" | "XDG_DATA_HOME" | "TMPDIR" | "USER" | "LANG" | "TZ")
        || name.starts_with("LC_")
        || CHILD_SETTINGS.contains(&name.as_ref())
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Recheck { path, reason } => {
                write!(f, "{} failed its check before spawn: {reason}", path.display())
            }
            RunError::Spawn { path, source } => write!(f, "could not start {}: {source}", path.display()),
            RunError::UnknownStatus { status: Some(n), stderr } => {
                write!(f, "phantom-fractal exited {n}, outside 0-6{}", tail(stderr))
            }
            RunError::UnknownStatus { status: None, stderr } => {
                write!(f, "phantom-fractal was killed by a signal{}", tail(stderr))
            }
            RunError::Failed { status, stderr } => {
                write!(f, "phantom-fractal exited {status} without an envelope{}", tail(stderr))
            }
            RunError::Envelope(e) => e.fmt(f),
            RunError::Timeout { after } => {
                write!(f, "phantom-fractal did not finish within {} s and was stopped", after.as_secs())
            }
            RunError::Overflow { stream, cap } => {
                write!(f, "phantom-fractal wrote more than {cap} bytes to {stream} and was stopped")
            }
        }
    }
}

impl std::error::Error for RunError {}

fn tail(stderr: &str) -> String {
    let line = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if line.is_empty() { String::new() } else { format!(": {line}") }
}

/// G0c: the checks [`run`] makes immediately before spawn.
pub(crate) fn recheck(path: &Path) -> Result<(), RunError> {
    let fail = |reason| Err(RunError::Recheck { path: path.to_path_buf(), reason });
    if !path.is_absolute() {
        return fail("not an absolute path");
    }
    if !discover::named(path) {
        return fail("file name is not phantom-fractal");
    }
    match std::fs::metadata(path) {
        Err(_) => fail("no such file"),
        Ok(m) if !m.is_file() => fail("not a file"),
        Ok(_) if !discover::is_executable(path) => fail("not executable"),
        Ok(_) => Ok(()),
    }
}

/// Run `phantom-fractal --json <args>` once and parse the envelope it prints.
///
/// An envelope with `error.exit` 0 through 6 is a [`Reply`], whatever the
/// process status. Anything else is a [`RunError`].
pub fn run(path: &Path, args: &[&str]) -> Result<Reply, RunError> {
    run_within(path, args, TIMEOUT)
}

/// [`run`] with its own time limit.
pub fn run_within(path: &Path, args: &[&str], timeout: Duration) -> Result<Reply, RunError> {
    run_with_cap(path, args, timeout, STDOUT_CAP)
}

/// [`run_within`] with its own stdout cap and timeout, used by the code-graph
/// client (8 MiB / 15 s). All child-bounding rules of [`run_within`] apply.
pub fn run_with_cap(
    path: &Path,
    args: &[&str],
    timeout: Duration,
    stdout_cap: usize,
) -> Result<Reply, RunError> {
    let mut child = spawn_child(path, args)?;
    let (tx, rx) = mpsc::channel();
    start_drains(&mut child, stdout_cap, tx);
    let deadline = Instant::now() + timeout;
    let streams = collect_streams(&mut child, &rx, deadline, timeout, stdout_cap)?;
    let status = wait_status(&mut child, deadline, timeout, path)?;
    let stderr = String::from_utf8_lossy(&streams.stderr).into_owned();
    finish(status, &streams.stdout, stderr)
}

/// Re-check the path, build the allowlisted command, and spawn the child in
/// its own process group.
fn spawn_child(path: &Path, args: &[&str]) -> Result<Running, RunError> {
    recheck(path)?;
    let mut command = Command::new(path);
    command
        .arg("--json")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear()
        .envs(std::env::vars_os().filter(|(k, _)| keep_env(k)));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command.spawn().map_err(|source| RunError::Spawn { path: path.to_path_buf(), source })?;
    let child = Running { child, reaped: false };
    #[cfg(test)]
    AFTER_SPAWN.with_borrow(|hook| {
        if let Some(hook) = hook {
            hook()
        }
    });
    Ok(child)
}

/// Start one reader thread per piped stream.
fn start_drains(child: &mut Running, stdout_cap: usize, tx: mpsc::Sender<Drained>) {
    if let Some(out) = child.child.stdout.take() {
        drain("stdout", out, stdout_cap, tx.clone());
    }
    if let Some(err) = child.child.stderr.take() {
        drain("stderr", err, STDERR_CAP, tx);
    }
}

/// Wait for both stream readers, enforcing the deadline and both caps.
fn collect_streams(
    child: &mut Running,
    rx: &mpsc::Receiver<Drained>,
    deadline: Instant,
    timeout: Duration,
    stdout_cap: usize,
) -> Result<Streams, RunError> {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        let left = deadline.saturating_duration_since(Instant::now());
        let drained = match rx.recv_timeout(left) {
            Ok(drained) => drained,
            Err(_) => {
                child.stop();
                return Err(RunError::Timeout { after: timeout });
            }
        };
        if drained.over {
            let cap = if drained.stream == "stdout" { stdout_cap } else { STDERR_CAP };
            child.stop();
            return Err(RunError::Overflow { stream: drained.stream, cap });
        }
        if drained.stream == "stdout" {
            stdout = drained.bytes;
        } else {
            stderr = drained.bytes;
        }
    }
    Ok(Streams { stdout, stderr })
}

/// Wait for the child's exit status until the deadline, then stop it.
fn wait_status(
    child: &mut Running,
    deadline: Instant,
    timeout: Duration,
    path: &Path,
) -> Result<ExitStatus, RunError> {
    loop {
        match child.child.try_wait() {
            Ok(Some(status)) => {
                child.reaped = true;
                return Ok(status);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                child.stop();
                return Err(RunError::Timeout { after: timeout });
            }
            Err(source) => {
                child.stop();
                return Err(RunError::Spawn { path: path.to_path_buf(), source });
            }
        }
    }
}

/// Turn the exit status and stdout into a [`Reply`] or a typed error.
fn finish(status: ExitStatus, stdout: &[u8], stderr: String) -> Result<Reply, RunError> {
    let code = status.code();
    match code {
        Some(n) if EXITS.contains(&i64::from(n)) => {}
        _ => return Err(RunError::UnknownStatus { status: code, stderr }),
    }
    match envelope::parse(stdout) {
        Ok(reply) => Ok(reply),
        Err(ParseError::NotEnvelope(_)) if code != Some(0) => {
            Err(RunError::Failed { status: code.unwrap_or_default(), stderr })
        }
        Err(e) => Err(RunError::Envelope(e)),
    }
}

/// Both bounded streams once their readers finish.
struct Streams {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// One stream read to its end, or to one byte past its cap.
struct Drained {
    stream: &'static str,
    bytes: Vec<u8>,
    over: bool,
}

fn drain(stream: &'static str, from: impl Read + Send + 'static, cap: usize, tx: mpsc::Sender<Drained>) {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        // A read error ends the stream like EOF; the status still decides.
        drop(from.take(cap as u64 + 1).read_to_end(&mut bytes));
        let over = bytes.len() > cap;
        drop(tx.send(Drained { stream, bytes, over }));
    });
}

/// G5e (E-2): the spawned child. Dropping it stops the child and its group,
/// a panic included. A child already reaped is never signalled again, since
/// its pid may belong to another process by then.
struct Running {
    child: Child,
    reaped: bool,
}

impl Running {
    fn stop(&mut self) {
        if !self.reaped {
            stop(&mut self.child);
            self.reaped = true;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Kill the child's process group, then reap the child, so neither a
/// grandchild holding the pipes nor a zombie is left behind.
///
/// The group gets `SIGKILL` at once, with no `SIGTERM` and no grace period.
/// That is by design: `stop` only runs for a helper that has hung or
/// overflowed, and a polite signal would only give it longer to do so.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: no pointers are passed. The child is not reaped yet, so its
        // pid is still the id of the group `process_group(0)` gave it.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
    drop(child.kill());
    drop(child.wait());
}
