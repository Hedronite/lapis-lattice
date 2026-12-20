//! Host terminal core: PTY sessions, engine selection, discovery, and lazy nu install.
//!
//! `src/terminal/` is desktop-only for PTY/engine code. Pure helper modules and
//! the lazy installer remain available in every build; without `desktop`, the
//! manager returns a clear feature error instead of referencing optional deps.

use std::sync::{Mutex, OnceLock};

use lapis_desktop::services::{TerminalCaps, TerminalEngineKind};

pub(crate) mod discover;
pub(crate) mod engine;
pub(crate) mod install_nu;
pub(crate) mod osc7501;

#[cfg(feature = "desktop")]
pub(crate) mod alacritty;
#[cfg(feature = "desktop")]
pub(crate) mod ghostty;
#[cfg(feature = "desktop")]
pub(crate) mod ghostty_abi;
#[cfg(feature = "desktop")]
pub(crate) mod ghostty_callbacks;
#[cfg(feature = "desktop")]
pub(crate) mod ghostty_convert;

/// Hard cap on concurrent PTY sessions.
pub(crate) const MAX_TERMINAL_SESSIONS: usize = 16;
/// Default grid columns when a request leaves the size unset.
pub(crate) const DEFAULT_COLS: u16 = 80;
/// Default grid rows when a request leaves the size unset.
pub(crate) const DEFAULT_ROWS: u16 = 24;
/// Default cell pixel width (80 x 10 = 800).
pub(crate) const DEFAULT_CELL_W_PX: u16 = 10;
/// Default cell pixel height (24 x 20 = 480).
pub(crate) const DEFAULT_CELL_H_PX: u16 = 20;
/// Error returned by the non-desktop manager stubs.
#[cfg(any(test, not(feature = "desktop")))]
pub(crate) const DESKTOP_ONLY: &str = "Terminal sessions require the desktop build (`--features desktop`)";

/// Capabilities for a configured engine setting. G1a ships Alacritty only.
///
/// # Errors
/// Returns an error when the Ghostty engine is explicitly requested before G3a.
pub(crate) fn caps_for_setting(setting: TerminalEngineKind) -> Result<TerminalCaps, String> {
    #[cfg(not(feature = "desktop"))]
    {
        let _ignored = setting;
        Err(DESKTOP_ONLY.into())
    }
    #[cfg(feature = "desktop")]
    {
        Ok(caps_for_engine(engine::resolve_engine(setting)?))
    }
}

/// Protocol capabilities for one concrete engine kind.
pub(crate) fn caps_for_engine(engine: TerminalEngineKind) -> TerminalCaps {
    let graphics = engine == TerminalEngineKind::Ghostty;
    TerminalCaps {
        engine,
        features: lapis_desktop::services::TerminalFeatureCaps {
            kitty_graphics: graphics,
            kitty_keyboard: true,
            osc7501: true,
        },
        mouse_sgr_pixels: graphics,
        max_sessions: MAX_TERMINAL_SESSIONS,
    }
}

/// Run one operation under the shared manager lock.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
pub(crate) fn with_manager<T>(
    operation: impl FnOnce(&mut TerminalManager) -> Result<T, String>,
) -> Result<T, String> {
    static MANAGER: OnceLock<Mutex<TerminalManager>> = OnceLock::new();
    let manager = MANAGER.get_or_init(|| Mutex::new(TerminalManager::new()));
    let mut guard = manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    operation(&mut guard)
}

#[cfg(feature = "desktop")]
pub(crate) use desktop::TerminalRuntime as TerminalManager;

#[cfg(not(feature = "desktop"))]
pub(crate) use stub::TerminalRuntime as TerminalManager;

#[cfg(feature = "desktop")]
mod desktop {
    use super::{
        DEFAULT_CELL_H_PX, DEFAULT_CELL_W_PX, DEFAULT_COLS, DEFAULT_ROWS, MAX_TERMINAL_SESSIONS, discover,
        engine,
    };
    use lapis_desktop::services::{
        TerminalEngineKind, TerminalId, TerminalLaunchPreset, TerminalSnapshot, TerminalSpawnRequest,
    };
    use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    struct Session {
        master: Box<dyn MasterPty + Send>,
        writer: Arc<Mutex<Box<dyn Write + Send>>>,
        engine: Arc<Mutex<Box<dyn engine::TerminalEngine + Send>>>,
        child: Option<Box<dyn Child + Send + Sync>>,
        killer: Box<dyn ChildKiller + Send + Sync>,
        pgid: Option<i32>,
        closed: bool,
    }

    impl Session {
        /// Write bytes to the PTY.
        ///
        /// # Errors
        /// Returns an error when the PTY rejects the write or flush.
        fn write(&self, bytes: &[u8]) -> Result<(), String> {
            let mut writer = self.writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            writer.write_all(bytes).map_err(|e| format!("terminal write: {e}"))?;
            writer.flush().map_err(|e| format!("terminal flush: {e}"))
        }

        /// Resize the PTY and engine to the new cell metrics.
        ///
        /// # Errors
        /// Returns an error for zero dimensions or a failed PTY resize.
        fn resize(&mut self, cols: u16, rows: u16, cell_w: u16, cell_h: u16) -> Result<(), String> {
            if [cols, rows, cell_w, cell_h].contains(&0) {
                return Err("terminal resize requires non-zero cols, rows, and cell pixels".into());
            }
            let pixel_width =
                u16::try_from(u32::from(cols).saturating_mul(u32::from(cell_w))).unwrap_or(u16::MAX);
            let pixel_height =
                u16::try_from(u32::from(rows).saturating_mul(u32::from(cell_h))).unwrap_or(u16::MAX);
            let pty_size = PtySize { rows, cols, pixel_width, pixel_height };
            self.master.resize(pty_size).map_err(|e| format!("terminal resize: {e}"))?;
            let responses = {
                let mut engine = self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                engine.resize(cols, rows, cell_w, cell_h);
                engine.take_responses()
            };
            for response in responses {
                self.write(&response)?;
            }
            Ok(())
        }

        fn shutdown(&mut self) {
            if self.closed {
                return;
            }
            self.closed = true;
            self.terminate_group();
            if let Some(mut child) = self.child.take() {
                let _ignored = child.try_wait();
                let reaper =
                    std::thread::Builder::new().name("lapis-terminal-reaper".into()).spawn(move || {
                        let _ignored = child.wait();
                    });
                drop(reaper);
            }
        }

        fn terminate_group(&mut self) {
            #[cfg(unix)]
            if let Some(pgid) = self.pgid.filter(|pid| pid.is_positive()) {
                // SAFETY: pgid is the positive process group of the PTY child we spawned with setsid; signal errors from an already-exited group are ignored.
                unsafe {
                    libc::killpg(pgid, libc::SIGTERM);
                }
                // SAFETY: same validated positive process group; SIGKILL guarantees no orphan survives teardown.
                unsafe {
                    libc::killpg(pgid, libc::SIGKILL);
                }
                return;
            }
            let _ignored = self.killer.kill();
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    /// PTY session runtime. Sessions are bounded, ids and snapshot revisions are monotonic.
    #[derive(Default)]
    pub(crate) struct TerminalRuntime {
        sessions: HashMap<TerminalId, Session>,
        next_id: u64,
        snapshot_revision: u64,
    }

    impl TerminalRuntime {
        /// Construct an empty runtime.
        pub(crate) fn new() -> Self {
            Self::default()
        }

        /// Spawn one PTY-backed terminal. Blocking; call from a background executor.
        ///
        /// # Errors
        /// Returns an error for the session cap, unknown vault/root, missing tool,
        /// unsupported engine, or PTY/child startup failure.
        pub(crate) fn spawn(&mut self, request: &TerminalSpawnRequest) -> Result<TerminalId, String> {
            if self.sessions.len() >= MAX_TERMINAL_SESSIONS {
                return Err(format!("terminal session limit reached ({MAX_TERMINAL_SESSIONS})"));
            }
            let launch = resolve_launch(request, &discover::discover_all())?;
            let cols = if request.cols == 0 { DEFAULT_COLS } else { request.cols };
            let rows = if request.rows == 0 { DEFAULT_ROWS } else { request.rows };
            let cell_w = if request.cell_width_px == 0 { DEFAULT_CELL_W_PX } else { request.cell_width_px };
            let cell_h = if request.cell_height_px == 0 { DEFAULT_CELL_H_PX } else { request.cell_height_px };
            let session = open_session(request, &launch, (cols, rows, cell_w, cell_h))?;
            self.next_id = self.next_id.saturating_add(1);
            let id = TerminalId(self.next_id);
            self.sessions.insert(id, session);
            Ok(id)
        }

        /// Write bytes to a session's PTY input.
        ///
        /// # Errors
        /// Returns an error when the session is missing or the PTY rejects the write.
        pub(crate) fn write(&mut self, id: TerminalId, bytes: &[u8]) -> Result<(), String> {
            let session =
                self.sessions.get(&id).ok_or_else(|| format!("terminal session {} not found", id.0))?;
            session.write(bytes)
        }

        /// Resize a session and report new cell pixel metrics through `TIOCSWINSZ`.
        ///
        /// # Errors
        /// Returns an error when the session is missing, dimensions are zero, or resize fails.
        pub(crate) fn resize(
            &mut self,
            id: TerminalId,
            cols: u16,
            rows: u16,
            cell_w: u16,
            cell_h: u16,
        ) -> Result<(), String> {
            let session =
                self.sessions.get_mut(&id).ok_or_else(|| format!("terminal session {} not found", id.0))?;
            session.resize(cols, rows, cell_w, cell_h)
        }

        /// Capture one immutable snapshot with a monotonic revision.
        ///
        /// # Errors
        /// Returns an error when the session is missing.
        pub(crate) fn snapshot(&mut self, id: TerminalId) -> Result<TerminalSnapshot, String> {
            let session =
                self.sessions.get(&id).ok_or_else(|| format!("terminal session {} not found", id.0))?;
            let mut snapshot = {
                let mut engine = session.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                engine.snapshot()
            };
            self.snapshot_revision = self.snapshot_revision.saturating_add(1);
            snapshot.id = id;
            snapshot.revision = self.snapshot_revision;
            Ok(snapshot)
        }

        /// Close a session and tear down its whole process group.
        ///
        /// # Errors
        /// Returns an error when the session is missing.
        pub(crate) fn close(&mut self, id: TerminalId) -> Result<(), String> {
            let Some(mut session) = self.sessions.remove(&id) else {
                return Err(format!("terminal session {} not found", id.0));
            };
            session.shutdown();
            Ok(())
        }
    }

    /// Resolved program and argument vector for a terminal launch.
    #[derive(Debug)]
    pub(super) struct Launch {
        pub(super) program: std::path::PathBuf,
        pub(super) args: Vec<String>,
        pub(super) engine: TerminalEngineKind,
    }

    /// Open the PTY, spawn the child, and start the reader for one session.
    ///
    /// # Errors
    /// Returns an error when PTY open, child spawn, or reader startup fails.
    fn open_session(
        request: &TerminalSpawnRequest,
        launch: &Launch,
        dims: (u16, u16, u16, u16),
    ) -> Result<Session, String> {
        let (cols, rows, cell_w, cell_h) = dims;
        let pixel_width =
            u16::try_from(u32::from(cols).saturating_mul(u32::from(cell_w))).unwrap_or(u16::MAX);
        let pixel_height =
            u16::try_from(u32::from(rows).saturating_mul(u32::from(cell_h))).unwrap_or(u16::MAX);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize { rows, cols, pixel_width, pixel_height })
            .map_err(|e| format!("open pty: {e}"))?;
        let command = prepare_command(launch, &request.vault_root)?;
        let temp_dir = discover::child_tmpdir(discover::data_dir().as_deref());
        let mut worker = engine::make_worker(launch.engine, dims, request.scrollback, &temp_dir)?;
        let _caps_used = worker.capabilities();
        let _tick_used = worker.tick_animations(0);
        let _kind_used = worker.engine_kind();
        let child = pair.slave.spawn_command(command).map_err(|e| format!("spawn terminal: {e}"))?;
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(|e| format!("pty reader: {e}"))?;
        let writer = pair.master.take_writer().map_err(|e| format!("pty writer: {e}"))?;
        let engine = Arc::new(Mutex::new(worker));
        let writer = Arc::new(Mutex::new(writer));
        let pgid = pair.master.process_group_leader().or_else(|| child.process_id().map(|pid| pid as i32));
        let killer = child.clone_killer();
        let thread_engine = Arc::clone(&engine);
        let thread_writer = Arc::clone(&writer);
        std::thread::Builder::new()
            .name("lapis-terminal-reader".into())
            .spawn(move || reader_loop(reader, &thread_engine, &thread_writer))
            .map_err(|error| format!("spawn terminal reader: {error}"))?;
        Ok(Session {
            master: pair.master,
            writer,
            engine,
            child: Some(child),
            killer,
            pgid: pgid.filter(|pid| pid.is_positive()),
            closed: false,
        })
    }

    /// Build the sanitized child command for a launch.
    ///
    /// # Errors
    /// Returns an error when the vault directory is missing or its temp dir cannot be created.
    pub(super) fn prepare_command(launch: &Launch, vault_root: &str) -> Result<CommandBuilder, String> {
        let mut command = CommandBuilder::new(&launch.program);
        for arg in &launch.args {
            command.arg(arg);
        }
        if !vault_root.is_empty() {
            let cwd = Path::new(vault_root);
            if !cwd.is_dir() {
                return Err(format!("terminal working directory is not a directory: {}", cwd.display()));
            }
            command.cwd(cwd);
        }
        let data_dir = discover::data_dir();
        if let Some(data) = &data_dir {
            let tmp = data.join("tmp");
            std::fs::create_dir_all(&tmp)
                .map_err(|e| format!("create terminal temp dir {}: {e}", tmp.display()))?;
        }
        let inherited: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os().collect();
        discover::apply_child_env(&mut command, &inherited, data_dir.as_deref());
        Ok(command)
    }

    /// Build a KittyBrowser launch when both `kb` and Ghostty are available.
    ///
    /// # Errors
    /// Returns an error when `kb` is missing or Ghostty is unavailable.
    pub(super) fn kitty_launch(
        kb: Option<std::path::PathBuf>,
        resolved: TerminalEngineKind,
    ) -> Result<Launch, String> {
        let program = kb.ok_or_else(|| "KittyBrowser (`kb`) was not found in PATH".to_string())?;
        if resolved != TerminalEngineKind::Ghostty {
            return Err("KittyBrowser requires the Ghostty engine, which is unavailable".into());
        }
        Ok(Launch { program, args: Vec::new(), engine: TerminalEngineKind::Ghostty })
    }

    /// Resolve the launch program and arguments from tools and presets.
    ///
    /// # Errors
    /// Returns an error when a requested tool is missing or KittyBrowser lacks Ghostty/kb.
    pub(super) fn resolve_launch(
        request: &TerminalSpawnRequest,
        tools: &discover::Discoveries,
    ) -> Result<Launch, String> {
        let resolved = engine::resolve_engine(request.engine)?;
        if request.preset == TerminalLaunchPreset::KittyBrowser {
            return kitty_launch(tools.kb.clone(), resolved);
        }
        let slug = discover::herdr_session_slug(Path::new(&request.vault_root));
        if let Some(mux) = discover::mux_command(request.preset, request.mux, tools, &slug) {
            return Ok(Launch { program: mux.program, args: mux.args, engine: resolved });
        }
        let program = preset_program(request.preset, tools, request.shell.as_deref())?;
        Ok(Launch { program, args: Vec::new(), engine: resolved })
    }

    /// # Errors
    /// Returns an error when validation, I/O, or an external command fails.
    fn preset_program(
        preset: TerminalLaunchPreset,
        tools: &discover::Discoveries,
        shell: Option<&str>,
    ) -> Result<std::path::PathBuf, String> {
        if preset == TerminalLaunchPreset::Fish {
            return tools.fish.clone().ok_or_else(|| "fish was not found in PATH".into());
        }
        if preset == TerminalLaunchPreset::Nushell {
            return tools
                .nu
                .clone()
                .ok_or_else(|| "nu was not found; install it with `lapis terminal install-nu`".into());
        }
        if preset == TerminalLaunchPreset::Herdr {
            return Err("herdr was not found in PATH".into());
        }
        if preset == TerminalLaunchPreset::Zellij {
            return Err("zellij was not found in PATH".into());
        }
        if preset == TerminalLaunchPreset::Rex {
            return Err("rex was not found in PATH".into());
        }
        let env_shell = std::env::var_os("SHELL");
        discover::choose_shell(shell, tools, env_shell.as_deref())
    }

    pub(super) fn reader_loop(
        mut reader: Box<dyn Read + Send>,
        engine: &Arc<Mutex<Box<dyn engine::TerminalEngine + Send>>>,
        writer: &Arc<Mutex<Box<dyn Write + Send>>>,
    ) {
        let mut buf = [0u8; 8192];
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            if let Some(chunk) = buf.get(..n) {
                forward_responses(engine, writer, chunk);
            }
        }
    }

    fn forward_responses(
        engine: &Arc<Mutex<Box<dyn engine::TerminalEngine + Send>>>,
        writer: &Arc<Mutex<Box<dyn Write + Send>>>,
        chunk: &[u8],
    ) {
        let responses = {
            let mut guard = engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.feed(chunk);
            guard.take_responses()
        };
        if responses.is_empty() {
            return;
        }
        let mut output = writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for response in responses {
            if output.write_all(&response).is_err() {
                break;
            }
        }
        let _ignored = output.flush();
    }

    #[cfg(test)]
    pub(super) fn test_master_size(runtime: &TerminalRuntime, id: TerminalId) -> Option<PtySize> {
        runtime.sessions.get(&id).and_then(|session| session.master.get_size().ok())
    }
}

#[cfg(any(test, not(feature = "desktop")))]
mod stub {
    use super::DESKTOP_ONLY;
    use lapis_desktop::services::{TerminalId, TerminalSnapshot, TerminalSpawnRequest};

    /// Non-desktop terminal manager stub: every operation reports the feature error.
    #[derive(Debug, Default)]
    pub(crate) struct TerminalRuntime;

    impl TerminalRuntime {
        /// Construct the stub manager.
        pub(crate) fn new() -> Self {
            Self
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub(crate) fn spawn(&mut self, _request: &TerminalSpawnRequest) -> Result<TerminalId, String> {
            Err(DESKTOP_ONLY.into())
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub(crate) fn write(&mut self, _id: TerminalId, _bytes: &[u8]) -> Result<(), String> {
            Err(DESKTOP_ONLY.into())
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub(crate) fn resize(
            &mut self,
            _id: TerminalId,
            _cols: u16,
            _rows: u16,
            _cell_w: u16,
            _cell_h: u16,
        ) -> Result<(), String> {
            Err(DESKTOP_ONLY.into())
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub(crate) fn snapshot(&mut self, _id: TerminalId) -> Result<TerminalSnapshot, String> {
            Err(DESKTOP_ONLY.into())
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub(crate) fn close(&mut self, _id: TerminalId) -> Result<(), String> {
            Err(DESKTOP_ONLY.into())
        }
    }
}

#[cfg(test)]
#[path = "ghostty_fake.rs"]
mod ghostty_fake;
#[cfg(test)]
mod tests;
