//! GPUI glue for the live code-graph source. All pure decisions live in
//! `crate::code_view`; this module turns them into background loads and elements.
#[cfg(test)]
use super::Layout;
use super::Root;
use super::render::{chip, panel, rule};
use crate::code_view::{self, DASHED_LEGEND, GraphSource, repo_label, request_for, select_repo};
use crate::graph_data;
use crate::scene::{Filters, Scene};
use crate::services::{CodeGranularity, CodeGraphReply, CodeGraphRequest, CodeRepo};
use crate::sim::ForceSim;
use gpui_kit::{
    Context, Hsla, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    TestSupportExt, Window, div, px,
};
#[cfg(test)]
use gpui_kit::{Pixels, Point};
use gpui_omarchy::IconName;
#[cfg(test)]
use std::collections::BTreeMap;

impl Root {
    #[cfg(test)]
    pub(crate) fn graph_source(&self) -> GraphSource {
        self.source
    }
    #[cfg(test)]
    pub(crate) fn code_state(&self) -> &code_view::CodeState {
        &self.code
    }
    #[cfg(test)]
    pub(crate) fn graph_load_epoch(&self) -> u64 {
        self.load_epoch
    }
    #[cfg(test)]
    pub(crate) fn graph_preview_epoch(&self) -> u64 {
        self.preview_epoch
    }
    #[cfg(test)]
    pub(crate) fn vault_pins(&self) -> &BTreeMap<String, [f32; 2]> {
        if self.source == GraphSource::Code { &self.vault_pins } else { &self.pins }
    }
    #[cfg(test)]
    pub(crate) fn code_pins(&self) -> &BTreeMap<String, [f32; 2]> {
        if self.source == GraphSource::Code { &self.pins } else { &self.code_pins }
    }
    #[cfg(test)]
    pub(crate) fn graph_peek(&self) -> Option<&(String, String)> {
        self.peek.as_ref()
    }
    #[cfg(test)]
    pub(crate) fn graph_error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    #[cfg(test)]
    pub(crate) fn graph_scene(&self) -> &Scene {
        &self.scene
    }
    #[cfg(test)]
    pub(crate) fn summary_line_for_test(&self) -> String {
        let seen = self.visible();
        self.board_summary(&seen).0
    }
    #[cfg(test)]
    pub(crate) fn hud_line_for_test(&self) -> String {
        code_view::code_hud(&self.code).line()
    }
    #[cfg(test)]
    pub(crate) fn notes_stale_for_test(&self) -> bool {
        self.notes_stale
    }
    #[cfg(test)]
    pub(crate) fn memory_present_for_test(&self) -> bool {
        self.memory.is_some()
    }
    #[cfg(test)]
    pub(crate) fn set_loading_for_test(&mut self, loading: bool) {
        self.loading = loading;
    }
    #[cfg(test)]
    pub(crate) fn set_unfolded_for_test(&mut self, unfolded: bool) {
        self.unfolded = unfolded;
    }
    #[cfg(test)]
    pub(crate) fn set_error_for_test(&mut self, error: Option<String>) {
        self.error = error;
    }
    #[cfg(test)]
    pub(crate) fn set_query_for_test(&mut self, query: &str) {
        self.filters.query = query.to_owned();
    }
    #[cfg(test)]
    pub(crate) fn mark_layout_dirty_for_test(&mut self) {
        self.layout_dirty = true;
    }
    #[cfg(test)]
    pub(crate) fn layout_dirty_for_test(&self) -> bool {
        self.layout_dirty
    }
    #[cfg(test)]
    pub(crate) fn set_local_layout_for_test(&mut self) {
        self.layout = Layout::Local;
    }
    #[cfg(test)]
    pub(crate) fn seed_for_test(&self) -> Option<&str> {
        self.seed.as_deref()
    }
    #[cfg(test)]
    pub(crate) fn pin_active_for_test(&mut self, id: &str, xy: [f32; 2]) {
        self.pins.insert(id.to_owned(), xy);
    }
    #[cfg(test)]
    pub(crate) fn preview_for_test(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.preview(id, window, cx);
    }
    #[cfg(test)]
    pub(crate) fn node_screen_point_for_test(&self, id: &str) -> Option<Point<Pixels>> {
        let index = self.scene.index_of(id)?;
        let node = self.scene.nodes.get(index)?;
        let screen = self.camera.to_screen([node.x, node.y], self.board());
        let (ox, oy) = self.origin.get();
        Some(Point { x: px(screen[0] + ox), y: px(screen[1] + oy) })
    }

    fn clear_code_view(&mut self) {
        self.scene = Scene::default();
        self.sim = ForceSim::empty();
        self.snapshot = None;
        self.selected = None;
        self.hover = None;
        self.peek = None;
        self.error = None;
        self.unfolding = None;
        self.unfolded = false;
        self.glide = None;
        self.camera_to = None;
        self.folders.clear();
        self.loading = false;
    }

    pub(crate) fn switch_source(
        &mut self,
        source: GraphSource,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.source == source {
            return;
        }
        self.load_epoch += 1;
        self.preview_epoch += 1;
        self.source = source;
        self.clear_code_view();
        self.press = None;
        self.meter.idle();
        self.swap_pins(source);
        if source == GraphSource::Code {
            self.enter_code(window, cx);
        } else {
            self.notes_stale = false;
            self.reload(window, cx);
        }
        cx.notify();
    }

    fn swap_pins(&mut self, source: GraphSource) {
        if source == GraphSource::Code {
            self.vault_pins = std::mem::take(&mut self.pins);
            self.pins = std::mem::take(&mut self.code_pins);
        } else {
            self.code_pins = std::mem::take(&mut self.pins);
            self.pins = std::mem::take(&mut self.vault_pins);
        }
    }

    fn enter_code(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.code.clear_errors();
        if !self.code.loaded {
            self.load_code_repos(window, cx);
        } else if self.code.repos.is_empty() {
            cx.notify();
        } else {
            self.load_code_graph(window, cx);
        }
    }

    pub(crate) fn refresh_code(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.code.clear_errors();
        self.load_code_repos(window, cx);
    }

    fn arm_code_load(&mut self) -> u64 {
        self.load_epoch += 1;
        let epoch = self.load_epoch;
        self.loading = true;
        self.press = None;
        self.hover = None;
        self.preview_epoch += 1;
        self.peek = None;
        epoch
    }

    fn apply_code_repos(
        &mut self,
        result: Result<Vec<CodeRepo>, String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.loading = false;
        match result {
            Ok(repos) if !repos.is_empty() => self.adopt_code_repos(repos, window, cx),
            Ok(_) => self.clear_code_repos(None, cx),
            Err(error) => self.clear_code_repos(Some(error), cx),
        }
        window.refresh();
    }

    fn adopt_code_repos(&mut self, repos: Vec<CodeRepo>, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.code.loaded = true;
        self.code.repos = repos;
        let keep = self.code.active.and_then(|index| self.code.repos.get(index)).map(|repo| repo.key.clone());
        let index = keep.and_then(|key| self.code.repos.iter().position(|repo| repo.key == key)).unwrap_or(0);
        select_repo(&mut self.code, index);
        self.load_code_graph(window, cx);
    }

    fn clear_code_repos(&mut self, error: Option<String>, cx: &mut Context<'_, Self>) {
        self.code.loaded = true;
        self.code.repos = Vec::new();
        self.code.active = None;
        self.code.repos_error = error;
        self.clear_code_view();
        cx.notify();
    }

    fn load_code_repos(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let epoch = self.arm_code_load();
        self.error = None;
        self.code.repos_error = None;
        self.code.graph_error = None;
        let services = self.services.clone();
        let task = cx.background_executor().spawn(async move {
            match services {
                Some(service) => service.code_repos(),
                None => Err("Code graph is unavailable in this service".into()),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            drop(this.update_in(cx, |this, window, cx| {
                if this.load_epoch != epoch {
                    return;
                }
                this.apply_code_repos(result, window, cx);
            }));
        })
        .detach();
        cx.notify();
    }

    pub(super) fn reload_code(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.code.loaded {
            self.load_code_repos(window, cx);
        } else if self.code.repos.is_empty() {
            self.clear_code_view();
            cx.notify();
        } else {
            self.load_code_graph(window, cx);
        }
    }
    #[cfg(test)]
    pub(crate) fn reload_code_for_test(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.reload_code(window, cx);
    }

    fn take_code_graph_request(&mut self, cx: &mut Context<'_, Self>) -> Option<CodeGraphRequest> {
        self.code.graph_error = None;
        self.error = None;
        if let Some(request) = request_for(&self.code) {
            return Some(request);
        }
        self.clear_code_view();
        cx.notify();
        None
    }

    fn begin_code_graph_sim(&mut self) -> std::sync::Arc<std::sync::Mutex<graph_data::Unfolding>> {
        let slot = std::sync::Arc::new(std::sync::Mutex::new(graph_data::Unfolding::default()));
        (self.unfolding, self.unfolded, self.camera_held) =
            (Some(std::sync::Arc::clone(&slot)), false, false);
        (self.glide, self.camera_to) = (None, None);
        slot
    }

    fn apply_code_graph_result(
        &mut self,
        result: Result<(CodeGraphReply, graph_data::Laid, Option<String>), String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.loading = false;
        match result {
            Ok((reply, laid, view_line)) => {
                code_view::record_reply(&mut self.code, &reply);
                self.snapshot = Some(std::sync::Arc::new(reply.snapshot));
                self.adopt(laid);
                self.remember(cx);
                self.error = view_line;
            }
            Err(error) => {
                self.code.graph_error = Some(error);
                self.clear_code_view();
            }
        }
        cx.notify();
        window.refresh();
    }

    fn load_code_graph(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(request) = self.take_code_graph_request(cx) else {
            return;
        };
        let epoch = self.arm_code_load();
        self.selected = None;
        let slot = self.begin_code_graph_sim();
        let drilldown_file = self.code.drilldown_file.clone();
        let hook = self.graph_view.clone();
        let services = self.services.clone();
        let task = cx.background_executor().spawn(async move {
            let mut reply = match services {
                Some(service) => service.code_graph(&request),
                None => Err("Code graph is unavailable in this service".into()),
            }?;
            if let Some(file) = drilldown_file {
                reply.snapshot = code_view::drilldown_snapshot(&reply.snapshot, &file);
            }
            let raw = std::sync::Arc::new(reply.snapshot.clone());
            let (_raw, drawn, _edits, view_line) = crate::load_view(raw, hook.as_ref());
            let laid = graph_data::lay_out_remembered(&drawn, "", graph_data::SETTLE_TICKS, None, &mut |u| {
                if let Ok(mut latest) = slot.lock() {
                    u.into_slot(&mut latest);
                }
            });
            Ok::<_, String>((reply, laid, view_line))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            drop(this.update_in(cx, |this, window, cx| {
                if this.load_epoch != epoch {
                    return;
                }
                this.apply_code_graph_result(result, window, cx);
            }));
        })
        .detach();
        cx.notify();
    }

    pub(super) fn activate_code(&mut self, id: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(node) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.nodes.iter().find(|node| node.id == id).cloned())
        else {
            return;
        };
        code_view::focus_node(&mut self.code, &node);
        self.load_code_graph(window, cx);
        self.selected = Some(id.to_owned());
        self.preview(Some(id.to_owned()), window, cx);
        cx.notify();
    }

    pub(super) fn preview_code(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.preview_epoch += 1;
        let epoch = self.preview_epoch;
        self.peek = None;
        let Some(id) = id else { return };
        let Some(snapshot) = self.snapshot.clone() else { return };
        let Some(node) = snapshot.nodes.iter().find(|node| node.id == id).cloned() else { return };
        if code_view::is_file_node(&node) {
            let text = code_view::file_preview(&snapshot, &id);
            let path = node.path.unwrap_or(id);
            self.peek = Some((path, text));
            return;
        }
        self.peek = Some((id.clone(), "Loading preview…".into()));
        let repo = self.code.active_repo().map(|repo| repo.key.clone());
        let services = self.services.clone();
        let task = cx.background_executor().spawn(async move {
            let result = match (services, repo) {
                (Some(service), Some(repo)) => service.code_preview(&repo, &id),
                _ => Err("Code preview is unavailable in this service".into()),
            };
            let text = result.unwrap_or_else(|error| format!("Preview unavailable: {error}"));
            (id, text)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            drop(this.update_in(cx, |this, window, cx| {
                if this.preview_epoch != epoch {
                    return;
                }
                this.peek = Some(result);
                cx.notify();
                window.refresh();
            }));
        })
        .detach();
    }

    pub(crate) fn code_cycle_repo_action(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if code_view::cycle_repo(&mut self.code) {
            self.load_code_graph(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn code_granularity_action(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.code.granularity == CodeGranularity::Files && self.code.focus.is_some() {
            drop(code_view::inspect_symbols(&mut self.code));
        } else {
            code_view::toggle_granularity(&mut self.code);
        }
        self.load_code_graph(window, cx);
        cx.notify();
    }

    pub(crate) fn code_depth_action(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        code_view::cycle_depth(&mut self.code);
        self.load_code_graph(window, cx);
        cx.notify();
    }

    pub(crate) fn code_clear_focus_action(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        code_view::clear_focus(&mut self.code);
        self.load_code_graph(window, cx);
        cx.notify();
    }

    pub(crate) fn code_inspect_action(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if code_view::inspect_symbols(&mut self.code).is_some() {
            self.load_code_graph(window, cx);
        }
        cx.notify();
    }

    pub(super) fn toolbar_for(
        &self,
        theme: &gpui_omarchy::Theme,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        if self.source == GraphSource::Code {
            self.code_toolbar(theme, cx).into_any_element()
        } else {
            self.toolbar(theme, cx).into_any_element()
        }
    }

    pub(super) fn legend_for(
        &self,
        summary: String,
        quiet: bool,
        theme: &gpui_omarchy::Theme,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        if self.source == GraphSource::Code {
            self.code_legend(summary, quiet, theme, cx).into_any_element()
        } else {
            self.legend(summary, quiet, theme, cx).into_any_element()
        }
    }

    pub(super) fn preview_card_for(&self, theme: &gpui_omarchy::Theme) -> gpui_kit::AnyElement {
        if self.source == GraphSource::Code {
            self.code_preview_card(theme).into_any_element()
        } else {
            self.preview_card(theme).into_any_element()
        }
    }

    pub(super) fn board_summary(&self, seen: &Scene) -> (String, bool) {
        if self.source == GraphSource::Code { self.code_summary(seen) } else { self.notes_summary(seen) }
    }

    fn notes_loading_summary(&self) -> Option<(String, bool)> {
        if !self.loading {
            return None;
        }
        if self.unfolded {
            Some((
                format!("Laying out {} notes · {} links…", self.scene.nodes.len(), self.scene.edges.len()),
                false,
            ))
        } else {
            Some(("Loading graph… Notes remain available.".to_string(), true))
        }
    }

    fn notes_problem_summary(&self, seen: &Scene) -> Option<(String, bool)> {
        if let Some(error) = &self.error {
            return Some((format!("Graph unavailable: {error}"), true));
        }
        if self.scene.nodes.is_empty() {
            return Some(("No indexed notes. Build the index from Find, then Refresh graph.".into(), true));
        }
        if seen.nodes.is_empty() {
            return Some(("No nodes match these filters. Reset filters to show the graph.".into(), true));
        }
        None
    }

    fn notes_summary(&self, seen: &Scene) -> (String, bool) {
        if let Some(summary) = self.notes_loading_summary() {
            return summary;
        }
        if let Some(summary) = self.notes_problem_summary(seen) {
            return summary;
        }
        let partial = if self.scene.truncated { " · partial snapshot" } else { "" };
        (
            format!(
                "{} of {} notes · {} links{}",
                seen.nodes.len(),
                self.scene.nodes.len(),
                seen.edges.len(),
                partial
            ),
            false,
        )
    }

    pub(super) fn code_summary(&self, seen: &Scene) -> (String, bool) {
        let input = code_view::SummaryInput {
            loading: self.loading,
            unfolded: self.unfolded,
            hook_error: self.error.as_deref(),
            shown: seen.nodes.len(),
            total: self.scene.nodes.len(),
            edges: seen.edges.len(),
        };
        code_view::code_summary(&self.code, &input)
    }

    pub(super) fn source_chips(
        &self,
        theme: &gpui_omarchy::Theme,
        cx: &mut Context<'_, Self>,
    ) -> [gpui_kit::AnyElement; 2] {
        let notes = chip("f-source-notes", None, "Notes".into(), self.source == GraphSource::Notes, theme)
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_source(GraphSource::Notes, window, cx);
            }))
            .test_support()
            .into_any_element();
        let code = chip("f-source-code", None, "Code".into(), self.source == GraphSource::Code, theme)
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_source(GraphSource::Code, window, cx);
            }))
            .test_support()
            .into_any_element();
        [notes, code]
    }

    fn code_query_label(&self) -> String {
        if self.typing {
            format!("{}▏", self.filters.query)
        } else if self.filters.query.is_empty() {
            "Filter code  /".to_string()
        } else {
            self.filters.query.clone()
        }
    }

    fn code_toolbar_left(&self, theme: &gpui_omarchy::Theme, cx: &mut Context<'_, Self>) -> gpui_kit::Div {
        let query = self.code_query_label();
        let repo = self.code.active_repo().map(repo_label).unwrap_or_else(|| "No repository".into());
        let granularity = match self.code.granularity {
            CodeGranularity::Files => "Files",
            CodeGranularity::Symbols => "Symbols",
        };
        let [notes, code] = self.source_chips(theme, cx);
        let left = panel(theme)
            .child(notes)
            .child(code)
            .child(rule(theme))
            .child(
                chip("f-query", Some(IconName::Search), query, self.typing, theme)
                    .min_w(px(150.))
                    .border_1()
                    .border_color(if self.typing { theme.accent.opacity(0.6) } else { theme.border })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.typing = !this.typing;
                        cx.notify();
                    }))
                    .test_support(),
            )
            .child(rule(theme))
            .child(
                chip("f-repo", Some(IconName::Network), repo, false, theme)
                    .on_click(cx.listener(|this, _, window, cx| this.code_cycle_repo_action(window, cx)))
                    .test_support(),
            )
            .child(
                chip("f-granularity", None, granularity.into(), false, theme)
                    .on_click(cx.listener(|this, _, window, cx| this.code_granularity_action(window, cx)))
                    .test_support(),
            );
        let left = self.code_focus_chips(left, theme, cx);
        self.code_inspect_chip(left, theme, cx)
    }

    fn code_focus_chips(
        &self,
        mut left: gpui_kit::Div,
        theme: &gpui_omarchy::Theme,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::Div {
        if self.code.focus.is_some() || self.code.drilldown_file.is_some() {
            left = left
                .child(
                    chip("f-code-depth", None, format!("Depth {}", self.code.depth), false, theme)
                        .on_click(cx.listener(|this, _, window, cx| this.code_depth_action(window, cx)))
                        .test_support(),
                )
                .child(
                    chip("f-clear-focus", None, "Clear focus".into(), false, theme)
                        .on_click(cx.listener(|this, _, window, cx| this.code_clear_focus_action(window, cx)))
                        .test_support(),
                );
        }
        left
    }

    fn code_inspect_chip(
        &self,
        mut left: gpui_kit::Div,
        theme: &gpui_omarchy::Theme,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::Div {
        if self.code.granularity == CodeGranularity::Files && self.code.focus.is_some() {
            left = left.child(
                chip("f-inspect-symbols", None, "Inspect symbols".into(), false, theme)
                    .on_click(cx.listener(|this, _, window, cx| this.code_inspect_action(window, cx)))
                    .test_support(),
            );
        }
        left
    }

    fn code_toolbar_right(&self, theme: &gpui_omarchy::Theme, cx: &mut Context<'_, Self>) -> gpui_kit::Div {
        let zoom = format!("{:.0}%", self.camera.zoom / self.fit_zoom.max(f32::EPSILON) * 100.0);
        panel(theme)
            .child(
                chip("f-zoom", Some(IconName::Maximize), zoom, false, theme)
                    .aria_label("Fit the graph")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let board = this.board();
                        this.camera.fit(&this.scene, board);
                        this.fit_zoom = this.camera.zoom;
                        cx.notify();
                    }))
                    .test_support(),
            )
            .child(
                chip("graph-refresh", Some(IconName::RotateCw), "Refresh".into(), false, theme)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.refresh_code(window, cx);
                    }))
                    .test_support(),
            )
            .child(
                chip("graph-reset", None, "Reset".into(), false, theme)
                    .aria_label("Reset filters")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filters = Filters::default();
                        this.typing = false;
                        cx.notify();
                    }))
                    .test_support(),
            )
    }

    pub(super) fn code_toolbar(
        &self,
        theme: &gpui_omarchy::Theme,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::Div {
        let left = self.code_toolbar_left(theme, cx);
        let right = self.code_toolbar_right(theme, cx);
        div()
            .absolute()
            .top(px(12.))
            .left(px(12.))
            .right(px(12.))
            .flex()
            .items_start()
            .justify_between()
            .gap_2()
            .child(left.flex_wrap())
            .child(right)
    }

    pub(super) fn code_legend(
        &self,
        summary: String,
        quiet: bool,
        theme: &gpui_omarchy::Theme,
        _cx: &mut Context<'_, Self>,
    ) -> gpui_kit::Div {
        let mut card = self.code_legend_card(summary, theme);
        if let Some(hud) = self.code_legend_hud(theme) {
            card = card.child(hud);
        }
        if !quiet {
            card = self.code_legend_languages(card, theme);
        }
        card.child(
            div()
                .id("f-theme")
                .mt_1()
                .text_color(theme.secondary.opacity(0.7))
                .child(format!("{} theme", theme.name)),
        )
    }

    fn code_legend_card(&self, summary: String, theme: &gpui_omarchy::Theme) -> gpui_kit::Div {
        div()
            .absolute()
            .left(px(12.))
            .bottom(px(12.))
            .max_w(px(320.))
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(10.))
            .bg(theme.surface.opacity(0.88))
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .text_xs()
            .child(
                div()
                    .text_sm()
                    .text_color(if self.error.is_some() { theme.danger } else { theme.foreground })
                    .child(summary),
            )
    }

    fn code_legend_hud(&self, theme: &gpui_omarchy::Theme) -> Option<gpui_kit::AnyElement> {
        let hud_line = code_view::code_hud(&self.code).line();
        if hud_line.is_empty() {
            return None;
        }
        Some(
            div()
                .id("code-hud")
                .aria_label(hud_line.clone())
                .text_color(theme.secondary)
                .child(hud_line)
                .test_support()
                .into_any_element(),
        )
    }

    fn code_legend_languages(&self, mut card: gpui_kit::Div, theme: &gpui_omarchy::Theme) -> gpui_kit::Div {
        let swatch = |colour: Hsla| div().flex_none().size(px(8.)).rounded(px(4.)).bg(colour);
        for (slot, lang) in code_view::legend_languages(&self.scene).into_iter().enumerate() {
            let label = code_view::code_lang_label(lang);
            card = card.child(
                div()
                    .id(format!("code-legend-lang-{slot}"))
                    .role(gpui_kit::Role::ListItem)
                    .aria_label(label)
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_color(theme.secondary)
                    .child(swatch(super::board::code_hsla(theme, lang, true)))
                    .child(label)
                    .test_support(),
            );
        }
        card.child(
            div()
                .id("code-legend-dashed")
                .role(gpui_kit::Role::ListItem)
                .aria_label(DASHED_LEGEND)
                .text_color(theme.secondary)
                .child(format!("– – {DASHED_LEGEND}"))
                .test_support(),
        )
    }

    pub(super) fn code_preview_card(&self, theme: &gpui_omarchy::Theme) -> impl IntoElement + use<> {
        let card = preview_frame();
        match self.peek.clone() {
            Some((path, text)) => preview_detail(card, &path, &text, theme),
            None => preview_hint(card, theme),
        }
    }
}

fn preview_frame() -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id("graph-preview")
        .absolute()
        .right(px(12.))
        .bottom(px(12.))
        .w(px(360.))
        .max_h(px(160.))
        .overflow_y_scroll()
        .p_3()
        .rounded(px(10.))
        .text_xs()
}

fn preview_hint(
    card: gpui_kit::Stateful<gpui_kit::Div>,
    theme: &gpui_omarchy::Theme,
) -> gpui_kit::AnyElement {
    let hint = "Click a file to focus · Inspect symbols drills down · click a symbol to focus it · / filters";
    card.text_color(theme.secondary.opacity(0.8))
        .child(div().id("code-preview-hint").aria_label(hint).child(hint).test_support())
        .into_any_element()
}

fn preview_detail(
    card: gpui_kit::Stateful<gpui_kit::Div>,
    path: &str,
    text: &str,
    theme: &gpui_omarchy::Theme,
) -> gpui_kit::AnyElement {
    let name = crate::view::label_stem(path);
    card.bg(theme.surface.opacity(0.92))
        .border_1()
        .border_color(theme.border)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap_1()
        .child(preview_name(name, theme))
        .child(preview_path(path, theme))
        .child(preview_text(text, theme))
        .into_any_element()
}

fn preview_name(name: String, theme: &gpui_omarchy::Theme) -> gpui_kit::AnyElement {
    div()
        .id("code-preview-name")
        .aria_label(name.clone())
        .text_sm()
        .text_color(theme.bright)
        .truncate()
        .child(name)
        .test_support()
        .into_any_element()
}

fn preview_path(path: &str, theme: &gpui_omarchy::Theme) -> gpui_kit::AnyElement {
    div()
        .id("code-preview-path")
        .aria_label(path.to_string())
        .text_color(theme.secondary)
        .truncate()
        .child(path.to_string())
        .test_support()
        .into_any_element()
}

fn preview_text(text: &str, theme: &gpui_omarchy::Theme) -> gpui_kit::AnyElement {
    div()
        .id("code-preview-text")
        .aria_label(text.to_string())
        .mt_1()
        .line_clamp(5)
        .text_color(theme.foreground)
        .child(text.to_string())
        .test_support()
        .into_any_element()
}
