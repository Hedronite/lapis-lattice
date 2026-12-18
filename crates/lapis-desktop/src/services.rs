//! Host operations injected by the binary; desktop never owns a second writer or ranker.

use serde_json::Value;
pub type ArcCancel = std::sync::Arc<std::sync::atomic::AtomicBool>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Markdown,
    Yaml,
    Html,
    Pdf,
    /// Image file decoded by the bounded host decoder.
    Image,
    Source,
}

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: String,
    pub name: String,
    pub directory: bool,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub path: String,
    pub kind: FileKind,
    pub title: String,
    pub text: String,
    /// Exact original file, retained for optimistic concurrency and opaque HAL fields.
    pub original: String,
    pub properties: Value,
    pub readonly: bool,
}

#[derive(Debug, Clone)]
pub struct ContextLink {
    pub path: Option<String>,
    pub label: String,
    pub direction: String,
}
#[derive(Debug, Clone)]
pub struct ContextTree {
    pub seed: String,
    pub nodes: Vec<(String, u32)>,
    pub truncated: bool,
}

pub struct SearchPage {
    pub hits: Vec<lapis_lattice::Hit>,
    pub modalities: Vec<String>,
    pub indexed_documents: u64,
    pub can_build_index: bool,
}

/// One indexed code repository reported by Phantom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRepo {
    /// Stable repository key used in graph requests.
    pub key: String,
    /// Display name.
    pub name: String,
    /// Inferred language label (`rust`, `go`, `ts` or `other`).
    pub lang: String,
    /// Number of indexed files.
    pub files: u64,
    /// Number of indexed symbols.
    pub symbols: u64,
    /// Whether the index is older than the source tree.
    pub stale: bool,
}

/// Which code-graph nodes a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CodeGranularity {
    /// One node per file.
    Files,
    /// One node per symbol.
    Symbols,
}

/// One desktop code-graph request, independent of GPUI and the Phantom CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeGraphRequest {
    /// Stable repository key.
    pub repo: String,
    /// File or symbol nodes.
    pub granularity: CodeGranularity,
    /// Optional focus node (a file path or stable symbol key).
    pub focus: Option<String>,
    /// Optional traversal depth (1..=5).
    pub depth: Option<u32>,
    /// Node cap for the snapshot.
    pub max_nodes: u32,
}

/// One reason a code graph is not exact, with an optional count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeReason {
    /// Machine-readable reason code.
    pub code: String,
    /// Human-readable explanation.
    pub message: String,
    /// Optional number of affected edges or nodes.
    pub count: Option<u64>,
}

/// A code snapshot plus the host's truthfulness metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct CodeGraphReply {
    /// The returned snapshot.
    pub snapshot: lapis_lattice::GraphSnapshot,
    /// Whether every edge in the snapshot is exact.
    pub exact: bool,
    /// Whether the repository index is stale.
    pub stale: bool,
    /// Why the snapshot is not exact, if any.
    pub reasons: Vec<CodeReason>,
}

#[derive(Debug, Clone)]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
}
#[derive(Debug, Clone)]
pub struct TaskRow {
    pub id: String,
    pub path: String,
    pub line: Option<usize>,
    pub content: String,
    pub checked: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Daily,
    Weekly,
    Monthly,
}

/// Blocking operations. Call on a background executor, never during GPUI paint/input.
pub trait WorkspaceServices: Send + Sync {
    fn load_session(&self) -> Result<Option<crate::session::Session>, String> {
        Ok(None)
    }
    fn save_session(&self, _session: &crate::session::Session) -> Result<(), String> {
        Ok(())
    }

    fn directory(&self, path: &str) -> Result<Vec<FileEntry>, String>;
    fn read(&self, path: &str) -> Result<Document, String>;
    fn save(&self, document: &Document, text: &str) -> Result<Document, String>;
    fn save_copy(&self, document: &Document, text: &str) -> Result<Document, String>;
    fn search(&self, query: &str) -> Result<SearchPage, String>;
    /// Keyword-only search that never waits on an embedder. The palette shows it
    /// first and replaces it with [`Self::search`] when that arrives.
    fn search_fast(&self, query: &str) -> Result<SearchPage, String> {
        self.search(query)
    }
    fn reindex(&self, path: &str) -> Result<(), String>;
    fn build_index(&self) -> Result<u64, String>;
    /// The vault path a `[[wikilink]]` target names, `None` when nothing matches.
    /// More than one match is an error that lists the candidates.
    fn resolve_link(&self, _target: &str) -> Result<Option<String>, String> {
        Err("Links cannot be followed in this service".into())
    }
    fn links(&self, _path: &str) -> Result<Vec<ContextLink>, String> {
        Err("Link context is unavailable in this service".into())
    }
    fn graph_snapshot(&self) -> Result<lapis_lattice::GraphSnapshot, String> {
        Err("Graph snapshots are unavailable in this service".into())
    }
    fn graph_preview(&self, _path: &str) -> Result<String, String> {
        Err("Graph previews are unavailable in this service".into())
    }
    /// Indexed code repositories reported by Phantom.
    ///
    /// # Errors
    ///
    /// Returns the host's error when Phantom is absent or cannot answer.
    fn code_repos(&self) -> Result<Vec<CodeRepo>, String> {
        Err("Code graph is unavailable in this service".into())
    }
    /// Fetch one code graph with truthfulness metadata.
    ///
    /// # Errors
    ///
    /// Returns the host's error when Phantom is absent or cannot answer.
    fn code_graph(&self, _req: &CodeGraphRequest) -> Result<CodeGraphReply, String> {
        Err("Code graph is unavailable in this service".into())
    }
    /// Fetch one symbol's formatted preview.
    ///
    /// # Errors
    ///
    /// Returns the host's error when Phantom is absent or cannot answer.
    fn code_preview(&self, _repo: &str, _symbol_id: &str) -> Result<String, String> {
        Err("Code preview is unavailable in this service".into())
    }
    fn tree(&self, _path: &str) -> Result<ContextTree, String> {
        Err("Tree retrieval is unavailable in this service".into())
    }
    fn pdf_page(&self, _path: &str, _page: u32, _width: u32, _cancel: ArcCancel) -> Result<PdfPage, String> {
        Err("PDF page rendering is unavailable in this service".into())
    }
    /// Decode one vault image with the host's bounded decoder.
    ///
    /// # Errors
    ///
    /// Returns the host's error when the path is outside the vault, is not an
    /// image, or image decoding is unavailable in this service.
    fn read_image(&self, _path: &str, _target_width: u32) -> Result<ImageData, String> {
        Err("Image viewing is unavailable in this service".into())
    }
    /// Resolve an image target from a note, vault root or unique basename.
    ///
    /// # Errors
    ///
    /// Returns the host's error when the target is ambiguous or resolution is
    /// unavailable in this service.
    fn resolve_image(&self, _from_note: &str, _target: &str) -> Result<Option<String>, String> {
        Err("Image links are unavailable in this service".into())
    }

    // Notes workflows. Each returns the vault-relative path it produced or acted on.
    fn templates(&self) -> Result<Vec<TemplateInfo>, String> {
        Err("Templates are unavailable in this service".into())
    }
    fn create_note(&self, _title: &str, _folder: &str, _template: Option<&str>) -> Result<String, String> {
        Err("Creating notes is unavailable in this service".into())
    }
    fn periodic(&self, _period: Period) -> Result<String, String> {
        Err("Periodic notes are unavailable in this service".into())
    }
    fn capture(&self, _text: &str) -> Result<String, String> {
        Err("Quick capture is unavailable in this service".into())
    }
    fn tags(&self) -> Result<Vec<(String, u64)>, String> {
        Err("Tags are unavailable in this service".into())
    }
    fn tagged(&self, _tag: &str) -> Result<Vec<String>, String> {
        Err("Tags are unavailable in this service".into())
    }
    fn tasks(&self) -> Result<Vec<TaskRow>, String> {
        Err("Tasks are unavailable in this service".into())
    }
    /// Returns the task's new checked state.
    fn toggle_task(&self, _id: &str) -> Result<bool, String> {
        Err("Tasks are unavailable in this service".into())
    }
    /// Returns where the note went.
    fn trash(&self, _path: &str) -> Result<String, String> {
        Err("Trash is unavailable in this service".into())
    }
    fn trash_list(&self) -> Result<Vec<String>, String> {
        Err("Trash is unavailable in this service".into())
    }
    /// Returns the restored path.
    fn restore(&self, _trashed: &str) -> Result<String, String> {
        Err("Trash is unavailable in this service".into())
    }
    /// Vault-relative paths changed outside the workspace since the last call. A
    /// service without a watcher returns nothing.
    fn changed_paths(&self) -> Vec<String> {
        vec![]
    }
}

/// Image container format understood by the bounded host decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageFormat {
    /// JPEG still image.
    Jpeg,
    /// PNG still image.
    Png,
    /// WebP still image.
    Webp,
    /// GIF image or animation.
    Gif,
    /// SVG vector image rendered offline.
    Svg,
}

/// One decoded image frame in straight-alpha BGRA byte order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageFrame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Display delay in milliseconds (at least 20 on animated frames).
    pub delay_ms: u32,
    /// Row-major BGRA pixels, `width * height * 4` bytes.
    pub bgra: Vec<u8>,
}

/// Decoded image bytes from the host, ready for a GPUI `RenderImage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageData {
    /// Canvas width in pixels.
    pub width: u32,
    /// Canvas height in pixels.
    pub height: u32,
    /// Source image format.
    pub format: ImageFormat,
    /// Raw source file size in bytes.
    pub byte_len: u64,
    /// One or more BGRA frames.
    pub frames: Vec<ImageFrame>,
    /// True when an animated GIF stopped at the frame or byte cap.
    pub truncated_frames: bool,
    /// File revision fingerprint from the host.
    pub revision: String,
}

/// Pixel dimensions are bounded independently of the document's page count.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct PdfPageInfo {
    pub page: u32,
    pub pages: u32,
    pub width: u32,
    pub height: u32,
    pub text: String,
}
#[derive(Debug)]
pub struct PdfPage {
    pub info: PdfPageInfo,
    pub bgra: Vec<u8>,
    pub revision: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Defaults;

    impl WorkspaceServices for Defaults {
        fn directory(&self, _path: &str) -> Result<Vec<FileEntry>, String> {
            Ok(Vec::new())
        }
        fn read(&self, _path: &str) -> Result<Document, String> {
            Err("read is required".into())
        }
        fn save(&self, _document: &Document, _text: &str) -> Result<Document, String> {
            Err("save is required".into())
        }
        fn save_copy(&self, _document: &Document, _text: &str) -> Result<Document, String> {
            Err("save_copy is required".into())
        }
        fn search(&self, _query: &str) -> Result<SearchPage, String> {
            Err("search is required".into())
        }
        fn reindex(&self, _path: &str) -> Result<(), String> {
            Ok(())
        }
        fn build_index(&self) -> Result<u64, String> {
            Ok(0)
        }
    }

    /// # Panics
    /// Panics when the default service answers unexpectedly.
    #[test]
    fn code_graph_defaults_are_meaningful_errors() {
        let service = Defaults;
        assert_eq!(service.code_repos().unwrap_err(), "Code graph is unavailable in this service");
        let request = CodeGraphRequest {
            repo: "demo-rust-01234567".into(),
            granularity: CodeGranularity::Files,
            focus: None,
            depth: None,
            max_nodes: 2000,
        };
        assert_eq!(service.code_graph(&request).unwrap_err(), "Code graph is unavailable in this service");
        assert_eq!(
            service.code_preview("demo-rust-01234567", "crates/core/src/lib.rs#Gate#struct#0").unwrap_err(),
            "Code preview is unavailable in this service"
        );
    }

    /// # Panics
    /// Panics when the plain types lose their fields.
    #[test]
    fn code_graph_types_keep_plain_fields() {
        let repo = CodeRepo {
            key: "demo-rust-01234567".into(),
            name: "demo-rust".into(),
            lang: "rust".into(),
            files: 12,
            symbols: 345,
            stale: true,
        };
        assert_eq!(
            (repo.key.as_str(), repo.name.as_str(), repo.lang.as_str(), repo.files, repo.symbols, repo.stale),
            ("demo-rust-01234567", "demo-rust", "rust", 12, 345, true)
        );
        let reason = CodeReason { code: "truncated".into(), message: "cap reached".into(), count: Some(7) };
        assert_eq!(
            (reason.code.as_str(), reason.message.as_str(), reason.count),
            ("truncated", "cap reached", Some(7))
        );
        let reply = CodeGraphReply {
            snapshot: lapis_lattice::GraphSnapshot {
                generated_at: "fixture".into(),
                vault: repo.key,
                truncated: true,
                nodes: Vec::new(),
                edges: Vec::new(),
            },
            exact: false,
            stale: true,
            reasons: vec![reason],
        };
        assert!(!reply.exact && reply.stale && reply.snapshot.truncated && reply.reasons.len() == 1);
        assert_eq!(CodeGranularity::Files, CodeGranularity::Files);
        assert_ne!(CodeGranularity::Files, CodeGranularity::Symbols);
        assert_eq!(CodeGranularity::Symbols, CodeGranularity::Symbols);
    }

    /// # Panics
    /// Panics when an existing default answers unexpectedly.
    #[test]
    fn existing_optional_workspace_defaults_stay_available() {
        let service = Defaults;
        assert!(service.load_session().unwrap().is_none());
        assert!(service.save_session(&crate::session::Session::default()).is_ok());
        assert_eq!(service.search_fast("x").err().as_deref(), Some("search is required"));
        assert_eq!(service.resolve_link("a").unwrap_err(), "Links cannot be followed in this service");
        assert_eq!(service.links("a.md").unwrap_err(), "Link context is unavailable in this service");
        assert_eq!(service.graph_snapshot().unwrap_err(), "Graph snapshots are unavailable in this service");
        assert_eq!(
            service.graph_preview("a.md").unwrap_err(),
            "Graph previews are unavailable in this service"
        );
        assert_eq!(service.tree("a.md").unwrap_err(), "Tree retrieval is unavailable in this service");
        let cancel = ArcCancel::default();
        assert_eq!(
            service.pdf_page("a.pdf", 0, 10, cancel).unwrap_err(),
            "PDF page rendering is unavailable in this service"
        );
        assert_eq!(service.templates().unwrap_err(), "Templates are unavailable in this service");
        assert_eq!(
            service.create_note("a", "", None).unwrap_err(),
            "Creating notes is unavailable in this service"
        );
        assert_eq!(
            service.periodic(Period::Daily).unwrap_err(),
            "Periodic notes are unavailable in this service"
        );
        assert_eq!(service.capture("x").unwrap_err(), "Quick capture is unavailable in this service");
        assert_eq!(service.tags().unwrap_err(), "Tags are unavailable in this service");
        assert_eq!(service.tagged("x").unwrap_err(), "Tags are unavailable in this service");
        assert_eq!(service.tasks().unwrap_err(), "Tasks are unavailable in this service");
        assert_eq!(service.toggle_task("x").unwrap_err(), "Tasks are unavailable in this service");
        assert_eq!(service.trash("a.md").unwrap_err(), "Trash is unavailable in this service");
        assert_eq!(service.trash_list().unwrap_err(), "Trash is unavailable in this service");
        assert_eq!(service.restore("a.md").unwrap_err(), "Trash is unavailable in this service");
        assert!(service.changed_paths().is_empty());
    }

    /// # Panics
    /// Panics when the plain image types lose their fields.
    #[test]
    fn image_types_keep_plain_fields() {
        let frame = ImageFrame { width: 2, height: 1, delay_ms: 100, bgra: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        assert_eq!((frame.width, frame.height, frame.delay_ms), (2, 1, 100));
        assert_eq!(frame.bgra.len(), 8);
        let data = ImageData {
            width: 2,
            height: 1,
            format: ImageFormat::Png,
            byte_len: 42,
            frames: vec![frame],
            truncated_frames: false,
            revision: "rev".into(),
        };
        assert_eq!((data.width, data.height, data.format, data.byte_len), (2, 1, ImageFormat::Png, 42));
        assert_eq!(data.frames.len(), 1);
        assert!(!data.truncated_frames);
        assert_eq!(data.revision, "rev");
        let formats =
            [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Webp, ImageFormat::Gif, ImageFormat::Svg];
        assert_eq!(formats.len(), 5);
        assert_eq!(ImageFormat::Jpeg, ImageFormat::Jpeg);
        assert_ne!(ImageFormat::Png, ImageFormat::Svg);
    }

    /// # Panics
    /// Panics when the image workspace defaults answer unexpectedly.
    #[test]
    fn image_workspace_defaults_stay_available() {
        let service = Defaults;
        assert_eq!(
            service.read_image("a.png", 800).unwrap_err(),
            "Image viewing is unavailable in this service"
        );
        assert_eq!(
            service.resolve_image("a.md", "a.png").unwrap_err(),
            "Image links are unavailable in this service"
        );
    }
}
