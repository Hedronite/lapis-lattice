//! Pure decisions behind the graph's look: which folders get a colour, which
//! language a code node is written in, whether a link is dashed, and where the
//! background stars sit. The window turns these into theme colours and pixels.
use std::collections::BTreeSet;

use crate::scene::{Edge, Scene};

/// Alpha for a node or edge outside the focused neighbourhood.
pub const DIM_ALPHA: f32 = 0.2;
/// Alpha for a lit node or edge, and for every one when nothing is focused.
pub const FULL_ALPHA: f32 = 1.0;

/// Which nodes and edges stay lit while the pointer rests on one node.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Highlight {
    pub focus: Option<usize>,
    pub neighbours: BTreeSet<usize>,
}

/// A node plus everything one link away. With no focus every alpha is full, so
/// the resting graph is not dimmed.
pub fn highlight(scene: &Scene, focus: Option<usize>) -> Highlight {
    let Some(f) = focus else { return Highlight::default() };
    let mut neighbours = BTreeSet::from([f]);
    for e in &scene.edges {
        if e.from == f {
            neighbours.insert(e.to);
        }
        if e.to == f {
            neighbours.insert(e.from);
        }
    }
    Highlight { focus: Some(f), neighbours }
}

impl Highlight {
    pub fn is_resting(&self) -> bool {
        self.focus.is_none()
    }

    pub fn node_alpha(&self, i: usize) -> f32 {
        if self.is_resting() || self.neighbours.contains(&i) { FULL_ALPHA } else { DIM_ALPHA }
    }

    /// An edge is lit only when it touches the focused node: a link between two
    /// neighbours is not part of this neighbourhood.
    pub fn edge_alpha(&self, e: &Edge) -> f32 {
        match self.focus {
            None => FULL_ALPHA,
            Some(f) if e.from == f || e.to == f => FULL_ALPHA,
            Some(_) => DIM_ALPHA,
        }
    }
}

/// Folders coloured on the board. The rest share the default node colour.
pub const FOLDER_COLOURS: usize = 6;

/// Hue offsets, in turns from the theme's accent, for the coloured folders. From the
/// Lapis gold these land on sky blue, teal, lavender, sage, rose and sand: the cool
/// side of the wheel first, so the accent stays the warm note on the board.
pub const FOLDER_HUES: [f32; FOLDER_COLOURS] = [0.47, 0.37, 0.61, 0.19, 0.84, 0.03];

/// Which source language a code node belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLang {
    Rust,
    Go,
    /// TypeScript or JavaScript.
    TypeScript,
    Other,
}

/// What decides a disc's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColourKey {
    /// A vault note: the folder colouring, unchanged.
    #[default]
    Vault,
    /// A code node: a fixed hue by language, brighter for symbols than files.
    Code { lang: CodeLang, file: bool },
}

/// Code hue offsets, in turns from the theme's accent, for rust, go,
/// TypeScript and everything else. They sit between the folder hues (0.03,
/// 0.19, 0.37, 0.47, 0.61, 0.84) so a board that draws notes and code keeps
/// the two apart.
pub const CODE_HUES: [f32; 4] = [0.11, 0.28, 0.54, 0.70];

/// The language a code node is written in.
pub fn code_lang(lang: &str) -> CodeLang {
    match lang {
        "rust" => CodeLang::Rust,
        "go" => CodeLang::Go,
        "ts" | "typescript" | "tsx" | "js" | "javascript" => CodeLang::TypeScript,
        _ => CodeLang::Other,
    }
}

/// A code language's hue offset from the accent.
pub fn code_hue(lang: CodeLang) -> f32 {
    CODE_HUES[match lang {
        CodeLang::Rust => 0,
        CodeLang::Go => 1,
        CodeLang::TypeScript => 2,
        CodeLang::Other => 3,
    }]
}

/// The colour rule a node's own fields pick. A node with no `lang` is a vault
/// note and keeps today's folder colouring, even when it carries a kind such as
/// `markdown`; `kind` splits code nodes into files and symbols.
pub fn colour_key(kind: Option<&str>, lang: Option<&str>) -> ColourKey {
    let Some(lang) = lang else { return ColourKey::Vault };
    let file = matches!(kind, Some("file" | "module" | "package"));
    ColourKey::Code { lang: code_lang(lang), file }
}

/// How a link is stroked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeStroke {
    Solid,
    Dashed,
}

impl EdgeStroke {
    pub fn is_dashed(self) -> bool {
        self == Self::Dashed
    }
}

/// Dashed when either end is unresolved, which is the rule the canvas has always
/// used, or when the code graph does not assert the link (`exact == Some(false)`).
/// `None` and `Some(true)` add nothing.
pub fn edge_stroke(exact: Option<bool>, unresolved: bool) -> EdgeStroke {
    if unresolved || exact == Some(false) { EdgeStroke::Dashed } else { EdgeStroke::Solid }
}

/// [`edge_stroke`] for one edge of `scene`, so the paint list asks once per link.
pub fn edge_dashed(scene: &Scene, edge: &crate::scene::Edge) -> bool {
    let unresolved = scene.nodes[edge.from].dangling || scene.nodes[edge.to].dangling;
    edge_stroke(edge.exact, unresolved).is_dashed()
}

/// The top-level folder a note lives in, or `None` for a note at the vault root
/// and for an unresolved link, which lives nowhere.
pub fn folder_of(id: &str) -> Option<&str> {
    if id.starts_with("dangling:") {
        return None;
    }
    id.split_once('/').map(|(top, _)| top).filter(|top| !top.is_empty())
}

/// The folders with the most notes in `scene`, busiest first (ties by name), at
/// most [`FOLDER_COLOURS`] of them. Their order is their colour.
pub fn top_folders(scene: &Scene) -> Vec<(String, usize)> {
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for n in &scene.nodes {
        if let Some(folder) = folder_of(&n.id) {
            *counts.entry(folder).or_default() += 1;
        }
    }
    let mut ranked: Vec<(String, usize)> = counts.into_iter().map(|(f, c)| (f.to_string(), c)).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(FOLDER_COLOURS);
    ranked
}

/// Background stars on the board: how many, and how far they drift with a pan.
pub const STARS: usize = 220;
pub const STAR_PARALLAX: f32 = 0.06;

/// Star `i`: x and y in `0..1` of the board, and a brightness in `0..1`. A fixed
/// hash, so the sky is the same every frame and every launch.
pub fn star(i: usize) -> [f32; 3] {
    let mut h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut next = || {
        h ^= h >> 33;
        h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        h ^= h >> 29;
        (h >> 40) as f32 / (1u64 << 24) as f32
    };
    let (x, y, b) = (next(), next(), next());
    [x, y, b * b]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Node;

    fn node(id: &str) -> Node {
        Node {
            id: id.into(),
            label: id.into(),
            depth: 0,
            x: 0.,
            y: 0.,
            degree: 0,
            dangling: false,
            is_seed: false,
            kind: None,
            lang: None,
        }
    }

    #[test]
    fn busiest_folders_lead_and_root_notes_and_dangling_links_have_none() {
        let mut scene = Scene::default();
        for id in
            ["notes/a.md", "notes/b.md", "projects/c.md", "top.md", "dangling:ghost", "a/x.md", "b/y.md"]
        {
            scene.nodes.push(node(id));
        }
        let top = top_folders(&scene);
        assert_eq!(top[0], ("notes".to_string(), 2));
        assert_eq!(top.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>(), ["notes", "a", "b", "projects"]);
        assert_eq!(folder_of("top.md"), None);
        assert_eq!(folder_of("dangling:notes/x"), None);
        assert_eq!(folder_of("notes/deep/x.md"), Some("notes"));
    }

    #[test]
    fn at_most_six_folders_are_coloured() {
        let mut scene = Scene::default();
        for f in 0..10 {
            scene.nodes.push(node(&format!("f{f}/n.md")));
        }
        assert_eq!(top_folders(&scene).len(), FOLDER_COLOURS);
    }

    #[test]
    fn code_nodes_take_a_language_hue_and_vault_notes_keep_folders() {
        assert_eq!(
            colour_key(Some("markdown"), None),
            ColourKey::Vault,
            "a vault note keeps folder colouring"
        );
        assert_eq!(colour_key(None, None), ColourKey::Vault);
        assert_eq!(
            colour_key(Some("file"), Some("rust")),
            ColourKey::Code { lang: CodeLang::Rust, file: true }
        );
        assert_eq!(
            colour_key(Some("fn"), Some("rust")),
            ColourKey::Code { lang: CodeLang::Rust, file: false }
        );
        assert_eq!(colour_key(None, Some("go")), ColourKey::Code { lang: CodeLang::Go, file: false });
        assert_eq!(
            colour_key(Some("module"), Some("python")),
            ColourKey::Code { lang: CodeLang::Other, file: true }
        );
        for spelling in ["ts", "typescript", "tsx", "js", "javascript"] {
            assert_eq!(
                colour_key(Some("file"), Some(spelling)),
                ColourKey::Code { lang: CodeLang::TypeScript, file: true },
                "{spelling} maps to TypeScript"
            );
        }
        assert_eq!(code_hue(CodeLang::TypeScript), 0.54);

        // The code hues are distinct and sit away from every folder hue, so a
        // board that draws both never confuses a language with a folder.
        let langs = [CodeLang::Rust, CodeLang::Go, CodeLang::TypeScript, CodeLang::Other];
        let hues: Vec<f32> = langs.into_iter().map(code_hue).collect();
        assert_eq!(hues.len(), CODE_HUES.len());
        for (i, a) in hues.iter().enumerate() {
            for b in &hues[i + 1..] {
                assert!((a - b).abs() > 0.1, "code hues must be distinct: {a} vs {b}");
            }
            for folder in FOLDER_HUES {
                assert!((a - folder).abs() > 0.04, "code hue {a} collides with folder hue {folder}");
            }
        }
        assert_eq!(FOLDER_HUES.len(), FOLDER_COLOURS);
    }

    #[test]
    fn only_an_unresolved_end_or_an_inexact_edge_dashes_a_link() {
        assert_eq!(edge_stroke(None, false), EdgeStroke::Solid);
        assert_eq!(edge_stroke(Some(true), false), EdgeStroke::Solid);
        assert_eq!(edge_stroke(Some(false), false), EdgeStroke::Dashed);
        assert_eq!(edge_stroke(None, true), EdgeStroke::Dashed, "dangling ends kept yesterday's rule");
        assert_eq!(edge_stroke(Some(true), true), EdgeStroke::Dashed);
        assert_eq!(edge_stroke(Some(false), true), EdgeStroke::Dashed);
        assert!(edge_stroke(Some(false), false).is_dashed());
        assert!(!edge_stroke(None, false).is_dashed());
    }

    #[test]
    fn stars_are_stable_and_inside_the_board() {
        assert_eq!(star(7), star(7));
        assert_ne!(star(7), star(8));
        for i in 0..STARS {
            let [x, y, b] = star(i);
            assert!((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y) && (0.0..=1.0).contains(&b));
        }
    }
}
