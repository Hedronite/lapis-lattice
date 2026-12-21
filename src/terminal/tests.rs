//! Terminal core tests, split from `mod.rs` to keep every source file under 1000 lines.

use super::*;
use lapis_desktop::services::{
    TerminalEngineKind, TerminalId, TerminalLaunchPreset, TerminalMuxKind, TerminalSpawnRequest,
};

/// # Panics
/// Panics only when a test or invariant assertion fails.
#[cfg(feature = "desktop")]
mod desktop_tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn no_tools() -> discover::Discoveries {
        discover::Discoveries { fish: None, nu: None, herdr: None, zellij: None, rex: None, kb: None }
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    fn snapshot_text(manager: &mut TerminalManager, id: TerminalId) -> String {
        let snap = manager.snapshot(id).expect("snapshot");
        snap.lines
            .iter()
            .map(|line| {
                let mut row: String = line.cells.iter().map(|c| c.text.as_str()).collect();
                row.push('\n');
                row
            })
            .collect()
    }

    /// Poll snapshots until `needle` appears.
    ///
    /// # Panics
    /// Panics when the deadline expires before the output arrives.
    fn wait_for_text(manager: &mut TerminalManager, id: TerminalId, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        std::iter::from_fn(|| {
            std::thread::sleep(Duration::from_millis(20));
            Some(snapshot_text(manager, id))
        })
        .take_while(|_| Instant::now() < deadline)
        .find(|text| text.contains(needle))
        .expect("terminal output did not arrive before deadline")
    }

    fn shell_request(root: &str, shell: &str) -> TerminalSpawnRequest {
        TerminalSpawnRequest {
            vault_root: root.into(),
            shell: Some(shell.into()),
            mux: TerminalMuxKind::None,
            ..TerminalSpawnRequest::default()
        }
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    fn script(root: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = root.join(name);
        std::fs::write(&path, body).expect("write script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod script");
        path
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn caps_resolve_auto_and_alacritty_and_refuse_ghostty() {
        let auto = caps_for_setting(TerminalEngineKind::Auto).expect("auto");
        assert_eq!(auto.engine, TerminalEngineKind::Alacritty);
        assert_eq!(auto.max_sessions, MAX_TERMINAL_SESSIONS);
        assert!(!auto.features.kitty_graphics);
        assert!(caps_for_setting(TerminalEngineKind::Alacritty).is_ok());
        assert!(
            caps_for_setting(TerminalEngineKind::Ghostty).expect_err("ghostty absent").contains("Ghostty")
        );
    }

    /// # Panics
    /// Panics when a test assertion fails.
    fn spawn_default_shell(root: &std::path::Path) -> (TerminalManager, TerminalId) {
        let mut manager = TerminalManager::new();
        let mut request = shell_request("", "/bin/sh");
        request.cols = 0;
        request.rows = 0;
        request.cell_width_px = 0;
        request.cell_height_px = 0;
        request.vault_root = root.display().to_string();
        let id = manager.spawn(&request).expect("spawn shell");
        (manager, id)
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn spawn_default_pty_echo_scrollback_write_resize_and_close() {
        let root = std::env::temp_dir().join(format!("lapis-term-echo-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("temp root");
        let (mut manager, id) = spawn_default_shell(&root);
        assert_eq!(id, TerminalId(1));
        let size = desktop::test_master_size(&manager, id).expect("pty size");
        assert_eq!((size.cols, size.rows, size.pixel_width, size.pixel_height), (80, 24, 800, 480));
        manager.write(id, b"printf 'hello-terminal\\n'\n").expect("write");
        let first = wait_for_text(&mut manager, id, "hello-terminal");
        assert!(first.contains("hello-terminal"), "{first}");
        let rev1 = manager.snapshot(id).expect("snap").revision;
        let rev2 = manager.snapshot(id).expect("snap").revision;
        assert!(rev2 > rev1, "snapshot revisions are monotonic");
        manager.resize(id, 100, 30, 9, 18).expect("resize");
        let size = desktop::test_master_size(&manager, id).expect("pty size after resize");
        assert_eq!((size.cols, size.rows, size.pixel_width, size.pixel_height), (100, 30, 900, 540));
        let snap = manager.snapshot(id).expect("snapshot after resize");
        assert_eq!((snap.cols, snap.rows), (100, 30));
        manager.write(id, b"for i in $(seq 1 60); do echo line$i; done\n").expect("write lines");
        wait_for_text(&mut manager, id, "line60");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut scrolled = 0;
        while Instant::now() < deadline {
            scrolled = manager.snapshot(id).expect("snapshot").scrollback_lines;
            if scrolled > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(scrolled > 0, "scrollback populated");
        manager.close(id).expect("close");
        assert!(manager.snapshot(id).is_err());
        assert!(manager.write(id, b"x").is_err());
        assert!(manager.resize(id, 1, 1, 1, 1).is_err());
        assert!(manager.close(id).is_err());
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn da1_query_is_answered_automatically_through_the_pty() {
        let root = std::env::temp_dir().join(format!("lapis-term-da1-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("temp root");
        let script = script(
            &root,
            "da1.sh",
            "#!/bin/sh\nstty raw -echo\nprintf '\\033[c'\nresp=$(dd bs=1 count=5 2>/dev/null)\nprintf 'reply:'\nprintf '%s' \"$resp\" | od -An -tx1 | tr -d '[:space:]' | tr '[:upper:]' '[:lower:]'\nprintf '\\n'\n",
        );
        let mut manager = TerminalManager::new();
        let mut request = shell_request("", &script.to_string_lossy());
        request.mux = TerminalMuxKind::None;
        let id = manager.spawn(&request).expect("spawn script");
        let text = wait_for_text(&mut manager, id, "reply:1b5b3f3663");
        assert!(text.contains("reply:1b5b3f3663"), "DA1 reply hex reached child: {text}");
        manager.close(id).expect("close");
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    /// # Panics
    /// Panics when a test assertion fails.
    fn spawn_sleeper(manager: &mut TerminalManager, root: &std::path::Path, name: &str) -> (TerminalId, i32) {
        let path = script(root, name, "#!/bin/sh\nsleep 60 &\necho \"grandchild=$!\"\nsleep 60\n");
        let mut request = shell_request("", &path.to_string_lossy());
        request.mux = TerminalMuxKind::None;
        let id = manager.spawn(&request).expect("spawn sleeper");
        let text = wait_for_text(manager, id, "grandchild=");
        let pid = text
            .lines()
            .find_map(|line| line.split("grandchild=").nth(1))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|pid| pid.parse::<i32>().ok())
            .expect("grandchild pid printed");
        (id, pid)
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn process_group_teardown_kills_child_and_grandchild_on_close_and_drop() {
        let root = std::env::temp_dir().join(format!("lapis-term-kill-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("temp root");
        let alive = |pid: i32| {
            std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .stderr(std::process::Stdio::null())
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        };
        let mut manager = TerminalManager::new();
        let (id, grandchild) = spawn_sleeper(&mut manager, &root, "kill1.sh");
        assert!(alive(grandchild));
        manager.close(id).expect("close");
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive(grandchild) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(grandchild), "grandchild must die with close");
        let (_id, grandchild2) = spawn_sleeper(&mut manager, &root, "kill2.sh");
        assert!(alive(grandchild2));
        drop(manager);
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive(grandchild2) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(grandchild2), "grandchild must die with manager Drop");
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn environment_herdr_vars_are_stripped_from_pty_child() {
        let root = std::env::temp_dir().join(format!("lapis-term-env-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("temp root");
        let env_script = script(
            &root,
            "env.sh",
            "#!/bin/sh\nprintf 'TERM=%s\\n' \"$TERM\"\nprintf 'COLORTERM=%s\\n' \"$COLORTERM\"\nprintf 'TMPDIR=%s\\n' \"$TMPDIR\"\nenv | grep '^HERDR_' && echo LEAK || echo NO_HERDR\n",
        );
        let mut manager = TerminalManager::new();
        let request = shell_request("", &env_script.to_string_lossy());
        let id = manager.spawn(&request).expect("spawn env script");
        let text = wait_for_text(&mut manager, id, "NO_HERDR");
        assert!(text.contains("TERM=xterm-256color"), "{text}");
        assert!(text.contains("COLORTERM=truecolor"), "{text}");
        assert!(!text.contains("LEAK"), "{text}");
        manager.close(id).expect("close");
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn spawn_errors_and_session_limit() {
        let mut manager = TerminalManager::new();
        let missing = shell_request("", "/definitely/not/a/shell");
        assert!(manager.spawn(&missing).is_err());
        let kitty = TerminalSpawnRequest {
            preset: TerminalLaunchPreset::KittyBrowser,
            ..TerminalSpawnRequest::default()
        };
        let kitty_error = manager.spawn(&kitty).expect_err("kitty unavailable");
        assert!(kitty_error.contains("kb") || kitty_error.contains("Ghostty"), "{kitty_error}");
        let ghostty =
            TerminalSpawnRequest { engine: TerminalEngineKind::Ghostty, ..TerminalSpawnRequest::default() };
        assert!(manager.spawn(&ghostty).expect_err("ghostty absent").contains("Ghostty"));
        let bad_cwd = shell_request("/definitely/not/a/vault", "/bin/sh");
        assert!(manager.spawn(&bad_cwd).expect_err("bad cwd").contains("not a directory"));
        for _ in 0..MAX_TERMINAL_SESSIONS {
            let id = manager.spawn(&shell_request("", "/usr/bin/true")).expect("spawn up to cap");
            let _ignored = id;
        }
        let error = manager.spawn(&shell_request("", "/usr/bin/true")).expect_err("cap reached");
        assert!(error.contains("session limit"), "{error}");
        manager.close(TerminalId(1)).expect("close first");
        assert_eq!(manager.snapshot(TerminalId(1)).expect_err("gone"), "terminal session 1 not found");
        assert_eq!(manager.close(TerminalId(999)).expect_err("unknown"), "terminal session 999 not found");
        assert!(manager.resize(TerminalId(2), 0, 10, 5, 5).is_err());
        assert!(manager.write(TerminalId(999), b"x").expect_err("unknown").contains("not found"));
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn bridge_service_wires_terminal_methods() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let _guard = runtime.enter();
        let root = std::env::temp_dir().join(format!("lapis-term-bridge-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("temp root");
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).expect("vault");
        let ctx = crate::ops::Ctx {
            json: false,
            vault: crate::vault::Vault { root: vault.clone(), source: "test" },
            cfg: crate::config::Config::default(),
            lattice_url: "http://127.0.0.1:9".into(),
            force_http: true,
        };
        let service = crate::desktop_services::service(&ctx, None);
        let caps = service.terminal_caps().expect("caps");
        assert_eq!(caps.engine, TerminalEngineKind::Alacritty);
        let mut request = shell_request("", "/bin/sh");
        request.vault_root = vault.display().to_string();
        let id = service.terminal_spawn(&request).expect("bridge spawn");
        service.terminal_write(id, b"printf 'bridge-ok\\n'\n").expect("bridge write");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let snap = service.terminal_snapshot(id).expect("bridge snapshot");
            let text: String =
                snap.lines.iter().flat_map(|l| l.cells.iter().map(|c| c.text.as_str())).collect();
            if text.contains("bridge-ok") {
                break;
            }
            assert!(Instant::now() < deadline, "bridge output: {text}");
            std::thread::sleep(Duration::from_millis(20));
        }
        service.terminal_resize(id, 90, 30, 10, 20).expect("bridge resize");
        let resized = service.terminal_snapshot(id).expect("resized bridge snapshot");
        assert_eq!((resized.cols, resized.rows), (90, 30));
        service.terminal_close(id).expect("bridge close");
        assert!(service.terminal_snapshot(id).is_err());
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    /// # Panics
    /// Panics only when a test assertion fails.
    #[test]
    fn resolve_launch_reports_missing_tools_and_ghostty() {
        use std::path::PathBuf;
        let tools = no_tools();
        let mut request = TerminalSpawnRequest {
            preset: TerminalLaunchPreset::KittyBrowser,
            ..TerminalSpawnRequest::default()
        };
        assert!(desktop::resolve_launch(&request, &tools).expect_err("kb missing").contains("kb"));
        let tools = discover::Discoveries { kb: Some(PathBuf::from("/bin/kb")), ..tools };
        assert!(desktop::resolve_launch(&request, &tools).expect_err("ghostty missing").contains("Ghostty"));
        let cases = [
            (TerminalLaunchPreset::Fish, "fish"),
            (TerminalLaunchPreset::Nushell, "nu"),
            (TerminalLaunchPreset::Herdr, "herdr"),
            (TerminalLaunchPreset::Zellij, "zellij"),
            (TerminalLaunchPreset::Rex, "rex"),
        ];
        for (preset, needle) in cases {
            request.preset = preset;
            let error = desktop::resolve_launch(&request, &tools).expect_err("missing tool");
            assert!(error.contains(needle), "{}: {error}", needle);
        }
    }

    /// # Panics
    /// Panics only when a test assertion fails.
    #[test]
    fn resolve_launch_selects_programs() {
        use std::path::PathBuf;
        let tools = discover::Discoveries {
            fish: Some(PathBuf::from("/bin/fish")),
            nu: Some(PathBuf::from("/bin/nu")),
            herdr: Some(PathBuf::from("/bin/herdr")),
            zellij: Some(PathBuf::from("/bin/zellij")),
            rex: Some(PathBuf::from("/bin/rex")),
            kb: None,
        };
        let mut request =
            TerminalSpawnRequest { preset: TerminalLaunchPreset::Fish, ..TerminalSpawnRequest::default() };
        assert_eq!(
            desktop::resolve_launch(&request, &tools).expect("fish").program,
            PathBuf::from("/bin/fish")
        );
        request.preset = TerminalLaunchPreset::Nushell;
        assert_eq!(desktop::resolve_launch(&request, &tools).expect("nu").program, PathBuf::from("/bin/nu"));
        request.preset = TerminalLaunchPreset::Herdr;
        let herdr = desktop::resolve_launch(&request, &tools).expect("herdr");
        assert_eq!(
            (herdr.program, herdr.args.first().expect("arg").as_str()),
            (PathBuf::from("/bin/herdr"), "--session")
        );
        request.preset = TerminalLaunchPreset::Zellij;
        assert_eq!(
            desktop::resolve_launch(&request, &tools).expect("zellij").program,
            PathBuf::from("/bin/zellij")
        );
        request.preset = TerminalLaunchPreset::Rex;
        assert_eq!(
            desktop::resolve_launch(&request, &tools).expect("rex").args.first().expect("arg"),
            "attach"
        );
    }

    /// # Panics
    /// Panics only when a test assertion fails.
    #[test]
    fn resolve_launch_selects_mux_and_direct_shell() {
        use std::path::PathBuf;
        let tools = discover::Discoveries {
            fish: None,
            nu: None,
            herdr: Some(PathBuf::from("/bin/herdr")),
            zellij: None,
            rex: None,
            kb: None,
        };
        let mut request = TerminalSpawnRequest {
            mux: TerminalMuxKind::Herdr,
            vault_root: "/vaults/Notes".into(),
            ..TerminalSpawnRequest::default()
        };
        let muxed = desktop::resolve_launch(&request, &tools).expect("mux herdr");
        assert_eq!(muxed.program, PathBuf::from("/bin/herdr"));
        assert_eq!(muxed.args.first().expect("arg"), "--session");
        assert!(muxed.args.get(1).expect("arg").starts_with("lapis-Notes-"), "{:?}", muxed.args);
        request.mux = TerminalMuxKind::None;
        request.shell = Some("/bin/sh".into());
        let direct = desktop::resolve_launch(&request, &tools).expect("direct shell");
        assert_eq!(direct.program, PathBuf::from("/bin/sh"));
        assert!(direct.args.is_empty());
    }

    #[test]
    /// # Panics
    /// Panics only when a test assertion fails.
    fn prepare_command_applies_args_cwd_and_sanitized_env() {
        let root = std::env::temp_dir().join(format!("lapis-term-prepare-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("temp root");
        let launch = desktop::Launch {
            program: std::path::PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "true".into()],
            engine: TerminalEngineKind::Alacritty,
        };
        let command = desktop::prepare_command(&launch, &root.display().to_string()).expect("command");
        let argv: Vec<String> = command.get_argv().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(argv, vec!["/bin/sh", "-c", "true"]);
        assert_eq!(command.get_cwd().map(std::ffi::OsString::as_os_str), Some(root.as_os_str()));
        assert_eq!(command.get_env("TERM").and_then(std::ffi::OsStr::to_str), Some("xterm-256color"));
        assert!(
            desktop::prepare_command(&launch, "/definitely/not/a/dir")
                .expect_err("bad cwd")
                .contains("not a directory")
        );
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    struct FlakyReader(std::vec::IntoIter<std::io::Result<&'static str>>);

    impl std::io::Read for FlakyReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let item = self.0.next().transpose()?;
            let data = item.unwrap_or("");
            let _ignored = buf.get_mut(..data.len()).map(|target| target.copy_from_slice(data.as_bytes()));
            Ok(data.len())
        }
    }

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn reader_loop_retries_interrupted_and_stops_on_other_errors() {
        use crate::terminal::alacritty::AlacrittyEngine;
        use crate::terminal::engine::TerminalEngine;
        use std::sync::{Arc, Mutex};
        let steps = vec![
            Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "retry")),
            Ok("in"),
            Err(std::io::Error::other("stop")),
            Ok("bad"),
            Ok(""),
        ];
        let reader: Box<dyn std::io::Read + Send> = Box::new(FlakyReader(steps.into_iter()));
        let engine: Arc<Mutex<Box<dyn TerminalEngine + Send>>> =
            Arc::new(Mutex::new(Box::new(AlacrittyEngine::new(8, 2, 10))));
        let writer: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(Box::new(Vec::new())));
        desktop::reader_loop(reader, &engine, &writer);
        let snapshot = engine.lock().expect("engine lock").snapshot();
        let text: String =
            snapshot.lines.first().expect("row").cells.iter().map(|cell| cell.text.as_str()).collect();
        assert!(text.contains("in"), "interrupted read retried: {text:?}");
        assert!(!text.contains("bad"), "non-interrupted error stops reader: {text:?}");
    }
    /// # Panics
    /// Panics only when a test assertion fails.
    #[test]
    fn ghostty_caps_worker_kitty_launch_and_tmpdir_helpers() {
        let ghostty = caps_for_engine(TerminalEngineKind::Ghostty);
        assert_eq!(ghostty.engine, TerminalEngineKind::Ghostty);
        assert!(
            ghostty.features.kitty_graphics && ghostty.features.kitty_keyboard && ghostty.features.osc7501
        );
        assert!(ghostty.mouse_sgr_pixels);
        let alacritty = caps_for_engine(TerminalEngineKind::Alacritty);
        assert!(!alacritty.features.kitty_graphics && !alacritty.mouse_sgr_pixels);
        let tmp = std::env::temp_dir();
        let worker = engine::make_worker(TerminalEngineKind::Alacritty, (80, 24, 10, 20), 100, &tmp)
            .expect("alacritty worker");
        assert_eq!(worker.engine_kind(), TerminalEngineKind::Alacritty);
        let error = engine::make_worker(TerminalEngineKind::Ghostty, (80, 24, 10, 20), 100, &tmp)
            .err()
            .expect("ghostty absent in unit build");
        assert!(error.to_lowercase().contains("ghostty"), "{error}");
        let launch =
            desktop::kitty_launch(Some(std::path::PathBuf::from("/bin/kb")), TerminalEngineKind::Ghostty)
                .expect("kitty launch");
        assert_eq!(launch.program, std::path::PathBuf::from("/bin/kb"));
        assert!(launch.args.is_empty() && launch.engine == TerminalEngineKind::Ghostty);
        assert!(
            desktop::kitty_launch(None, TerminalEngineKind::Ghostty).expect_err("kb missing").contains("kb")
        );
        assert!(
            desktop::kitty_launch(Some("/bin/kb".into()), TerminalEngineKind::Auto)
                .expect_err("ghostty absent")
                .contains("Ghostty")
        );
        let data = std::path::Path::new("/tmp/lapis-data");
        assert_eq!(discover::child_tmpdir(Some(data)), data.join("tmp"));
        let expected = std::fs::canonicalize(std::env::temp_dir()).unwrap_or_else(|_| std::env::temp_dir());
        assert_eq!(discover::child_tmpdir(None), expected);
    }
}

mod stub_tests {
    use super::*;

    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn stub_manager_returns_clear_errors_on_every_operation() {
        let mut manager = super::stub::TerminalRuntime::new();
        let request = TerminalSpawnRequest::default();
        assert_eq!(manager.spawn(&request).expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.write(TerminalId(1), b"x").expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.resize(TerminalId(1), 80, 24, 8, 16).expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.snapshot(TerminalId(1)).expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.close(TerminalId(1)).expect_err("stub"), DESKTOP_ONLY);
    }

    #[cfg(not(feature = "desktop"))]
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn non_desktop_manager_and_service_return_clear_errors() {
        let mut manager = TerminalManager::new();
        let request = TerminalSpawnRequest::default();
        assert_eq!(manager.spawn(&request).expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.write(TerminalId(1), b"x").expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.resize(TerminalId(1), 80, 24, 8, 16).expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.snapshot(TerminalId(1)).expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(manager.close(TerminalId(1)).expect_err("stub"), DESKTOP_ONLY);
        assert_eq!(caps_for_setting(TerminalEngineKind::Auto).expect_err("stub"), DESKTOP_ONLY);
    }
}
