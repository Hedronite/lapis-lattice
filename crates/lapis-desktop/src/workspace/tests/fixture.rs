use super::*;
use crate::services::{
    FileEntry, NuInstallResult, SearchPage, TerminalCaps, TerminalFeatureCaps, TerminalSpawnRequest,
};

type WriteLog = Mutex<Vec<(TerminalId, Vec<u8>)>>;
type ResizeLog = Mutex<Vec<(TerminalId, u16, u16, u16, u16)>>;

pub(super) struct TerminalFixture {
    pub(super) spawn_calls: Mutex<Vec<TerminalSpawnRequest>>,
    pub(super) write_calls: WriteLog,
    pub(super) resize_calls: ResizeLog,
    pub(super) close_calls: Mutex<Vec<TerminalId>>,
    pub(super) snapshot: Mutex<TerminalSnapshot>,
    pub(super) caps: Mutex<TerminalCaps>,
    pub(super) spawn_error: Mutex<Option<String>>,
    pub(super) snapshot_error: Mutex<Option<String>>,
    pub(super) install_error: AtomicBool,
    pub(super) install_calls: AtomicUsize,
    pub(super) snapshot_calls: AtomicUsize,
    pub(super) next_id: AtomicU64,
}

impl TerminalFixture {
    pub(super) fn new() -> Self {
        Self {
            spawn_calls: Mutex::new(Vec::new()),
            write_calls: Mutex::new(Vec::new()),
            resize_calls: Mutex::new(Vec::new()),
            close_calls: Mutex::new(Vec::new()),
            snapshot: Mutex::new(default_snapshot()),
            caps: Mutex::new(TerminalCaps {
                engine: TerminalEngineKind::Alacritty,
                features: TerminalFeatureCaps { kitty_graphics: true, kitty_keyboard: true, osc7501: true },
                mouse_sgr_pixels: false,
                max_sessions: 4,
            }),
            spawn_error: Mutex::new(None),
            snapshot_error: Mutex::new(None),
            install_error: AtomicBool::new(false),
            install_calls: AtomicUsize::new(0),
            snapshot_calls: AtomicUsize::new(0),
            next_id: AtomicU64::new(1),
        }
    }

    pub(super) fn set_snapshot(&self, snapshot: TerminalSnapshot) {
        if let Ok(mut guard) = self.snapshot.lock() {
            *guard = snapshot;
        }
    }

    pub(super) fn writes(&self) -> Vec<(TerminalId, Vec<u8>)> {
        self.write_calls.lock().map(|guard| guard.clone()).unwrap_or_default()
    }

    pub(super) fn last_write(&self) -> Option<Vec<u8>> {
        self.write_calls.lock().ok().and_then(|guard| guard.last().map(|(_, bytes)| bytes.clone()))
    }
}

impl WorkspaceServices for TerminalFixture {
    fn directory(&self, _: &str) -> Result<Vec<FileEntry>, String> {
        Ok(Vec::new())
    }

    fn read(&self, path: &str) -> Result<Document, String> {
        if path == "missing.md" {
            return Err("Fixture missing file".into());
        }
        let text = "one two\nsecond\n";
        Ok(Document {
            path: path.into(),
            title: "Fixture".into(),
            kind: FileKind::Markdown,
            text: text.into(),
            original: text.into(),
            properties: serde_json::json!({"custom": "keep", "count": 2}),
            readonly: false,
        })
    }

    fn save(&self, document: &Document, text: &str) -> Result<Document, String> {
        let mut out = document.clone();
        out.text = text.into();
        out.original = text.into();
        Ok(out)
    }

    fn save_copy(&self, document: &Document, text: &str) -> Result<Document, String> {
        self.save(document, text)
    }

    fn search(&self, _: &str) -> Result<SearchPage, String> {
        Err("offline fixture".into())
    }

    fn reindex(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn build_index(&self) -> Result<u64, String> {
        Ok(1)
    }

    fn terminal_caps(&self) -> Result<TerminalCaps, String> {
        self.caps.lock().map(|guard| *guard).map_err(|_| "caps lock poisoned".to_string())
    }

    fn terminal_spawn(&self, request: &TerminalSpawnRequest) -> Result<TerminalId, String> {
        if let Ok(mut calls) = self.spawn_calls.lock() {
            calls.push(request.clone());
        }
        if let Some(error) = self.spawn_error.lock().ok().and_then(|guard| guard.clone()) {
            return Err(error);
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        Ok(TerminalId(id))
    }

    fn terminal_write(&self, id: TerminalId, bytes: &[u8]) -> Result<(), String> {
        self.write_calls.lock().map_err(|_| "write log poisoned".to_string())?.push((id, bytes.to_vec()));
        Ok(())
    }

    fn terminal_resize(
        &self,
        id: TerminalId,
        cols: u16,
        rows: u16,
        cell_w: u16,
        cell_h: u16,
    ) -> Result<(), String> {
        self.resize_calls
            .lock()
            .map_err(|_| "resize log poisoned".to_string())?
            .push((id, cols, rows, cell_w, cell_h));
        Ok(())
    }

    fn terminal_snapshot(&self, id: TerminalId) -> Result<TerminalSnapshot, String> {
        self.snapshot_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.snapshot_error.lock().ok().and_then(|guard| guard.clone()) {
            return Err(error);
        }
        let mut snapshot = self.snapshot.lock().map_err(|_| "snapshot lock poisoned".to_string())?.clone();
        snapshot.id = id;
        Ok(snapshot)
    }

    fn terminal_close(&self, id: TerminalId) -> Result<(), String> {
        self.close_calls.lock().map_err(|_| "close log poisoned".to_string())?.push(id);
        Ok(())
    }

    fn terminal_install_nu(&self) -> Result<NuInstallResult, String> {
        self.install_calls.fetch_add(1, Ordering::SeqCst);
        if self.install_error.load(Ordering::SeqCst) {
            return Err("fixture install failed".into());
        }
        Ok(NuInstallResult {
            path: "/tmp/lapis/bin/nu".into(),
            version: "0.118.0".into(),
            sha256: "c5068c9e".into(),
            signed: true,
        })
    }
}

pub(super) fn cell(text: &str) -> TerminalCell {
    TerminalCell {
        text: text.into(),
        foreground: TerminalColor::new(230, 230, 230),
        background: TerminalColor::new(10, 10, 10),
        font: TerminalFont::default(),
        decor: TerminalDecor::default(),
        layout: TerminalCellLayout::default(),
    }
}

pub(super) fn default_snapshot() -> TerminalSnapshot {
    TerminalSnapshot {
        id: TerminalId(0),
        revision: 1,
        engine: TerminalEngineKind::Alacritty,
        cols: 3,
        rows: 2,
        lines: vec![
            TerminalRow { cells: vec![cell("a"), cell("b"), cell("c")], wrapped: false },
            TerminalRow { cells: vec![cell("d"), cell("e"), cell("f")], wrapped: false },
        ],
        cursor: TerminalCursor { col: 1, row: 0, visible: true, shape: TerminalCursorShape::Block },
        default_foreground: TerminalColor::new(230, 230, 230),
        default_background: TerminalColor::new(10, 10, 10),
        palette: vec![TerminalColor::new(1, 2, 3)],
        modes: TerminalModes::default(),
        osc7501: None,
        graphics: Vec::new(),
        scrollback_lines: 0,
    }
}

pub(super) fn graphic(
    image_id: u32,
    generation: u64,
    width: u32,
    height: u32,
    bytes: usize,
) -> TerminalGraphic {
    TerminalGraphic {
        image_id,
        placement_id: 1,
        layer: TerminalGraphicLayer::AboveText,
        z_index: 0,
        viewport_col: 0,
        viewport_row: 0,
        grid_cols: 1,
        grid_rows: 1,
        cell_offset_x: 0,
        cell_offset_y: 0,
        pixel_width: width,
        pixel_height: height,
        source_x: 0,
        source_y: 0,
        source_width: width,
        source_height: height,
        width,
        height,
        generation,
        bgra: vec![7; bytes],
    }
}

pub(super) fn setup(cx: &mut TestAppContext, fixture: &Arc<TerminalFixture>) -> WindowHandle<Workspace> {
    cx.update(|cx| {
        gpui_kit::base::init(cx);
        init_workspace(cx);
        gpui_omarchy::Theme::tokyo_night().apply(cx);
    });
    let cloned = Arc::<TerminalFixture>::clone(fixture);
    let services: Arc<dyn WorkspaceServices> = cloned;
    let handle = cx.add_window(move |window, cx| Workspace::new(services, window, cx));
    let _update = handle.update(cx, |this, window, cx| {
        this.vault_root = PathBuf::from("/vault");
        this.open_file("fixture.md".into(), window, cx);
    });
    cx.run_until_parked();
    handle
}

pub(super) fn open_drawer(
    handle: WindowHandle<Workspace>,
    cx: &mut TestAppContext,
) -> Option<Entity<TerminalView>> {
    let _open = handle.update(cx, |this, window, cx| this.toggle_terminal_drawer(window, cx));
    cx.run_until_parked();
    handle.read_with(cx, |this, _| this.terminal.tabs.clone()).ok()?.into_iter().next()
}

pub(super) fn command_entry(id: &str) -> Option<menu::Entry> {
    menu::command_entries().into_iter().find(|entry| entry.id == id)
}

pub(super) fn run_command(handle: WindowHandle<Workspace>, cx: &mut TestAppContext, id: &str) -> bool {
    let Some(entry) = command_entry(id) else { return false };
    let result = handle.update(cx, |this, window, cx| this.run_command_entry(&entry, window, cx));
    cx.run_until_parked();
    result.is_ok()
}

pub(super) fn advance_poll(cx: &mut TestAppContext) {
    cx.executor().advance_clock(std::time::Duration::from_millis(60));
    cx.run_until_parked();
}
