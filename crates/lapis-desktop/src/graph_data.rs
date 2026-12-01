//! Where the canvas gets its graph.
//!
//! Straight from the vault's own SQLite index, so the desktop needs no daemon —
//! the same embedded default the CLI uses.
//!
//! Two shapes live here and they are not interchangeable:
//!
//! * [`global_scene`] is the **default**. `Engine::graph_snapshot` hands over
//!   the whole vault, [`crate::sim`] settles it, and the positions the canvas
//!   draws are the ones the forces produced.
//! * [`scene_for`] is the old hop-1/hop-2 ego walk, assembled here out of
//!   `neighbors` calls. Its ring layout is a debug view now, not the default.

use std::collections::VecDeque;
use std::path::Path;

use lapis_lattice::GraphSnapshot;

use crate::scene::{Ego, EgoRow, Node, Scene, build};
use crate::sim::{ForceParams, ForceSim};

/// Ticks a scene is settled for before the first frame. Enough for the fixture
/// vaults and small real ones to reach rest; the window keeps ticking after.
pub const SETTLE_TICKS: usize = 700;

/// A laid-out graph and the sim that is still laying it out. The window keeps
/// both: the scene is what gets drawn, the sim is what keeps moving it.
pub struct Laid {
    pub scene: Scene,
    pub sim: ForceSim,
}

/// Minimum gap between two discs after the settle, as a share of the link rest
/// length, and how many relaxation passes enforce it.
pub const SEPARATION: f32 = 0.35;
pub const SEPARATION_PASSES: usize = 60;

/// Depth range the local-mode slider offers.
pub const MIN_DEPTH: u32 = 1;
pub const MAX_DEPTH: u32 = 8;

/// Read the whole-vault snapshot from the embedded index.
pub fn snapshot_for(vault: &Path) -> Result<GraphSnapshot, String> {
    let engine = lapis_lattice::Engine::open(vault).map_err(|e| e.to_string())?;
    engine.graph_snapshot().map_err(|e| e.to_string())
}

/// The whole-vault graph, laid out by the force sim. This is what `lapis
/// desktop` opens with, `--path` or not.
///
/// `seed` only marks the active note; unlike the ego walk it does not decide
/// which nodes exist. A vault with no note at `seed` still draws in full.
pub fn global_scene(vault: &Path, seed: &str, ticks: usize) -> Result<Scene, String> {
    Ok(layout(&snapshot_for(vault)?, seed, ticks))
}

/// The global graph plus its live sim.
pub fn global_live(vault: &Path, seed: &str, ticks: usize) -> Result<Laid, String> {
    Ok(lay_out(&snapshot_for(vault)?, seed, ticks))
}

/// Local mode plus its live sim.
pub fn local_live(vault: &Path, seed: &str, depth: u32, ticks: usize) -> Result<Laid, String> {
    let snap = snapshot_for(vault)?;
    Ok(lay_out(&within(&snap, seed, depth), seed, ticks))
}

/// Local mode: everything within `depth` links of `seed`, undirected, cut out
/// of the same snapshot the global view uses.
///
/// This is a walk over rows already in memory. It never re-reads the vault and
/// never builds a second index, which is the difference between a depth slider
/// and a reindex.
pub fn local_scene(vault: &Path, seed: &str, depth: u32, ticks: usize) -> Result<Scene, String> {
    let snap = snapshot_for(vault)?;
    Ok(layout(&within(&snap, seed, depth), seed, ticks))
}

/// The sub-snapshot within `depth` hops of `seed`. Degree stays vault-wide, so
/// a hub looks like a hub even when most of its links are out of view.
pub fn within(snap: &GraphSnapshot, seed: &str, depth: u32) -> GraphSnapshot {
    let depth = depth.clamp(MIN_DEPTH, MAX_DEPTH);
    let index: std::collections::HashMap<&str, usize> =
        snap.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); snap.nodes.len()];
    for e in &snap.edges {
        if let (Some(&a), Some(&b)) = (index.get(e.src.as_str()), index.get(e.dst.as_str())) {
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    let Some(&start) = index.get(seed) else {
        // No such note: an empty local graph is the honest answer, not the
        // whole vault relabelled.
        return GraphSnapshot {
            generated_at: snap.generated_at.clone(),
            vault: snap.vault.clone(),
            truncated: snap.truncated,
            nodes: Vec::new(),
            edges: Vec::new(),
        };
    };
    let hops = hops_from(&adj, Some(start));
    let keep: std::collections::BTreeSet<usize> =
        (0..snap.nodes.len()).filter(|&i| hops[i] <= depth).collect();
    let ids: std::collections::BTreeSet<&str> = keep.iter().map(|&i| snap.nodes[i].id.as_str()).collect();
    GraphSnapshot {
        generated_at: snap.generated_at.clone(),
        vault: snap.vault.clone(),
        truncated: snap.truncated,
        nodes: keep.iter().map(|&i| snap.nodes[i].clone()).collect(),
        edges: snap
            .edges
            .iter()
            .filter(|e| ids.contains(e.src.as_str()) && ids.contains(e.dst.as_str()))
            .cloned()
            .collect(),
    }
}

/// The snapshot after a hook's edits: hidden nodes and every edge that touched
/// them are gone, and relabelled nodes carry the hook's text. A copy, so the
/// snapshot the hook was given keeps its own values.
pub fn edited(snap: &GraphSnapshot, edits: &crate::ViewEdits) -> GraphSnapshot {
    let keep: std::collections::HashSet<&str> = snap
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .filter(|id| !edits.hide.contains(*id))
        .collect();
    GraphSnapshot {
        generated_at: snap.generated_at.clone(),
        vault: snap.vault.clone(),
        truncated: snap.truncated,
        nodes: snap
            .nodes
            .iter()
            .filter(|n| keep.contains(n.id.as_str()))
            .map(|n| {
                let mut node = n.clone();
                if let Some(label) = edits.labels.get(&n.id) {
                    node.title = label.clone();
                }
                node
            })
            .collect(),
        edges: snap
            .edges
            .iter()
            .filter(|e| keep.contains(e.src.as_str()) && keep.contains(e.dst.as_str()))
            .cloned()
            .collect(),
    }
}

/// Snapshot plus forces to a drawable scene. Split out from the I/O so the
/// layout is testable without a vault.
pub fn layout(snap: &GraphSnapshot, seed: &str, ticks: usize) -> Scene {
    lay_out(snap, seed, ticks).scene
}

/// Snapshot plus forces to a drawable scene and the sim still driving it.
///
/// Positions are the sim's own world units. Nothing is rescaled per frame: a
/// graph that renormalised every tick would breathe as its extent changed.
/// Fitting is the camera's job ([`crate::view::Camera::fit`]).
pub fn lay_out(snap: &GraphSnapshot, seed: &str, ticks: usize) -> Laid {
    lay_out_streaming(snap, seed, ticks, &mut |_| {})
}

/// What a layout in progress hands the window, newest wins.
pub enum Unfold {
    /// The scene, laid on its starting spiral, before the first tick.
    Scene(Scene),
    /// Every scene node's position, part way through the settle.
    Positions(Vec<[f32; 2]>),
}

impl Unfold {
    /// Fold this update into `latest`, the slot the window reads each frame.
    pub fn into_slot(self, latest: &mut Unfolding) {
        match self {
            Unfold::Scene(scene) => {
                latest.scene = Some(scene);
                latest.positions = None;
            }
            Unfold::Positions(xy) => latest.positions = Some(xy),
        }
    }
}

/// The newest of a layout in progress that the window has not drawn yet.
/// Positions it has not drawn are replaced, never queued.
#[derive(Default)]
pub struct Unfolding {
    pub scene: Option<Scene>,
    pub positions: Option<Vec<[f32; 2]>>,
}

/// How often a layout in progress publishes positions: about thirty a second.
pub const UNFOLD_EVERY: std::time::Duration = std::time::Duration::from_millis(33);

/// [`lay_out`], publishing as it goes so the window can show the graph
/// unfolding instead of a card. The result is the same as [`lay_out`]'s.
pub fn lay_out_streaming(
    snap: &GraphSnapshot,
    seed: &str,
    ticks: usize,
    publish: &mut dyn FnMut(Unfold),
) -> Laid {
    lay_out_remembered(snap, seed, ticks, None, publish)
}

/// Heat a remembered layout starts with: enough to settle new notes and the
/// seams around them, far too little to reshuffle the map.
pub const WARM_ALPHA: f32 = 0.05;

/// Ticks a remembered layout cools over. It starts near rest, so it does not
/// need the cold schedule's six hundred.
pub const WARM_TICKS: f32 = 150.0;

/// [`lay_out_streaming`], seeded from `memory` when it knows where most of these
/// notes sat. Known notes start where they were; a new note starts beside its
/// placed neighbours. The sim then starts cool ([`WARM_ALPHA`]), so the graph
/// opens in its familiar shape and only the seams move.
pub fn lay_out_remembered(
    snap: &GraphSnapshot,
    seed: &str,
    ticks: usize,
    memory: Option<&crate::graph_memory::Remembered>,
    publish: &mut dyn FnMut(Unfold),
) -> Laid {
    let mut sim = ForceSim::from_snapshot(snap, ForceParams::default());
    let gap = sim.params.link_distance * SEPARATION;
    let warm = memory.filter(|m| m.fits(snap.nodes.iter().map(|n| n.id.as_str())));
    let cold_decay = sim.params.alpha_decay;
    if let Some(memory) = warm {
        seed_from(&mut sim, snap, memory);
        sim.params.alpha_decay = 1.0 - (sim.params.alpha_min / WARM_ALPHA).powf(1.0 / WARM_TICKS);
    }
    // Isolated notes feel no force, so the belt can follow the core as it grows
    // instead of waiting in the middle and jumping out at the end.
    sim.place_isolates(gap);
    let mut scene = scene_of(snap, seed, sim.positions());
    publish(Unfold::Scene(scene.clone()));
    let mut shown = std::time::Instant::now();
    for _ in 0..ticks {
        if !sim.tick() {
            break;
        }
        if shown.elapsed() >= UNFOLD_EVERY {
            sim.place_isolates(gap);
            publish(Unfold::Positions(sim.positions().to_vec()));
            shown = std::time::Instant::now();
        }
    }
    // Forces place the clusters; these two passes give every disc room of its own
    // and set isolated notes on a belt around the core.
    sim.separate(gap, SEPARATION_PASSES);
    sim.place_isolates(gap);
    sync_positions(&mut scene, &sim);
    // A drag after a warm open cools on the usual schedule.
    sim.params.alpha_decay = cold_decay;
    Laid { scene, sim }
}

/// Put every remembered note where it was and every new one beside the mean of
/// its remembered neighbours, nudged apart so two newcomers never coincide.
/// A new note with no remembered neighbour keeps its spiral seat.
fn seed_from(sim: &mut ForceSim, snap: &GraphSnapshot, memory: &crate::graph_memory::Remembered) {
    let index: std::collections::HashMap<&str, usize> =
        snap.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let known: Vec<Option<[f32; 2]>> = snap.nodes.iter().map(|n| memory.nodes.get(&n.id).copied()).collect();
    let mut near: Vec<([f32; 2], u32)> = vec![([0.0; 2], 0); snap.nodes.len()];
    for e in &snap.edges {
        let (Some(&a), Some(&b)) = (index.get(e.src.as_str()), index.get(e.dst.as_str())) else { continue };
        for (from, to) in [(a, b), (b, a)] {
            if let (None, Some(p)) = (known[to], known[from]) {
                near[to].0 = [near[to].0[0] + p[0], near[to].0[1] + p[1]];
                near[to].1 += 1;
            }
        }
    }
    let nudge = sim.params.link_distance * 0.3;
    for (i, slot) in known.iter().enumerate() {
        match (slot, near[i]) {
            (Some(p), _) => sim.place(i, p[0], p[1]),
            (None, (sum, n)) if n > 0 => {
                let angle = i as f32 * 2.399_963;
                let c = [sum[0] / n as f32, sum[1] / n as f32];
                sim.place(i, c[0] + nudge * angle.cos(), c[1] + nudge * angle.sin());
            }
            (None, _) => {}
        }
    }
    sim.cool_to(WARM_ALPHA);
}

/// The drawable scene for `snap`, with nodes at `xy`.
fn scene_of(snap: &GraphSnapshot, seed: &str, xy: &[[f32; 2]]) -> Scene {
    let index: std::collections::HashMap<&str, usize> =
        snap.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let mut edges = Vec::with_capacity(snap.edges.len());
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); snap.nodes.len()];
    for e in &snap.edges {
        let (Some(&from), Some(&to)) = (index.get(e.src.as_str()), index.get(e.dst.as_str())) else {
            continue;
        };
        adj[from].push(to);
        adj[to].push(from);
        edges.push(crate::scene::Edge { from, to, dir: "out".into(), exact: e.exact });
    }

    let depth = hops_from(&adj, index.get(seed).copied());
    let nodes = snap
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| Node {
            label: n.title.clone(),
            id: n.id.clone(),
            depth: depth[i],
            x: xy[i][0],
            y: xy[i][1],
            degree: n.degree,
            dangling: n.dangling,
            is_seed: n.id == seed,
            kind: n.kind.clone(),
            lang: n.lang.clone(),
        })
        .collect();

    Scene { nodes, edges, truncated: snap.truncated }
}

/// Copy the sim's current positions onto the scene it laid out. The two are
/// index-parallel by construction, so this is the whole of "the graph moved".
pub fn sync_positions(scene: &mut Scene, sim: &ForceSim) {
    for (n, p) in scene.nodes.iter_mut().zip(sim.positions()) {
        n.x = p[0];
        n.y = p[1];
    }
}

/// Link distance from the active note, ignoring direction. Nodes in another
/// component get [`u32::MAX`]: on a global graph "unreachable" is a real answer,
/// not depth zero.
fn hops_from(adj: &[Vec<usize>], seed: Option<usize>) -> Vec<u32> {
    let mut d = vec![u32::MAX; adj.len()];
    let Some(s) = seed else { return d };
    d[s] = 0;
    let mut q = VecDeque::from([s]);
    while let Some(i) = q.pop_front() {
        for &j in &adj[i] {
            if d[j] == u32::MAX {
                d[j] = d[i] + 1;
                q.push_back(j);
            }
        }
    }
    d
}

/// Hop-ring ego walk for `seed`, to `hops` (1 or 2) — the v0.2 debug view, kept
/// behind a toggle. Errors are strings because the caller is a UI that wants to
/// show them, not propagate them.
pub fn scene_for(vault: &Path, seed: &str, hops: u32, resolved_only: bool) -> Result<Scene, String> {
    let engine = lapis_lattice::Engine::open(vault).map_err(|e| e.to_string())?;
    let mut rows: Vec<EgoRow> = Vec::new();
    let mut seen: Vec<String> = vec![seed.to_string()];

    let hop1 = engine.neighbors(seed, "both").map_err(|e| e.to_string())?;
    for n in &hop1 {
        if resolved_only && !n.resolved {
            continue;
        }
        rows.push(EgoRow {
            depth: 1,
            via: Some(seed.to_string()),
            dir: n.dir.clone(),
            path: n.path.clone(),
            dst_raw: Some(n.dst_raw.clone()),
            resolved: n.resolved,
        });
        if let Some(p) = &n.path {
            seen.push(p.clone());
        }
    }

    if hops >= 2 {
        // one pass over the resolved hop-1 set; anything already seen is skipped
        // so the ring stays a tree rather than folding back on itself
        let parents: Vec<String> = hop1.iter().filter_map(|n| n.path.clone()).collect();
        for parent in parents {
            let Ok(kids) = engine.neighbors(&parent, "both") else { continue };
            for k in kids {
                if resolved_only && !k.resolved {
                    continue;
                }
                let id = k.path.clone().unwrap_or_else(|| format!("dangling:{}", k.dst_raw));
                if seen.contains(&id) {
                    continue;
                }
                seen.push(id);
                rows.push(EgoRow {
                    depth: 2,
                    via: Some(parent.clone()),
                    dir: k.dir.clone(),
                    path: k.path.clone(),
                    dst_raw: Some(k.dst_raw.clone()),
                    resolved: k.resolved,
                });
            }
        }
    }

    Ok(build(&Ego { path: seed.to_string(), direction: "both".into(), hops, truncated: false, rows }))
}

/// First lines of a note, for the pane that opens when a node is clicked.
pub fn peek(vault: &Path, rel: &str, max_chars: usize) -> Result<String, String> {
    use std::io::Read;
    // The node id came from the index; it still has to land inside the vault, so
    // an in-vault symlink pointing out of it is not followed.
    let root = vault.canonicalize().map_err(|e| vault_relative(vault, e.to_string()))?;
    let abs = vault.join(rel).canonicalize().map_err(|e| format!("{rel}: {e}"))?;
    if !abs.starts_with(&root) {
        return Err(format!("{rel}: outside the vault"));
    }
    // Four bytes per char at most: read no more than the preview can show.
    let mut bytes = Vec::new();
    std::fs::File::open(&abs)
        .and_then(|f| f.take(max_chars as u64 * 4).read_to_end(&mut bytes))
        .map_err(|e| format!("{rel}: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).chars().take(max_chars).collect())
}

/// `message` with the vault's location replaced, so an error shown on the board
/// names notes by their vault path and never says where the vault lives on disk.
pub fn vault_relative(vault: &Path, message: String) -> String {
    let mut message = message;
    for root in [vault.canonicalize().ok(), Some(vault.to_path_buf())].into_iter().flatten() {
        let root = root.to_string_lossy();
        if !root.is_empty() {
            message = message.replace(&format!("{root}/"), "").replace(root.as_ref(), "<vault>");
        }
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{Camera, Highlight, Prim, paint};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn vault() -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("lapis-desktop-graph-{}-{n}-{seq}", std::process::id()));
        std::fs::create_dir_all(d.join("notes")).unwrap();
        std::fs::write(d.join("Welcome.md"), "# Welcome\n\nSee [[Alpha]] and [[ghost]].\n").unwrap();
        std::fs::write(d.join("notes/Alpha.md"), "# Alpha\n\nOn to [[Beta]].\n").unwrap();
        // a chain deep enough that a depth slider has something to slide over
        std::fs::write(d.join("notes/Beta.md"), "# Beta\n\nOn to [[Gamma]].\n").unwrap();
        std::fs::write(d.join("notes/Gamma.md"), "# Gamma\n\nOn to [[Delta]].\n").unwrap();
        std::fs::write(d.join("notes/Delta.md"), "# Delta\n\nLeaf.\n").unwrap();
        std::fs::write(d.join("Orphan.md"), "# Orphan\n\nAlone.\n").unwrap();
        let mut e = lapis_lattice::Engine::open(&d).unwrap();
        e.reindex().unwrap();
        d
    }

    #[test]
    fn local_mode_is_a_depth_walk_over_the_same_snapshot() {
        let d = vault();
        let snap = snapshot_for(&d).unwrap();
        let whole = snap.nodes.len();
        assert_eq!(whole, 7);

        // Welcome -> Alpha -> Beta -> Gamma -> Delta, plus a dangling ghost at
        // depth 1 and an orphan in another component that never arrives.
        let counts: Vec<usize> = (1..=6).map(|k| within(&snap, "Welcome.md", k).nodes.len()).collect();
        assert_eq!(counts, vec![3, 4, 5, 6, 6, 6], "the slider changes the node count");
        assert!(counts.iter().all(|&n| n < whole), "the orphan is never within reach of the seed");

        let d1 = within(&snap, "Welcome.md", 1);
        let ids: Vec<&str> = d1.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["Welcome.md", "notes/Alpha.md", "dangling:ghost"], "snapshot order kept");
        assert!(
            d1.edges.iter().all(|e| ids.contains(&e.src.as_str()) && ids.contains(&e.dst.as_str())),
            "no edge dangles off the cut"
        );
        assert_eq!(
            d1.nodes.iter().find(|n| n.id == "notes/Alpha.md").unwrap().degree,
            2,
            "degree stays vault-wide, so a hub still looks like a hub in local mode"
        );

        // Out of range clamps rather than surprising the caller.
        assert_eq!(within(&snap, "Welcome.md", 0).nodes.len(), 3);
        assert_eq!(within(&snap, "Welcome.md", 99).nodes.len(), 6);
        assert!(within(&snap, "no/such.md", 3).nodes.is_empty(), "an unknown seed is empty, not whole");

        // And it is a walk over rows already read, not a second index.
        let scene = local_scene(&d, "Welcome.md", 2, 200).unwrap();
        assert_eq!(scene.nodes.len(), 4);
        assert!(scene.nodes.iter().any(|n| n.is_seed && n.id == "Welcome.md"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn snapshot_degree_reaches_the_canvas() {
        let d = vault();
        let s = global_scene(&d, "Welcome.md", SETTLE_TICKS).unwrap();
        let by = |id: &str| s.nodes.iter().find(|n| n.id == id).unwrap().degree;
        assert_eq!(by("Welcome.md"), 2);
        assert_eq!(by("notes/Beta.md"), 2);
        assert_eq!(by("notes/Delta.md"), 1);
        assert_eq!(by("Orphan.md"), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_streaming_layout_shows_the_scene_first_and_lands_where_lay_out_does() {
        let d = vault();
        let snap = snapshot_for(&d).unwrap();
        let mut seen = Unfolding::default();
        let mut first_was_scene = None;
        let laid = lay_out_streaming(&snap, "Welcome.md", SETTLE_TICKS, &mut |u| {
            first_was_scene.get_or_insert(matches!(u, Unfold::Scene(_)));
            if let Unfold::Positions(xy) = &u {
                assert_eq!(xy.len(), snap.nodes.len(), "every frame places every node");
            }
            u.into_slot(&mut seen);
        });
        assert_eq!(first_was_scene, Some(true), "the board gets the scene before any positions");
        let shown = seen.scene.expect("the scene was published");
        assert_eq!(shown.nodes.len(), laid.scene.nodes.len());
        assert_eq!(shown.edges.len(), laid.scene.edges.len());
        let plain = lay_out(&snap, "Welcome.md", SETTLE_TICKS);
        let xy = |s: &Scene| s.nodes.iter().map(|n| [n.x, n.y]).collect::<Vec<_>>();
        assert_eq!(xy(&laid.scene), xy(&plain.scene), "publishing does not change the result");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_remembered_map_opens_in_its_shape_and_a_new_note_joins_its_neighbour() {
        let d = vault();
        let snap = snapshot_for(&d).unwrap();
        let first = lay_out(&snap, "Welcome.md", SETTLE_TICKS);
        let nodes: std::collections::HashMap<String, [f32; 2]> =
            first.scene.nodes.iter().map(|n| (n.id.clone(), [n.x, n.y])).collect();
        let memory = crate::graph_memory::Remembered::new(nodes.clone(), Default::default());

        let again = lay_out_remembered(&snap, "Welcome.md", SETTLE_TICKS, Some(&memory), &mut |_| {});
        let link = ForceParams::default().link_distance;
        for n in &again.scene.nodes {
            let was = nodes[&n.id];
            let moved = (n.x - was[0]).hypot(n.y - was[1]);
            assert!(moved < link * 0.5, "{} moved {moved} on a warm start", n.id);
        }

        // Forget one linked note: it starts beside the neighbours that are remembered.
        let mut partial = memory.clone();
        partial.nodes.remove("notes/Beta.md");
        let mut first_frame = None;
        lay_out_remembered(&snap, "Welcome.md", SETTLE_TICKS, Some(&partial), &mut |u| {
            if let Unfold::Scene(s) = u {
                first_frame.get_or_insert(s);
            }
        });
        let seeded = first_frame.unwrap();
        let at = |id: &str| seeded.nodes.iter().find(|n| n.id == id).map(|n| [n.x, n.y]).unwrap();
        let (beta, alpha) = (at("notes/Beta.md"), at("notes/Alpha.md"));
        assert!(
            (beta[0] - alpha[0]).hypot(beta[1] - alpha[1]) < link * 2.0,
            "Beta starts near Alpha, its link"
        );

        // Too little memory is a cold start: the spiral, not the old map.
        let mut thin = memory.clone();
        thin.nodes.retain(|id, _| id == "Welcome.md");
        let cold = lay_out_remembered(&snap, "Welcome.md", SETTLE_TICKS, Some(&thin), &mut |_| {});
        let plain = lay_out(&snap, "Welcome.md", SETTLE_TICKS);
        let xy = |s: &Scene| s.nodes.iter().map(|n| [n.x, n.y]).collect::<Vec<_>>();
        assert_eq!(xy(&cold.scene), xy(&plain.scene));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_newer_unfold_replaces_one_not_yet_drawn() {
        let mut slot = Unfolding::default();
        Unfold::Positions(vec![[1.0, 1.0]]).into_slot(&mut slot);
        Unfold::Positions(vec![[2.0, 2.0]]).into_slot(&mut slot);
        assert_eq!(slot.positions, Some(vec![[2.0, 2.0]]));
        Unfold::Scene(Scene::default()).into_slot(&mut slot);
        assert!(slot.scene.is_some() && slot.positions.is_none(), "a new scene drops stale positions");
    }

    #[test]
    fn global_scene_is_the_whole_vault_at_sim_positions() {
        let d = vault();
        let s = global_scene(&d, "Welcome.md", SETTLE_TICKS).unwrap();

        let mut ids: Vec<&str> = s.nodes.iter().map(|n| n.id.as_str()).collect();
        ids.sort();
        assert_eq!(
            ids,
            vec![
                "Orphan.md",
                "Welcome.md",
                "dangling:ghost",
                "notes/Alpha.md",
                "notes/Beta.md",
                "notes/Delta.md",
                "notes/Gamma.md"
            ],
            "the orphan proves this is not an ego walk"
        );
        assert_eq!(s.edges.len(), 5);
        assert!(s.nodes.iter().any(|n| n.is_seed && n.id == "Welcome.md"));
        assert!(s.nodes.iter().any(|n| n.dangling && n.label == "ghost"));

        // Positions come from the forces, not from a ring: no node sits on the
        // origin and no two share a point.
        assert!(s.nodes.iter().all(|n| n.x.is_finite() && n.y.is_finite()));
        let mut pts: Vec<String> = s.nodes.iter().map(|n| format!("{:.4},{:.4}", n.x, n.y)).collect();
        pts.sort();
        pts.dedup();
        assert_eq!(pts.len(), s.nodes.len(), "the sim separates every node");
        // Positions are the sim's own units; the camera is what frames them.
        let mut cam = crate::view::Camera::default();
        cam.fit(&s, [800.0, 600.0]);
        assert!(
            s.nodes.iter().all(|n| {
                let p = cam.to_screen([n.x, n.y], [800.0, 600.0]);
                (0.0..=800.0).contains(&p[0]) && (0.0..=600.0).contains(&p[1])
            }),
            "fit frames every node inside the board"
        );

        let beta = s.nodes.iter().find(|n| n.id == "notes/Beta.md").unwrap();
        assert_eq!(beta.depth, 2, "hop distance from the active note, not a ring index");
        let orphan = s.nodes.iter().find(|n| n.id == "Orphan.md").unwrap();
        assert_eq!(orphan.depth, u32::MAX, "another component is unreachable, not depth zero");

        // The old ring layout is still reachable and is a different answer.
        let rings = scene_for(&d, "Welcome.md", 2, false).unwrap();
        assert!(rings.nodes.len() < s.nodes.len(), "the ego ring is a subset of the vault");
        let seed_ring = rings.seed().unwrap();
        assert_eq!((seed_ring.x, seed_ring.y), (0.0, 0.0), "rings pin the seed; the sim does not");
        let seed_sim = s.seed().unwrap();
        assert!(seed_sim.x != 0.0 || seed_sim.y != 0.0);

        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn hop1_and_hop2_from_embedded_index() {
        let d = vault();
        let hop1 = scene_for(&d, "Welcome.md", 1, false).unwrap();
        assert_eq!(hop1.nodes.iter().filter(|n| n.depth == 1).count(), 2, "Alpha + dangling ghost");
        assert!(hop1.nodes.iter().any(|n| n.dangling && n.label == "ghost"));
        assert!(hop1.nodes.iter().all(|n| n.depth <= 1));

        let hop2 = scene_for(&d, "Welcome.md", 2, false).unwrap();
        assert!(hop2.nodes.iter().any(|n| n.id == "notes/Beta.md" && n.depth == 2));
        // The ring walk lays out in its own small units, so the camera frames
        // it exactly as it frames a sim layout.
        let board = [800.0f32, 600.0];
        let mut cam = Camera::default();
        cam.fit(&hop2, board);
        let prims = paint(&hop2, &cam, board, &Highlight::default(), &|_| false, &[]);
        let discs = prims.iter().filter(|p| matches!(p, Prim::Disc { .. })).count();
        let strokes = prims.iter().filter(|p| matches!(p, Prim::Stroke { .. })).count();
        assert_eq!(discs, hop2.nodes.len());
        assert!(strokes > 0 && strokes <= hop2.edges.len(), "rim-trimmed strokes, no dotted quads");

        let resolved = scene_for(&d, "Welcome.md", 2, true).unwrap();
        assert!(!resolved.nodes.iter().any(|n| n.dangling));
        assert!(resolved.nodes.iter().any(|n| n.id == "notes/Beta.md"));

        let text = peek(&d, "notes/Alpha.md", 20).unwrap();
        assert!(text.starts_with("# Alpha"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn peek_stays_inside_the_vault_and_errors_hide_its_location() {
        let d = vault();
        let outside = d.with_extension("outside.md");
        std::fs::write(&outside, "secret").unwrap();
        std::os::unix::fs::symlink(&outside, d.join("notes/leak.md")).unwrap();
        assert!(peek(&d, "notes/leak.md", 20).unwrap_err().contains("outside the vault"));
        let raw = format!("unable to open {}/.lapis/lattice.sqlite", d.display());
        assert_eq!(vault_relative(&d, raw), "unable to open .lapis/lattice.sqlite");
        assert_eq!(vault_relative(&d, format!("vault {} is gone", d.display())), "vault <vault> is gone");
        let _ = std::fs::remove_file(outside);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The doc graph's scene and style decisions, normalized so a golden can pin
    /// them. Positions are rounded to a thousandth: the sim's start spiral uses
    /// the platform's trigonometry, so the last bits can differ between hosts
    /// while the layout a person sees cannot.
    fn doc_graph_report(scene: &Scene) -> serde_json::Value {
        let folders = crate::graph_style::top_folders(scene);
        let slot = |id: &str| {
            crate::graph_style::folder_of(id).and_then(|f| folders.iter().position(|(top, _)| top == f))
        };
        let round3 = |v: f32| {
            let r = (v as f64 * 1000.0).round() / 1000.0;
            if r == 0.0 { 0.0 } else { r }
        };
        let nodes: Vec<serde_json::Value> = scene
            .nodes
            .iter()
            .map(|n| {
                serde_json::json!({
                    "id": n.id,
                    "label": n.label,
                    "depth": n.depth,
                    "x": round3(n.x),
                    "y": round3(n.y),
                    "degree": n.degree,
                    "dangling": n.dangling,
                    "is_seed": n.is_seed,
                    "folder_slot": slot(&n.id),
                })
            })
            .collect();
        let edges: Vec<serde_json::Value> = scene
            .edges
            .iter()
            .map(|e| {
                let stroke = if crate::graph_style::edge_dashed(scene, e) { "dashed" } else { "solid" };
                serde_json::json!({ "from": e.from, "to": e.to, "dir": e.dir, "stroke": stroke })
            })
            .collect();
        serde_json::json!({ "truncated": scene.truncated, "nodes": nodes, "edges": edges })
    }

    fn repo_testdata(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata").join(name)
    }

    fn code_fixture() -> GraphSnapshot {
        let text = std::fs::read_to_string(repo_testdata("code-graph-snapshot.json"))
            .expect("the code fixture is checked in");
        serde_json::from_str(&text).expect("the fixture deserializes into lapis_graph::GraphSnapshot")
    }

    #[test]
    fn code_fixture_is_a_code_shaped_lapis_graph_snapshot() {
        let snap = code_fixture();
        assert_eq!(snap.nodes.len(), 6);
        assert_eq!(snap.edges.len(), 5);

        // Files and symbols, in two languages, with ranks.
        let files: Vec<&str> =
            snap.nodes.iter().filter(|n| n.kind.as_deref() == Some("file")).map(|n| n.id.as_str()).collect();
        assert_eq!(files, ["src/main.rs", "src/config.rs", "internal/wire/wire.go"]);
        let symbols: Vec<&str> =
            snap.nodes.iter().filter(|n| n.kind.as_deref() == Some("fn")).map(|n| n.id.as_str()).collect();
        assert_eq!(symbols.len(), 3, "two resolved symbols and one dangling");
        let langs: std::collections::BTreeSet<&str> =
            snap.nodes.iter().filter_map(|n| n.lang.as_deref()).collect();
        assert_eq!(langs.into_iter().collect::<Vec<_>>(), ["go", "rust"]);
        assert!(
            snap.nodes.iter().filter(|n| !n.dangling).all(|n| n.rank.is_some()),
            "every resolved code node has a rank"
        );

        // Exact and inexact edges, the inexact one carrying confidence and reasons.
        let inexact: Vec<&lapis_lattice::GraphEdge> =
            snap.edges.iter().filter(|e| e.exact == Some(false)).collect();
        assert_eq!(inexact.len(), 1);
        assert_eq!(inexact[0].confidence, Some(0.62));
        assert_eq!(inexact[0].reasons.as_deref(), Some(&["dispatch".to_string()][..]));
        assert_eq!(snap.edges.iter().filter(|e| e.exact == Some(true)).count(), 3);

        // One dangling target.
        let dangling: Vec<&str> = snap.nodes.iter().filter(|n| n.dangling).map(|n| n.id.as_str()).collect();
        assert_eq!(dangling, ["dangling:handler:missing"]);
        assert_eq!(snap.edges.iter().filter(|e| !e.resolved).count(), 1);

        // And it survives a wire round trip unchanged.
        let wire = serde_json::to_string(&snap).unwrap();
        assert_eq!(serde_json::from_str::<GraphSnapshot>(&wire).unwrap(), snap);
    }

    fn assert_fields_carried(snap: &GraphSnapshot, scene: &Scene, path: &str) {
        assert_eq!(scene.nodes.len(), snap.nodes.len(), "{path}: every node laid out");
        for (node, source) in scene.nodes.iter().zip(&snap.nodes) {
            assert_eq!(node.id, source.id, "{path}: node order is the snapshot's");
            assert_eq!(node.kind, source.kind, "{path}: kind dropped on {}", source.id);
            assert_eq!(node.lang, source.lang, "{path}: lang dropped on {}", source.id);
        }
        assert_eq!(scene.edges.len(), snap.edges.len(), "{path}: every edge laid out");
        for (edge, source) in scene.edges.iter().zip(&snap.edges) {
            assert_eq!(edge.exact, source.exact, "{path}: exact dropped on {} -> {}", source.src, source.dst);
        }
    }

    /// Every `Scene` a layout path publishes, so a stripped publish cannot slip
    /// through: the window makes the newest one the scene it draws while the
    /// graph unfolds.
    fn published_scenes(publishes: &[Unfold]) -> Vec<Scene> {
        let scenes: Vec<Scene> = publishes
            .iter()
            .filter_map(|u| match u {
                Unfold::Scene(scene) => Some(scene.clone()),
                Unfold::Positions(_) => None,
            })
            .collect();
        assert!(!scenes.is_empty(), "the path published no scene");
        scenes
    }

    #[test]
    fn every_layout_path_carries_kind_lang_and_exact() {
        let snap = code_fixture();
        let seed = "src/main.rs";

        assert_fields_carried(&snap, &layout(&snap, seed, 3), "layout");

        let mut streamed = Vec::new();
        let laid = lay_out_streaming(&snap, seed, 3, &mut |u| streamed.push(u));
        for scene in published_scenes(&streamed) {
            assert_fields_carried(&snap, &scene, "streaming publish");
        }
        assert_fields_carried(&snap, &laid.scene, "streaming");

        let memory = crate::graph_memory::Remembered::new(
            snap.nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), [i as f32, 0.0])).collect(),
            std::collections::BTreeMap::new(),
        );
        assert!(memory.fits(snap.nodes.iter().map(|n| n.id.as_str())), "the memory covers the fixture");
        let mut warmed = Vec::new();
        let laid = lay_out_remembered(&snap, seed, 3, Some(&memory), &mut |u| warmed.push(u));
        for scene in published_scenes(&warmed) {
            assert_fields_carried(&snap, &scene, "remembered publish");
        }
        assert_fields_carried(&snap, &laid.scene, "remembered");
    }

    #[test]
    fn filtering_keeps_the_code_fields() {
        let snap = code_fixture();
        let scene = layout(&snap, "src/main.rs", 3);

        for (name, filters, keeps_all) in [
            ("default", crate::scene::Filters::default(), true),
            ("resolved only", crate::scene::Filters { show_dangling: false, ..Default::default() }, false),
            ("query", crate::scene::Filters { query: "src".into(), ..Default::default() }, false),
        ] {
            let kept = scene.filtered(&filters);
            if keeps_all {
                assert_eq!(kept.nodes.len(), scene.nodes.len(), "{name}: nothing is hidden");
                assert_eq!(kept.edges.len(), scene.edges.len(), "{name}: no edge is dropped");
            } else {
                assert!(!kept.nodes.is_empty(), "{name}: something survives to check");
            }
            for node in &kept.nodes {
                let source =
                    snap.nodes.iter().find(|s| s.id == node.id).expect("kept node is from the fixture");
                assert_eq!(node.kind, source.kind, "{name}: kind dropped on {}", node.id);
                assert_eq!(node.lang, source.lang, "{name}: lang dropped on {}", node.id);
            }
            for edge in &kept.edges {
                let (from, to) = (kept.nodes[edge.from].id.as_str(), kept.nodes[edge.to].id.as_str());
                let source = snap
                    .edges
                    .iter()
                    .find(|s| s.src == from && s.dst == to)
                    .expect("kept edge is from the fixture");
                assert_eq!(edge.exact, source.exact, "{name}: exact dropped on {from} -> {to}");
            }
        }
    }

    #[test]
    fn code_nodes_take_a_language_colour_and_inexact_edges_dash() {
        let snap = code_fixture();
        let scene = layout(&snap, "src/main.rs", 3);

        // Every code node's colour rule follows its own lang and kind.
        for node in &scene.nodes {
            let want = crate::graph_style::colour_key(node.kind.as_deref(), node.lang.as_deref());
            match node.lang.as_deref() {
                Some("rust") => assert_eq!(
                    want,
                    crate::graph_style::ColourKey::Code {
                        lang: crate::graph_style::CodeLang::Rust,
                        file: node.kind.as_deref() == Some("file"),
                    }
                ),
                Some("go") => assert_eq!(
                    want,
                    crate::graph_style::ColourKey::Code {
                        lang: crate::graph_style::CodeLang::Go,
                        file: node.kind.as_deref() == Some("file"),
                    }
                ),
                _ => assert_eq!(
                    want,
                    crate::graph_style::ColourKey::Vault,
                    "a node without a lang keeps folders"
                ),
            }
        }

        // The paint list dashes exactly the edges the store does not assert.
        let prims = paint(&scene, &Camera::default(), [900.0, 700.0], &Highlight::default(), &|_| false, &[]);
        let strokes: Vec<bool> = prims
            .iter()
            .filter_map(|p| match p {
                Prim::Stroke { dashed, .. } => Some(*dashed),
                _ => None,
            })
            .collect();
        assert_eq!(strokes.len(), scene.edges.len(), "one stroke per edge");
        for (edge, dashed) in scene.edges.iter().zip(&strokes) {
            let unresolved = scene.nodes[edge.from].dangling || scene.nodes[edge.to].dangling;
            assert_eq!(*dashed, unresolved || edge.exact == Some(false), "edge {} -> {}", edge.from, edge.to);
        }
        assert!(strokes.iter().any(|d| *d), "the inexact and dangling links are dashed");
    }

    #[test]
    fn vault_scene_and_style_match_the_0b91987f_golden() {
        let vault = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/vault");
        let index = std::env::temp_dir().join(format!(
            "lapis-doc-golden-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let mut engine = lapis_lattice::Engine::open_in(&vault, &index, None).unwrap();
        engine.reindex().unwrap();
        let snap = engine.graph_snapshot().unwrap();

        // No ticks: the start spiral is analytic, so the golden pins the scene
        // and the style rules without depending on how a settled sim drifts.
        let scene = layout(&snap, "Welcome.md", 0);
        let got = doc_graph_report(&scene);
        let path = repo_testdata("doc-graph-scene.golden.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&got).unwrap())).unwrap();
        }
        let want: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(&path).expect("the doc-graph golden is checked in"),
        )
        .expect("the golden is JSON");
        assert_report_matches(&got, &want);
        let _ = std::fs::remove_dir_all(&index);
    }

    /// Same scene shape, same old fields, same style decisions. Positions are
    /// compared to a thousandth, because the start spiral's trigonometry is the
    /// platform's and its last bits may differ between hosts.
    fn assert_report_matches(got: &serde_json::Value, want: &serde_json::Value) {
        assert_eq!(got["truncated"], want["truncated"], "truncation changed");
        let (gt, wt) = (got["nodes"].as_array().unwrap(), want["nodes"].as_array().unwrap());
        assert_eq!(gt.len(), wt.len(), "node count changed");
        for (g, w) in gt.iter().zip(wt) {
            assert_eq!(g["id"], w["id"], "node order changed");
            for key in ["label", "depth", "degree", "dangling", "is_seed", "folder_slot"] {
                assert_eq!(g[key], w[key], "{} changed", key);
            }
            for key in ["x", "y"] {
                let (a, b) = (g[key].as_f64().unwrap(), w[key].as_f64().unwrap());
                assert!((a - b).abs() <= 1e-3, "{} moved: {a} vs {b}", key);
            }
        }
        assert_eq!(got["edges"], want["edges"], "edges, directions or strokes changed");
    }
}
