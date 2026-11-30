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

This is an implementation checkpoint, not full visual/platform acceptance. Table layout, link/task interaction, image rendering, accessibility semantics, source-reveal continuity and large-document layout caching still need work. Headless GPUI tests cover formatted Unicode mouse selection/copy, literal paste/undo, empty notes, composition ranges and long-note caret scrolling. Physical macOS/Linux input, IME and performance evidence remain required.


## Navigation and document context

Back and Forward are available above the document tabs. On macOS use Cmd+Option+Left/Right; on Linux use Alt+Left/Right. Returning to an open tab reuses its editor, including unsaved changes, cursor, selection and undo. Failed file opens retain the current visit. Opening another file after going back starts a new history branch.

Context opens a resizable pane for the active document. It shows indexed backlinks, outgoing links, unresolved targets and properties. Resolved links open documents through the same navigation history. Refresh links repeats the canonical backend request; loading, empty and failure states are distinct. Traverse related tree requests the existing depth-two, 50-node backend traversal. An embedded backend reports its existing HTTP-only limitation instead of showing an empty tree. Tree results retain source paths and depth; truncated results are labeled.


## Workspace graph

Graph in the sidebar, or Ctrl/Cmd+Shift+G, opens the graph inside the workspace. It loads the configured embedded index on a background worker only when requested. HTTP graph snapshots currently report an explicit capability limitation; they do not switch to an unrelated embedded index. Back/Forward includes graph visits, and opening a node reuses an existing dirty editor. Missing and unresolved notes leave the current workspace intact.

Global and Local share one snapshot; Local follows the active note at depth 1–8. Hover shows a bounded text preview. Tab/Shift+Tab selects visible nodes and Enter opens the selection. Arrow keys pan; wheel or +/- zoom; 0 fits. Drag a node to pin it, right-click to release it, or use Unpin. Query, domain, unresolved-link and orphan filters, query color groups, Refresh graph and Reset filters are available above the canvas. A hidden graph stops animation and discards outdated load/preview callbacks; returning to it reuses the snapshot and camera. Successful saves invalidate its snapshot after reindexing.

### Phantom and the code graph

Code-graph overlays come from Phantom. Discovery looks up an executable named `phantom-fractal` only, never `fract`, and when it is absent `lapis desktop --check` prints `Phantom not found` and exits 0 while the desktop shows an empty overlay.

The supported setup for the desktop is a local binary: put `phantom-fractal` on `PATH`, or set `LAPIS_PHANTOM_BINARY` to an absolute path. Give the binary its own data directory with `PHANTOM_FRACTAL_DATA`; that variable reaches the child, and so do `PHANTOM_NU`, `PHANTOM_EXPECTED_HEAD` and `PHANTOM_EXPECTED_DIRTY`, the settings the binary reads. Everything else is cleared from the child's environment, tokens included, whatever its name.

A remote ssh wrapper is not the supported path, and two measured limits say why. Lapis gives one call a fixed five-second `TIMEOUT`; against a host at load 67, two of six `phantom-fractal --json version` calls finished in 5.96 s and 7.89 s, so they were stopped. And the re-check before every spawn requires the file to be named `phantom-fractal`, so a wrapper named otherwise is refused. A wrapper does authenticate when the key is a file, because `HOME` and `PATH` pass and OpenSSH finds `~` through the password database; it fails only for an agent-only key, since `SSH_AUTH_SOCK` is cleared, and then it fails fast with `Permission denied (publickey)`.

This remains a development checkpoint. Graph state is retained while the workspace runs, but is not yet persisted across launches. Native Linux, dense graph readability, full mouse/keyboard accessibility and measured frame/memory budgets remain acceptance work.


## Document panes

Split right and Split below create up to four document panes arranged across or down. Choose a file or tab for a new pane; opening a file already visible focuses its existing pane. Each document retains its view, cursor/selection, scroll and undo state. Click inside a pane, its title, or Next pane to focus it. Save and Vim commands apply to that pane. Ctrl/Cmd+\ creates a pane across; add Shift for down. The visible controls remain available without the shortcuts.

Drag the dividers to resize. Reset layout resets divider sizes. Closing a pane keeps its document tab and unsaved edits; closing a dirty tab remains guarded. Graph temporarily replaces the document area and preserves its arrangement. Normal-exit session version two saves pane order, focused pane, direction and sizes; version-one sessions still load. Only visible panes are opened at startup, with missing files reported in their pane and available to retry. Hidden tabs stay lazy. Documents are not mounted twice, so two views cannot silently compete to save the same file.

Nested pane layouts, same-file duplicate views, cross-platform native pane matrices and performance acceptance are still pending.
