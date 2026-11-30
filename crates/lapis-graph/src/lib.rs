//! The vault graph snapshot contract.
//!
//! One JSON document, shared by Lapis's canvas and Phantom's `graph` export, so
//! either producer draws in the same renderer with no converter. `snake_case` on
//! the wire, the same casing as Lapis's search family.
//!
//! The vault fields ([`GraphNode::path`], [`GraphNode::domain`],
//! [`GraphNode::kind`], [`GraphNode::degree`], [`GraphNode::dangling`],
//! [`GraphEdge::dst_raw`], [`GraphEdge::resolved`]) are always serialized, so a
//! Lapis snapshot keeps its exact bytes. The code fields ([`GraphNode::lang`],
//! [`GraphNode::rank`], [`GraphEdge::exact`], [`GraphEdge::confidence`],
//! [`GraphEdge::reasons`], [`GraphEdge::weight`]) are omitted when `None`, so a
//! Lapis snapshot carries none of them and a Phantom snapshot carries only the
//! ones its store knows.
//!
//! This crate is a leaf: `serde` is its only dependency. Indexing, wikilink
//! parsing, layout and language support stay in the host.
use serde::{Deserialize, Serialize};

/// Above this many nodes a snapshot keeps the busiest nodes and reports
/// `truncated: true`. Under it there is no cap: a 20k-node vault still draws
/// whole, and the renderer drops labels before it drops nodes.
pub const SNAPSHOT_NODE_CAP: usize = 20_000;

/// Whole-vault link graph, the shape of Lapis's
/// `crates/lapis-lattice/testdata/graph-snapshot.schema.json`.
///
/// This is the **global** graph: it is not the hop-ring ego walk, which stays a
/// separate call for local mode.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphSnapshot {
    /// ISO-8601 UTC. Phantom fills it from index state, not the wall clock, so
    /// an unchanged index serializes to the same bytes.
    pub generated_at: String,
    /// The vault label. Lapis uses the vault path; Phantom uses its repo label.
    pub vault: String,
    pub truncated: bool,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

/// One indexed document, or one link target that resolves to nothing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphNode {
    /// Vault-relative path, or `dangling:<raw>` when nothing on disk answers.
    /// Phantom uses its stable symbol key for symbol-granularity nodes.
    pub id: String,
    pub path: Option<String>,
    pub title: String,
    pub domain: Option<String>,
    pub kind: Option<String>,
    /// In + out links. The canvas sizes a disc from this.
    pub degree: u32,
    pub dangling: bool,
    /// Layout is not the index's job: the engine leaves these empty and the
    /// force sim fills them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    /// Source language, as the host names it (`rust`, `go`, `markdown`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// The host's page rank for the node, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<f64>,
}

/// One link between two nodes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphEdge {
    pub src: String,
    pub dst: String,
    /// The link as written, before resolution.
    pub dst_raw: Option<String>,
    pub resolved: bool,
    /// True only when the edge store asserts that the dependency exists.
    /// A file edge is exact when at least one edge in its bundle is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<bool>,
    /// The store's confidence in the edge, `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    /// Why a non-exact edge was emitted (for example a dispatch reason).
    /// Absent on an exact edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasons: Option<Vec<String>>,
    /// How many host edges this one aggregates. Absent when it aggregates one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A snapshot carrying every optional field, in both node and edge form.
    const FULL: &str = r#"{
        "generated_at": "2026-11-30T00:00:00Z",
        "vault": "repo",
        "truncated": true,
        "nodes": [
            {
                "id": "src/lib.rs",
                "path": "src/lib.rs",
                "title": "lib",
                "domain": "src",
                "kind": "file",
                "degree": 7,
                "dangling": false,
                "x": 1.5,
                "y": -2.25,
                "lang": "rust",
                "rank": 0.42
            },
            {
                "id": "fn:src/lib.rs:run",
                "path": "src/lib.rs",
                "title": "run",
                "domain": null,
                "kind": "fn",
                "degree": 3,
                "dangling": false,
                "lang": "rust",
                "rank": 0.125
            }
        ],
        "edges": [
            {
                "src": "src/lib.rs",
                "dst": "src/main.rs",
                "dst_raw": null,
                "resolved": true,
                "exact": true,
                "confidence": 1.0,
                "weight": 4
            },
            {
                "src": "fn:src/lib.rs:run",
                "dst": "fn:src/main.rs:main",
                "dst_raw": "main",
                "resolved": true,
                "exact": false,
                "confidence": 0.75,
                "reasons": ["trait-dispatch", "unresolved-refs"],
                "weight": 1
            }
        ]
    }"#;

    #[test]
    fn full_code_snapshot_round_trips_losslessly() {
        let snap: GraphSnapshot = serde_json::from_str(FULL).unwrap();
        assert_eq!(snap.nodes[0].lang.as_deref(), Some("rust"));
        assert_eq!(snap.nodes[0].rank, Some(0.42));
        assert_eq!(snap.nodes[1].x, None, "absent optional layout stays absent");
        assert_eq!(snap.edges[0].exact, Some(true));
        assert_eq!(snap.edges[0].confidence, Some(1.0));
        assert_eq!(snap.edges[0].reasons, None);
        assert_eq!(snap.edges[0].weight, Some(4));
        assert_eq!(
            snap.edges[1].reasons.as_deref(),
            Some(["trait-dispatch".to_string(), "unresolved-refs".to_string()].as_slice())
        );

        let once = serde_json::to_string(&snap).unwrap();
        let back: GraphSnapshot = serde_json::from_str(&once).unwrap();
        assert_eq!(back, snap, "the parsed snapshot survives a round trip");
        assert_eq!(serde_json::to_string(&back).unwrap(), once, "serialization is stable");
    }

    #[test]
    fn lapis_shaped_snapshot_omits_every_code_field() {
        let snap = GraphSnapshot {
            generated_at: "1970-01-01T00:00:00Z".into(),
            vault: "v".into(),
            truncated: false,
            nodes: vec![GraphNode {
                id: "Welcome.md".into(),
                path: Some("Welcome.md".into()),
                title: "Welcome".into(),
                domain: None,
                kind: Some("markdown".into()),
                degree: 1,
                dangling: false,
                x: None,
                y: None,
                lang: None,
                rank: None,
            }],
            edges: vec![GraphEdge {
                src: "Welcome.md".into(),
                dst: "dangling:ghost".into(),
                dst_raw: Some("ghost".into()),
                resolved: false,
                exact: None,
                confidence: None,
                reasons: None,
                weight: None,
            }],
        };
        let text = serde_json::to_string(&snap).unwrap();
        for key in ["\"lang\"", "\"rank\"", "\"exact\"", "\"confidence\"", "\"reasons\"", "\"weight\""] {
            assert!(!text.contains(key), "a Lapis snapshot must not carry {key}: {text}");
        }
        let back: GraphSnapshot = serde_json::from_str(&text).unwrap();
        assert_eq!(back, snap);
    }
}
