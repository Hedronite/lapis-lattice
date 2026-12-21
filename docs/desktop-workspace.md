# Desktop workspace (development)

The `feat/ux` desktop surface opens a native notes workspace. It is under active development; the default CLI build does not include GPUI. Build with `--features desktop`, then run `lapis --vault /path/to/vault desktop`.

The sidebar opens folders and supported files independently of the search index. Find a note is available in the sidebar and through Ctrl/Cmd+P. Submit a query with Enter; use arrows and Enter to open a result. A fresh embedded index offers an explicit Build index action. HTTP indexing stays managed by the configured service. Backend failures and empty results are separate states.

Markdown opens in Live view. Source, Reading and Split reuse the same editor state and undo history. The file/sidebar, context and source/reading dividers are resizable; Reset layout restores default widths. On normal exit, Lapis saves tab order, active file, folder, view modes, text/reader positions, PDF page/zoom and pane widths in per-vault metadata under the app configuration directory. The next launch reads only visible document panes; hidden tabs load when selected. Missing files remain retryable/closable tabs. Invalid or unsupported session metadata is reported and retained unchanged. Session metadata contains no note text and does not replace explicit saves or provide crash recovery. Split right and Split below create document panes independently of the source/preview Split view. YAML is editable text; HTML is a static read-only reference. PDF page reading requires the packaged native runtime; see [PDF runtime packaging](pdf-runtime.md).

## Notes workflows

Commands (sidebar button, Ctrl/Cmd+K) list the note workflows over the same
operations as the CLI and TUI: new note in the current folder, today's daily /
this week's / this month's note, new note from a template, quick capture into the
inbox, a tags browser (tag, then the notes carrying it), open tasks across the
vault (Enter toggles one), move the active note to the trash bucket, restore from
trash, and the active document's HAL properties. Type to filter; Enter runs or
picks; Esc closes. Trashing needs a clean buffer: unsaved changes are kept and
reported instead.

Files changed outside the workspace (an agent, the CLI, another editor) are
noticed within about a second: the file list refreshes, a clean open document is
reloaded from disk and says so, and a document with unsaved changes keeps its
buffer and reports that the file changed. The vault watch ignores `.lapis`.

## Editing

Vim normal mode is the default. Native mouse selection and application clipboard shortcuts complement the command layer. Shift+arrow selection remains available. Supported commands in this development slice:

| Task | Keys |
| --- | --- |
| Move | h/j/k/l, arrows, w/b/e, W/B/E, 0/^/$, gg/G; counted motions |
| Insert | i/a/I/A, o/O with existing indentation; Escape returns to normal |
| Select | v for characters, V for lines; motions extend the selection |
| Change text | d/c/y plus a motion, dd/cc/yy, x, D/C/Y, r, J |
| Register paste | p/P; linewise and characterwise registers retain their distinction |
| Undo / redo | u / Ctrl+R; native undo/redo also use the same history |
| Find in document | /query, Enter, n/N |
| Explicit save | :w or Ctrl/Cmd+S |
| Close | :q or Ctrl/Cmd+W; dirty content is retained |
| Save and close | :wq or :x; closes only after a successful save if the buffer still matches |
| Discard current tab | :q! or Shift+Ctrl/Cmd+W |
| Save a copy | toolbar action or Shift+Ctrl/Cmd+S |

Yanks, deletes and changes update the workspace register and request a system clipboard copy. Native paste inserts literal text, including command-like content, normalizes CRLF to LF and creates one undo transaction. Insert-mode paste remains insert mode; a visual paste replaces the selected text. A 32 MiB limit rejects oversized payloads before insertion. Single-line command/search prompts reject multiline paste and retain the note underneath them.

Named register banks, text objects, macros, dot-repeat and continuous replace mode are not implemented yet. The displayed command state and explicit unmapped-key notices should make those limits visible. This is not a claim of complete Vim parity.

## Verification

The optional `gui-tests` feature exercises real GPUI components with a headless platform:

```sh
cargo test -p lapis-desktop --features gui-tests
```

Those checks cover command dispatch, native-widget undo, literal CRLF paste, separate prompt focus/text input, view-switch continuity and save-close success/failure. They supplement actual macOS/Linux mouse, clipboard and IME smoke; they do not prove native platform acceptance or performance thresholds.


### Live Markdown development checkpoint

Markdown opens in Live view. The block containing the caret reveals source syntax; other blocks render headings, emphasis, code, quotes and task markers. Source, Reading and Split remain available. All editing views retain the same source editor and undo history. YAML opens in Source; HTML opens in Reading.

The live surface maps pointer selection and UTF-16 input-method ranges back to source bytes. Dragging keeps the projection steady until release. Programmatic document replacements refresh the projection, and keyboard movement scrolls the caret into view. Clipboard copy contains the selected Markdown source. Both workspace Paste and platform input-handler paste normalize CRLF/lone CR to LF.

This is an implementation checkpoint, not full visual/platform acceptance. Table layout, link/task interaction, accessibility semantics, source-reveal continuity and large-document layout caching still need work; native image viewing and zero-egress Reading embeds are covered below. Headless GPUI tests cover formatted Unicode mouse selection/copy, literal paste/undo, empty notes, composition ranges and long-note caret scrolling. Physical macOS/Linux input, IME and performance evidence remain required.


## Navigation and document context

Back and Forward are available above the document tabs. On macOS use Cmd+Option+Left/Right; on Linux use Alt+Left/Right. Returning to an open tab reuses its editor, including unsaved changes, cursor, selection and undo. Failed file opens retain the current visit. Opening another file after going back starts a new history branch.

Context opens a resizable pane for the active document. It shows indexed backlinks, outgoing links, unresolved targets and properties. Resolved links open documents through the same navigation history. Refresh links repeats the canonical backend request; loading, empty and failure states are distinct. Traverse related tree requests the existing depth-two, 50-node backend traversal. An embedded backend reports its existing HTTP-only limitation instead of showing an empty tree. Tree results retain source paths and depth; truncated results are labeled.


## Workspace graph

Graph in the sidebar, or Ctrl/Cmd+Shift+G, opens the graph inside the workspace. It loads the configured embedded index on a background worker only when requested. HTTP graph snapshots currently report an explicit capability limitation; they do not switch to an unrelated embedded index. Back/Forward includes graph visits, and opening a node reuses an existing dirty editor. Missing and unresolved notes leave the current workspace intact.

Global and Local share one snapshot; Local follows the active note at depth 1–8. Hover shows a bounded text preview. Tab/Shift+Tab selects visible nodes and Enter opens the selection. Arrow keys pan; wheel or +/- zoom; 0 fits. Drag a node to pin it, right-click to release it, or use Unpin. Query, domain, unresolved-link and orphan filters, query color groups, Refresh graph and Reset filters are available above the canvas. A hidden graph stops animation and discards outdated load/preview callbacks; returning to it reuses the snapshot and camera. Successful saves invalidate its snapshot after reindexing.

### Phantom and the live code graph

The graph view's toolbar carries a `Notes` / `Code` source toggle. `Notes` is the default vault graph. `Code` loads the live code graph from a local `phantom-fractal` `v0.4.0` (`PHANTOM_PIN` `a7be9b72`) subprocess with zero daemon: discovery accepts only an executable named `phantom-fractal`. Precedence is total: an absolute `$LAPIS_PHANTOM_BINARY` when set, else `[phantom] binary` from the config (exclusive when set; a relative or non-executable configured value is refused with one warning naming only the variable/key and does not fall back), else `PATH`; only when launched inside a macOS `*.app/Contents/MacOS` bundle does it try a trailing `$HOME/.local/bin` and `/opt/homebrew/bin` fallback. Never `fract`. Probe and other non-graph calls are capped at `1 MiB` / `5s`; `graph` requests use an `8 MiB` / `15s` cap. Each call runs `phantom-fractal --json` once, and the child keeps only the allowlisted process/locale environment plus the four Phantom settings `PHANTOM_FRACTAL_DATA`, `PHANTOM_NU`, `PHANTOM_EXPECTED_HEAD` and `PHANTOM_EXPECTED_DIRTY`; tokens and everything else are cleared. A remote ssh wrapper is not the supported path: the re-check before every spawn requires the file to be named `phantom-fractal`, and the five-second probe timeout is too tight for a loaded remote host.

`Notes` keeps its vault `graph_memory`, pins and tab semantics. `Code` mode is strictly isolated: vault `graph_memory` is never read or written, vault pins stay separate from ephemeral code pins, vault invalidation marks Notes stale without reloading Code, and clicking or pressing Enter on a code node never opens a vault tab or emits `OpenNote`. When Phantom is absent, `lapis desktop --check` prints `Phantom not found` and exits 0, while the desktop shows a `Phantom not found` status card rather than a modal. An empty repository registry shows `No indexed code repositories. Run phantom-fractal index <path>, then Refresh.`; graph failures show a status card with Refresh retry.

Controls and guarantees:

- **Repo selector**: cycles available repositories and shows the active repo name with `[stale]` when that row is stale.
- **`Files` / `Symbols` toggle**: `Files` focuses a file with `--kind=file --focus=<path> --depth=N`. `Inspect symbols` (or switching to `Symbols` while a file is focused) enters the File -> Symbols drill-down: it requests an unfocused `--kind=symbol --max-nodes=2000` snapshot and filters it client-side over the `2,000`-node symbol snapshot, keeping the file's symbols and their 1-hop neighbours, preserving edges between retained nodes, and showing an honest truncation banner when the snapshot was capped. `Symbols` mode focuses a symbol server-side with `--kind=symbol --focus=<stable_key> --depth=N`.
- **`Depth 1..5` and `Clear focus`**: shown while a file, symbol or drill-down is focused; depth cycles 1 through 5, and Clear focus removes focus and drill-down and reloads the repo-wide view.
- **Preview card**: file previews are built locally from the loaded `GraphNode` and incident edges with zero subprocess spawn; symbol previews call `show --repo=<key> --id=<stable_key>` off-thread, guarded by `preview_epoch`, and display errors cleanly.
- **Honest HUD and legend**: surfaces `stale`, `inexact` / `exact: false`, human-readable `reasons` with optional counts, and `truncated` / `2,000`-node cap notices and banner. The legend shows language colour swatches (Rust, Go, TypeScript, Other) plus `Dashed = inexact / heuristic link`.
- **Lua `graph_view` parity**: Code snapshots pass through the same `load_view` / `graph_view` hook pipeline as Notes; hide and relabel edits apply, and a hook failure shows one line while drawing the unfiltered graph.

## Images and media

Standalone `jpg`, `jpeg`, `png`, `webp`, `gif` and `svg` files open in a read-only Image Viewer tab. The toolbar reports format, pixel dimensions and human file size; GIFs also show frame count and a `capped` notice when the frame budget truncates. Fit is the default (aspect-preserving, never upscaling a tiny image above 100%). Manual zoom runs `0.25x`–`8.0x` (`+`/`=`, `-`, `0` for 100%, `f` for Fit, or toolbar buttons), arrows scroll, and `b` or the toolbar toggles a theme-safe checkerboard backdrop for transparency. The viewer uses a stable image id so animated GIFs advance, and hiding or closing the tab cancels work and drops cached GPU textures through `drop_image` on both hide and release.

Decode is bounded and offline: at most 25 MiB per file, 16 MP for a static image or SVG raster, SVG width/height up to 2400 px with a 16 MP cap and external image href resolvers disabled, and animated GIFs up to 120 frames, 64 MiB total and 8 MP per frame (delays clamp to at least 20 ms with 100 ms default). SVG re-rasterization runs when rendered width changes by more than 32 px, with requested raster width clamped to 320–2400 px.

Reading view passes the note through an AST-safe sanitizer before `wiki::to_markdown_links`. Standalone local images (`![[pic.png|320]]`, `![alt](rel/pic.png)`) become cached inline image cards clamped to 64–720 px; inline local images rewrite to `[alt](<lapis-image:target>)`; non-image wiki embeds (`![[other-note]]`, `![[other-note|Alias]]`, `![[paper.pdf]]`) pass through untouched. Every remote/external Markdown image (`http://`, `https://`, `file://`, `data:`, protocol-relative `//`) and every raw HTML `<img>` tag — including multiline HTML blocks and unclosed tags — becomes `[Remote image blocked (offline): <host-or-alt>]`, so no remote fetch or `ImageNode` is created. Fenced and inline code stay verbatim. Clicking an inline card, a `lapis-image:` Reading link, or a Live `![[...]]` pill opens the standalone Image Viewer. Image tabs are read-only and show no word count in the status bar.

## Document panes

Split right and Split below create up to four document panes arranged across or down. Choose a file or tab for a new pane; opening a file already visible focuses its existing pane. Each document retains its view, cursor/selection, scroll and undo state. Click inside a pane, its title, or Next pane to focus it. Save and Vim commands apply to that pane. Ctrl/Cmd+\ creates a pane across; add Shift for down. The visible controls remain available without the shortcuts.

Drag the dividers to resize. Reset layout resets divider sizes. Closing a pane keeps its document tab and unsaved edits; closing a dirty tab remains guarded. Graph temporarily replaces the document area and preserves its arrangement. Normal-exit session version two saves pane order, focused pane, direction and sizes; version-one sessions still load. Only visible panes are opened at startup, with missing files reported in their pane and available to retry. Hidden tabs stay lazy. Documents are not mounted twice, so two views cannot silently compete to save the same file.

Nested pane layouts, same-file duplicate views, cross-platform native pane matrices and performance acceptance are still pending.


## Embedded terminal

The desktop owns a bottom terminal drawer and optional promoted terminal panes. Toggle the drawer with `` Ctrl+` `` or `Cmd+J`; drag its top edge to resize. Tabs start a direct shell or a configured multiplexer, and each tab owns a live PTY plus one terminal engine. **Promote to Pane** moves the live `Entity<TerminalView>` into the workspace pane grid; **Move to Drawer** moves it back without respawning the shell. The toolbar engine pill cycles `Auto` / `Ghostty` / `Alacritty` and restarts only the selected engine. `Auto` uses `GhosttyEngine` when `libghostty-vt` is linked or dynamically discoverable (strict absolute `LAPIS_GHOSTTY_VT_LIBRARY` override supported) and otherwise falls back to the pure-Rust `AlacrittyEngine`; `engine = "ghostty"` is strict and reports a clear error if unavailable. Capabilities advertised for Ghostty include Kitty graphics, Kitty keyboard, OSC 7501 status, and SGR-Pixels mouse reporting.

`~/.config/lapis/config.toml` supports:

```toml
[terminal]
engine = "auto"    # "auto" | "ghostty" | "alacritty"
mux = "herdr"      # "herdr" | "none" | "zellij" | "rex"
shell = "auto"     # "auto" | "fish" | "nu" | absolute executable path
scrollback = 5000  # 100..=50000
```

The default `herdr` mux degrades cleanly to a direct shell when unavailable; Herdr launches are vault-scoped (`lapis-<slug>-<hash>`), and inherited `HERDR_*` variables are removed from every child. Command Palette actions provide `Terminal: Toggle Drawer`, new shell/Fish/Nushell tabs, engine switches (`Auto`, `Ghostty`, `Alacritty`), Herdr/Zellij/Rex attach actions, `KittyBrowser` (`kb`), and explicit `Install Nushell 0.118.0 (MIT)`.

Kitty graphics follow the render-state image iterator (`IMAGE_ITERATOR=22`) and kitty storage (`KITTY_GRAPHICS=30`), keyed by the render-state image generation; RGB/RGBA/GRAY/GRAY_ALPHA inputs convert to straight-alpha BGRA. Direct (`t=d`, raw/zlib/PNG) and temporary-file (`t=t`, under the child `TMPDIR`, auto-deleted) media are enabled, while local-file (`t=f`) and shared-memory (`t=s`) media are strictly disabled and return an error reply with zero images. Storage is capped at 128 MiB; PNG decoding is bounded to 16 MP and 64 MiB and uses the library allocator; animations advance monotonically through the engine tick. Direct terminal panes show the OSC 7501 program-status pill (idle, working, blocked, done, error) when a program reports status.

A Finder-launched macOS app receives no login `PATH`: terminal launch prefers `fish` from the clean child path, then `$SHELL` or `/bin/sh`. `nu` is never shipped inside `Lapis.app` or Linux desktop tarballs. When `nu` is missing, the terminal card's **Install Nushell 0.118.0 (MIT)** action (or `lapis terminal install-nu`) performs an explicit one-click install with pinned archive SHA-256 verification, extraction, and macOS ad-hoc signing.
