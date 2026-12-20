//! Host terminal core: PTY sessions, engine selection, discovery, and lazy nu install.
//!
//! `src/terminal/` is desktop-only for PTY/engine code. Pure helper modules and
//! the lazy installer remain available in every build; without `desktop`, the
//! manager returns a clear feature error instead of referencing optional deps.

use std::sync::{Mutex, OnceLock};

use lapis_desktop::services::{
    TerminalCaps, TerminalEngineKind, TerminalId, TerminalLaunchPreset, TerminalSnapshot,
    TerminalSpawnRequest,
};

pub mod discover;
pub mod engine;
pub mod install_nu;
pub mod osc7501;

#[cfg(feature = "desktop")]
pub mod alacritty;

/// Hard cap on concurrent PTY sessions.
pub const MAX_TERMINAL_SESSIONS: usize = 16;
/// Default grid columns when a request leaves the size unset.
pub const DEFAULT_COLS: u16 = 80;
/// Default grid rows when a request leaves the size unset.
pub const DEFAULT_ROWS: u16 = 24;
/// Default cell pixel width (80 x 10 = 800).
pub const DEFAULT_CELL_W_PX: u16 = 10;
/// Default cell pixel height (24 x 20 = 480).
pub const DEFAULT_CELL_H_PX: u16 = 20;
/// Error returned by the non-desktop manager stubs.
#[cfg(not(feature = "desktop"))]
pub const DESKTOP_ONLY: &str = "Terminal sessions require the desktop build (`--features desktop`)";

/// Capabilities for a configured engine setting. G1a ships Alacritty only.
///
/// # Errors
/// Returns an error when the Ghostty engine is explicitly requested before G3a.
pub fn caps_for_setting(setting: TerminalEngineKind) -> Result<TerminalCaps, String> {
    #[cfg(not(feature = "desktop"))]
    {
        let _ = setting;
        Err(DESKTOP_ONLY.into())
    }
    #[cfg(feature = "desktop")]
    {
        let _ = engine::resolve_engine(setting)?;
        Ok(engine::alacritty_caps(MAX_TERMINAL_SESSIONS))
    }
}

/// Build a spawn request from `[terminal]` config and the caller's display size.
pub fn request_from_config(
    config: &crate::config::TerminalConfig,
    vault_root: &str,
    preset: TerminalLaunchPreset,
    cols: u16,
    rows: u16,
    cell_width_px: u16,
    cell_height_px: u16,
) -> TerminalSpawnRequest {
    TerminalSpawnRequest {
        vault_root: vault_root.to_owned(),
        preset,
        engine: config.engine.into(),
        mux: config.mux.into(),
        shell: config.shell.clone(),
        cols,
        rows,
        cell_width_px,
        cell_height_px,
        scrollback: config.scrollback(),
    }
}

/// Shared manager used by the desktop `Service` bridge.
pub fn shared_manager() -> &'static Mutex<TerminalManager> {
    static MANAGER: OnceLock<Mutex<TerminalManager>> = OnceLock::new();
    MANAGER.get_or_init(|| Mutex::new(TerminalManager::new()))
}

/// Run one operation under the shared manager lock.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
pub fn with_manager<T>(
    operation: impl FnOnce(&mut TerminalManager) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = shared_manager().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    operation(&mut guard)
}

#[cfg(feature = "desktop")]
pub use desktop::TerminalRuntime as TerminalManager;

#[cfg(not(feature = "desktop"))]
pub use stub::TerminalRuntime as TerminalManager;

#[cfg(feature = "desktop")]
mod desktop {
    use super::{
        DEFAULT_CELL_H_PX, DEFAULT_CELL_W_PX, DEFAULT_COLS, DEFAULT_ROWS, MAX_TERMINAL_SESSIONS, alacritty,
        discover, engine,
    };
    use lapis_desktop::services::{TerminalId, TerminalLaunchPreset, TerminalSnapshot, TerminalSpawnRequest};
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
            validate_resize(cols, rows, cell_w, cell_h)?;
            let (pixel_width, pixel_height) = pixel_dims(cols, rows, cell_w, cell_h);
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

        fn snapshot(&self) -> TerminalSnapshot {
            let mut engine = self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            engine.snapshot()
        }

        fn shutdown(&mut self) {
            if self.closed {
                return;
            }
            self.closed = true;
            self.terminate_group();
            if let Some(mut child) = self.child.take() {
                let _ = child.try_wait();
                let reaper =
                    std::thread::Builder::new().name("lapis-terminal-reaper".into()).spawn(move || {
                        let _ = child.wait();
                    });
                drop(reaper);
            }
        }

        fn terminate_group(&mut self) {
            #[cfg(unix)]
            if let Some(pgid) = self.pgid.filter(|pid| *pid > 0) {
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
            let _ = self.killer.kill();
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    /// PTY session runtime. Sessions are bounded, ids and snapshot revisions are monotonic.
    #[derive(Default)]
    pub struct TerminalRuntime {
        sessions: HashMap<TerminalId, Session>,
        next_id: u64,
        snapshot_revision: u64,
    }

    impl TerminalRuntime {
        /// Construct an empty runtime.
        pub fn new() -> Self {
            Self::default()
        }

        /// Spawn one PTY-backed terminal. Blocking; call from a background executor.
        ///
        /// # Errors
        /// Returns an error for the session cap, unknown vault/root, missing tool,
        /// unsupported engine, or PTY/child startup failure.
        pub fn spawn(&mut self, request: &TerminalSpawnRequest) -> Result<TerminalId, String> {
            if self.sessions.len() >= MAX_TERMINAL_SESSIONS {
                return Err(format!("terminal session limit reached ({MAX_TERMINAL_SESSIONS})"));
            }
            engine::resolve_engine(request.engine)?;
            let launch = resolve_launch(request, &discover::discover_all())?;
            let dims = normalized_size(request);
            let session = open_session(request, &launch, dims)?;
            self.next_id = self.next_id.saturating_add(1);
            let id = TerminalId(self.next_id);
            self.sessions.insert(id, session);
            Ok(id)
        }

        /// Write bytes to a session's PTY input.
        ///
        /// # Errors
        /// Returns an error when the session is missing or the PTY rejects the write.
        pub fn write(&mut self, id: TerminalId, bytes: &[u8]) -> Result<(), String> {
            let session =
                self.sessions.get(&id).ok_or_else(|| format!("terminal session {} not found", id.0))?;
            session.write(bytes)
        }

        /// Resize a session and report new cell pixel metrics through `TIOCSWINSZ`.
        ///
        /// # Errors
        /// Returns an error when the session is missing, dimensions are zero, or resize fails.
        pub fn resize(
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
        pub fn snapshot(&mut self, id: TerminalId) -> Result<TerminalSnapshot, String> {
            let session =
                self.sessions.get(&id).ok_or_else(|| format!("terminal session {} not found", id.0))?;
            let mut snapshot = session.snapshot();
            self.snapshot_revision = self.snapshot_revision.saturating_add(1);
            snapshot.id = id;
            snapshot.revision = self.snapshot_revision;
            Ok(snapshot)
        }

        /// Close a session and tear down its whole process group.
        ///
        /// # Errors
        /// Returns an error when the session is missing.
        pub fn close(&mut self, id: TerminalId) -> Result<(), String> {
            let Some(mut session) = self.sessions.remove(&id) else {
                return Err(format!("terminal session {} not found", id.0));
            };
            session.shutdown();
            Ok(())
        }
    }

    impl Drop for TerminalRuntime {
        fn drop(&mut self) {
            for (_, mut session) in self.sessions.drain() {
                session.shutdown();
            }
        }
    }

    /// Resolved program and argument vector for a terminal launch.
    #[derive(Debug)]
    pub(super) struct Launch {
        pub(super) program: std::path::PathBuf,
        pub(super) args: Vec<String>,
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
        let (pixel_width, pixel_height) = pixel_dims(cols, rows, cell_w, cell_h);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize { rows, cols, pixel_width, pixel_height })
            .map_err(|e| format!("open pty: {e}"))?;
        let command = prepare_command(launch, &request.vault_root)?;
        let child = pair.slave.spawn_command(command).map_err(|e| format!("spawn terminal: {e}"))?;
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(|e| format!("pty reader: {e}"))?;
        let writer = pair.master.take_writer().map_err(|e| format!("pty writer: {e}"))?;
        let worker: Box<dyn engine::TerminalEngine + Send> =
            Box::new(alacritty::AlacrittyEngine::new(cols, rows, request.scrollback.clamp(100, 50_000)));
        let engine = Arc::new(Mutex::new(worker));
        let writer = Arc::new(Mutex::new(writer));
        let pgid = pair.master.process_group_leader().or_else(|| child.process_id().map(|pid| pid as i32));
        let killer = child.clone_killer();
        spawn_reader(reader, Arc::clone(&engine), Arc::clone(&writer))?;
        Ok(Session {
            master: pair.master,
            writer,
            engine,
            child: Some(child),
            killer,
            pgid: pgid.filter(|pid| *pid > 0),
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
        discover::apply_child_env(&mut command, &inherited, data_dir.as_deref(), cfg!(target_os = "macos"));
        Ok(command)
    }

    /// Start the background PTY reader thread.
    ///
    /// # Errors
    /// Returns an error when the OS refuses to spawn the reader thread.
    fn spawn_reader(
        reader: Box<dyn Read + Send>,
        engine: Arc<Mutex<Box<dyn engine::TerminalEngine + Send>>>,
        writer: Arc<Mutex<Box<dyn Write + Send>>>,
    ) -> Result<(), String> {
        std::thread::Builder::new()
            .name("lapis-terminal-reader".into())
            .spawn(move || reader_loop(reader, engine, writer))
            .map(|_handle| ())
            .map_err(|error| format!("spawn terminal reader: {error}"))
    }

    /// Resolve the launch program and arguments from tools and presets.
    ///
    /// # Errors
    /// Returns an error when a requested tool is missing or KittyBrowser lacks Ghostty/kb.
    pub(super) fn resolve_launch(
        request: &TerminalSpawnRequest,
        tools: &discover::Discoveries,
    ) -> Result<Launch, String> {
        if request.preset == TerminalLaunchPreset::KittyBrowser {
            return kitty_browser_error(tools);
        }
        let slug = discover::herdr_session_slug(Path::new(&request.vault_root));
        if let Some((program, args)) = discover::mux_command(request.preset, request.mux, tools, &slug) {
            return Ok(Launch { program, args });
        }
        if let Some(program) = explicit_preset_program(request.preset, tools)? {
            return Ok(Launch { program, args: Vec::new() });
        }
        let env_shell = std::env::var_os("SHELL");
        let program = discover::choose_shell(request.shell.as_deref(), tools, env_shell.as_deref())?;
        Ok(Launch { program, args: Vec::new() })
    }

    /// Explain why KittyBrowser cannot launch yet in this build.
    ///
    /// # Errors
    /// Returns an error naming missing `kb` or missing Ghostty support.
    fn kitty_browser_error(tools: &discover::Discoveries) -> Result<Launch, String> {
        if tools.kb.is_none() {
            return Err("KittyBrowser (`kb`) was not found in PATH".into());
        }
        Err("KittyBrowser requires the Ghostty engine, which is wired in G3".into())
    }

    /// Resolve a shell preset to its executable, if it names a shell.
    ///
    /// # Errors
    /// Returns an error when a requested shell or mux preset is missing.
    fn explicit_preset_program(
        preset: TerminalLaunchPreset,
        tools: &discover::Discoveries,
    ) -> Result<Option<std::path::PathBuf>, String> {
        if preset == TerminalLaunchPreset::Fish {
            return tools.fish.clone().map(Some).ok_or_else(|| "fish was not found in PATH".into());
        }
        if preset == TerminalLaunchPreset::Nushell {
            return tools
                .nu
                .clone()
                .map(Some)
                .ok_or_else(|| "nu was not found; install it with `lapis terminal install-nu`".into());
        }
        missing_mux_program(preset, tools)
    }

    /// Report a missing explicit mux preset.
    ///
    /// # Errors
    /// Returns an error naming the missing mux executable.
    fn missing_mux_program(
        preset: TerminalLaunchPreset,
        tools: &discover::Discoveries,
    ) -> Result<Option<std::path::PathBuf>, String> {
        if preset == TerminalLaunchPreset::Herdr {
            return tools.herdr.clone().map(Some).ok_or_else(|| "herdr was not found in PATH".into());
        }
        if preset == TerminalLaunchPreset::Zellij {
            return tools.zellij.clone().map(Some).ok_or_else(|| "zellij was not found in PATH".into());
        }
        if preset == TerminalLaunchPreset::Rex {
            return tools.rex.clone().map(Some).ok_or_else(|| "rex was not found in PATH".into());
        }
        Ok(None)
    }

    fn normalized_size(request: &TerminalSpawnRequest) -> (u16, u16, u16, u16) {
        let cols = if request.cols == 0 { DEFAULT_COLS } else { request.cols };
        let rows = if request.rows == 0 { DEFAULT_ROWS } else { request.rows };
        let cell_w = if request.cell_width_px == 0 { DEFAULT_CELL_W_PX } else { request.cell_width_px };
        let cell_h = if request.cell_height_px == 0 { DEFAULT_CELL_H_PX } else { request.cell_height_px };
        (cols, rows, cell_w, cell_h)
    }

    /// Require non-zero grid and cell dimensions for resize.
    ///
    /// # Errors
    /// Returns an error when any dimension is zero.
    fn validate_resize(cols: u16, rows: u16, cell_w: u16, cell_h: u16) -> Result<(), String> {
        if [cols, rows, cell_w, cell_h].contains(&0) {
            return Err("terminal resize requires non-zero cols, rows, and cell pixels".into());
        }
        Ok(())
    }

    fn pixel_dims(cols: u16, rows: u16, cell_w: u16, cell_h: u16) -> (u16, u16) {
        let width = u32::from(cols).saturating_mul(u32::from(cell_w));
        let height = u32::from(rows).saturating_mul(u32::from(cell_h));
        (u16::try_from(width).unwrap_or(u16::MAX), u16::try_from(height).unwrap_or(u16::MAX))
    }

    fn reader_loop(
        mut reader: Box<dyn Read + Send>,
        engine: Arc<Mutex<Box<dyn engine::TerminalEngine + Send>>>,
        writer: Arc<Mutex<Box<dyn Write + Send>>>,
    ) {
        let mut buf = [0u8; 8192];
        while let Some(n) = read_chunk(&mut reader, &mut buf) {
            let Some(chunk) = buf.get(..n) else { continue };
            forward_responses(&engine, &writer, chunk);
        }
    }

    fn read_chunk(reader: &mut dyn Read, buf: &mut [u8]) -> Option<usize> {
        loop {
            match reader.read(buf) {
                Ok(0) => return None,
                Ok(n) => return Some(n),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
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
        let _ = output.flush();
    }

    #[cfg(test)]
    pub(super) fn test_master_size(runtime: &TerminalRuntime, id: TerminalId) -> Option<PtySize> {
        runtime.sessions.get(&id).and_then(|session| session.master.get_size().ok())
    }
}

#[cfg(not(feature = "desktop"))]
mod stub {
    use super::{DESKTOP_ONLY, TerminalId, TerminalSnapshot, TerminalSpawnRequest};

    /// Non-desktop terminal manager stub: every operation reports the feature error.
    #[derive(Debug, Default)]
    pub struct TerminalRuntime;

    impl TerminalRuntime {
        /// Construct the stub manager.
        pub fn new() -> Self {
            Self
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub fn spawn(&mut self, _request: &TerminalSpawnRequest) -> Result<TerminalId, String> {
            Err(DESKTOP_ONLY.into())
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub fn write(&mut self, _id: TerminalId, _bytes: &[u8]) -> Result<(), String> {
            Err(DESKTOP_ONLY.into())
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub fn resize(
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
        pub fn snapshot(&mut self, _id: TerminalId) -> Result<TerminalSnapshot, String> {
            Err(DESKTOP_ONLY.into())
        }
        /// Always returns [`DESKTOP_ONLY`].
        ///
        /// # Errors
        /// Returns [`DESKTOP_ONLY`].
        pub fn close(&mut self, _id: TerminalId) -> Result<(), String> {
            Err(DESKTOP_ONLY.into())
        }
    }
}

#[cfg(test)]
mod tests;
