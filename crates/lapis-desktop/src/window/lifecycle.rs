//! Graph acquisition and previews never run on the paint/input thread.
use super::*;
use std::sync::Arc;

pub(crate) struct OpenNote(pub String);
impl gpui_kit::EventEmitter<OpenNote> for Root {}

impl Root {
    pub(crate) fn new(
        vault: PathBuf,
        services: Option<Arc<dyn crate::services::WorkspaceServices>>,
        seed: Option<String>,
        graph_view: Option<crate::GraphView>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            vault,
            services,
            source: GraphSource::Notes,
            code: CodeState::default(),
            notes_stale: false,
            vault_pins: BTreeMap::new(),
            code_pins: BTreeMap::new(),
            graph_view,
            seed,
            snapshot: None,
            loading: false,
            load_epoch: 0,
            preview_epoch: 0,
            visible: false,
            scene: Scene::default(),
            error: None,
            selected: None,
            peek: None,
            filters: Filters::default(),
            typing: false,
            depth: 2,
            layout: Layout::Global,
            groups: vec![],
            sim: ForceSim::empty(),
            meter: Meter::default(),
            camera: Camera::default(),
            fit_zoom: 1.,
            hover: None,
            press: None,
            pins: BTreeMap::new(),
            origin: Rc::new(Cell::new((0., 0.))),
            board_px: Rc::new(Cell::new((0., 0.))),
            fitted_for: (0., 0.),
            draw_ms: Rc::new(Cell::new(0.)),
            skipped_tick: false,
            memory: None,
            layout_dirty: false,
            unfolding: None,
            unfolded: false,
            camera_held: false,
            camera_to: None,
            glide: None,
            folders: vec![],
            focus: cx.focus_handle(),
        }
    }
    pub(super) fn next_layout(&self) -> Layout {
        if self.services.is_some() && self.layout == Layout::Local {
            Layout::Global
        } else {
            self.layout.next()
        }
    }
    pub(crate) fn show(&mut self, seed: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.seed != seed;
        self.seed = seed;
        self.selected = self.seed.clone();
        for n in &mut self.scene.nodes {
            n.is_seed = Some(&n.id) == self.seed.as_ref();
        }
        self.visible = true;
        self.focus.focus(window, cx);
        if self.snapshot.is_none() || (changed && self.layout == Layout::Local) {
            self.reload(window, cx);
        }
        cx.notify();
    }
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
    }
    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) {
        self.visible = false;
        self.press = None;
        self.hover = None;
        self.preview_epoch += 1;
        self.load_epoch += 1;
        (self.unfolding, self.unfolded) = (None, false);
        // A slide cut short lands at once, so the next show draws the real layout.
        if self.glide.take().is_some() {
            graph_data::sync_positions(&mut self.scene, &self.sim);
        }
        if self.loading {
            self.snapshot = None;
        }
        self.loading = false;
        self.meter.idle();
        cx.notify();
    }
    pub(crate) fn invalidate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source == GraphSource::Code {
            self.notes_stale = true;
            return;
        }
        self.snapshot = None;
        if self.visible {
            self.reload(window, cx);
        }
    }
    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source == GraphSource::Code {
            self.reload_code(window, cx);
            return;
        }
        self.load_epoch += 1;
        let epoch = self.load_epoch;
        self.loading = true;
        self.error = None;
        self.press = None;
        self.hover = None;
        self.preview_epoch += 1;
        self.peek = None;
        let (services, vault, cached) = (self.services.clone(), self.vault.clone(), self.snapshot.clone());
        let slot = std::sync::Arc::new(std::sync::Mutex::new(graph_data::Unfolding::default()));
        (self.unfolding, self.unfolded, self.camera_held) = (Some(slot.clone()), false, false);
        (self.glide, self.camera_to) = (None, None);
        let (seed, layout, depth) = (self.seed.clone().unwrap_or_default(), self.layout, self.depth);
        let self_graph_view = self.graph_view.clone();
        // The whole-vault map starts from where it last rested: in this session
        // from the board itself, on a fresh launch from the cache directory.
        let remembered = self.memory.clone();
        let task = cx.background_executor().spawn(async move {
            // One acquisition for every layout, so the rings cannot miss the
            // hook and the cache never holds a hook's output.
            let raw = match cached {
                Some(snapshot) => snapshot,
                None => Arc::new(match services {
                    Some(service) => service.graph_snapshot()?,
                    None => lapis_lattice::Engine::open(&vault)
                        .and_then(|e| e.graph_snapshot())
                        .map_err(|e| e.to_string())?,
                }),
            };
            if layout == Layout::Local && seed.is_empty() {
                return Err("Open a note to choose the center of the local graph".to_string());
            }
            // The hook runs once per load, on the raw snapshot and never on its
            // own output: the cache keeps the raw graph, so a hook that stops
            // hiding, or fails, shows the unfiltered graph next time.
            let (raw, drawn, edits, view_line) = crate::load_view(raw, self_graph_view.as_ref());
            // Settle off-thread, publishing as it goes so the board can show the graph
            // unfolding. Subsequent dragging uses the existing live simulation.
            let from_disk = match (layout, &remembered) {
                (Layout::Global, None) => crate::graph_memory::load(&vault).map(Arc::new),
                _ => None,
            };
            let memory = if layout == Layout::Global { remembered.or(from_disk.clone()) } else { None };
            let laid = match layout {
                // The rings lay out an ego scene, not a snapshot: the same edits
                // are applied to that scene, so hidden nodes leave the ring too.
                Layout::Rings => match graph_data::scene_for(&vault, &seed, 2, false) {
                    Ok(base) => {
                        graph_data::Laid { scene: crate::edit_scene(&base, &edits), sim: ForceSim::empty() }
                    }
                    Err(error) => return Err(error),
                },
                Layout::Local | Layout::Global => {
                    let scene = if layout == Layout::Local {
                        graph_data::within(&drawn, &seed, depth)
                    } else {
                        drawn.clone()
                    };
                    graph_data::lay_out_remembered(
                        &scene,
                        &seed,
                        graph_data::SETTLE_TICKS,
                        memory.as_deref(),
                        &mut |u| {
                            if let Ok(mut latest) = slot.lock() {
                                u.into_slot(&mut latest);
                            }
                        },
                    )
                }
            };
            Ok((Some(raw), laid, from_disk, view_line))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.load_epoch != epoch || !this.visible {
                    return;
                }
                this.loading = false;
                match result {
                    Ok((snapshot, laid, from_disk, view_line)) => {
                        // Pins dropped in an earlier session come back with the map.
                        if let Some(memory) = &from_disk
                            && this.pins.is_empty()
                        {
                            this.pins = memory.pins.clone();
                        }
                        this.snapshot = snapshot;
                        this.adopt(laid);
                        this.remember(cx);
                        // A hook failure is one line; the graph above is unfiltered.
                        this.error = view_line;
                    }
                    Err(error) => {
                        this.error = Some(graph_data::vault_relative(&this.vault, error));
                        (this.unfolding, this.unfolded) = (None, false);
                    }
                }
                cx.notify();
                window.refresh();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn preview(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.source == GraphSource::Code {
            self.preview_code(id, window, cx);
            return;
        }
        self.preview_epoch += 1;
        let epoch = self.preview_epoch;
        self.peek = None;
        let Some(id) = id else { return };
        if id.starts_with("dangling:") {
            let note = id.trim_start_matches("dangling:").to_string();
            self.peek = Some((note, "Unresolved link; no note to open".into()));
            return;
        }
        self.peek = Some((id.clone(), "Loading preview…".into()));
        let services = self.services.clone();
        let vault = self.vault.clone();
        let task = cx.background_executor().spawn(async move {
            let text = match services {
                Some(service) => service.graph_preview(&id),
                None => graph_data::peek(&vault, &id, 600),
            };
            let text = text.unwrap_or_else(|e| {
                format!("Preview unavailable: {}", graph_data::vault_relative(&vault, e))
            });
            (id, text)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.preview_epoch != epoch || !this.visible {
                    return;
                }
                this.peek = Some(result);
                cx.notify();
                window.refresh();
            });
        })
        .detach();
    }
    pub(crate) fn open_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.source == GraphSource::Code {
            self.activate_code(id, window, cx);
            return;
        }
        if self.loading || self.error.is_some() {
            return;
        }
        self.selected = Some(id.into());
        self.preview(Some(id.into()), window, cx);
        if !id.starts_with("dangling:") {
            if self.services.is_some() {
                cx.emit(OpenNote(id.into()));
            } else {
                let changed = self.seed.as_deref() != Some(id);
                self.seed = Some(id.into());
                if changed && self.layout == Layout::Local {
                    self.reload(window, cx);
                }
            }
        }
        cx.notify();
    }
}
