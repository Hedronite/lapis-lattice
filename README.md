<p align="center">
  <img src="assets/lapis-poster.jpg" alt="Lapis" width="360">
</p>

<p align="center">
  <strong>Local Markdown vault for humans and agents.</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-809DAF?style=flat&colorA=1F2D68" alt="MIT"></a>
  <a href="#status"><img src="https://img.shields.io/badge/Status-beta-809DAF?style=flat&colorA=1F2D68" alt="beta"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-stable-809DAF?style=flat&colorA=1F2D68&logo=rust&logoColor=809DAF" alt="Rust"></a>
  <a href="https://hedronite.com"><img src="https://img.shields.io/badge/org-hedronite.com-809DAF?style=flat&colorA=1F2D68" alt="org"></a>
</p>

<p align="center">
  Built by <a href="https://github.com/VirtualMachinist">VirtualMachinist</a>.
</p>

---

> **Status:** In production use as daily-driver / dogfood Markdown vault (TUI/CLI/MCP + embedded FTS5). Hardening: beta. This tree is `0.8.1`. The previous GitHub Release and crates.io `lapis-lattice` are `0.4.2`. Not a toy reference.


Lapis is a notes vault for people who work with agents. Notes stay ordinary Markdown files in a folder you own. A TUI, a JSON CLI, a skill, and an MCP server share those files. Search and hop-1 neighbors use an **embedded SQLite + FTS5** index at `<vault>/.lapis/lattice.sqlite` (`meta.producer = lapis-lattice`). An HTTP lattice is opt-in (`lattice.mode = http`).

No hosted notes service. Files are the source of truth.

## What it is

| Face | For | Speaks |
|---|---|---|
| **TUI** | you | Vim, preview, tasks, Kanban, dailies, templates, hop-1 graph pane |
| **CLI** | scripts and agents | `lapis --json` |
| **Skill** | coding agents (default) | `.agents/skills/lapis/` over `lapis --json` |
| **MCP** | harnesses that defer tool schemas, or have no shell | `lapis mcp` over stdio |
| **Desktop** | macOS (Apple Silicon) / Linux (Omarchy) | `lapis desktop` — off in the default CLI asset; GPUI workspace with the vault graph and live Phantom Code Graph (gpui-omarchy). |

## Agent use: skills + CLI first, MCP still shipped

The default way for an agent to use Lapis is the bundled skill in
`.agents/skills/lapis/`: a short `SKILL.md` the harness reads to decide when to use
it, plus a Nushell body (`lapis.nu`) that calls `lapis --json`. The body needs
`nu` and `lapis` on `PATH`. The same bytes are regular files at
`.claude/skills/lapis/`, `.grok/skills/lapis/`, and `.cursor/skills/lapis/`.
`scripts/sync-skills` rewrites those copies from `.agents/skills/`. The MCP
server (`lapis mcp`) is still built and shipped, and works the same as before.

Why the skill is the default:

- **Context.** An MCP server adds every tool's name, description and input
  schema to the model's context, often on every request, whether or not the
  tools are used. Many harnesses can only turn a whole server on or off. A
  skill costs a few dozen tokens of description until it is used.
- **Determinism.** The skill body is fixed code over a versioned JSON
  contract, so results are the same each time.
- **Small models.** Local models with short context windows feel the schema
  cost most.

Use the MCP server when your harness defers or filters MCP tool schemas
(loading them only on demand, or letting you enable single tools), or when
the client has no shell.

A checkout already has the project copies. To install the skill for every
project on one machine, copy `.agents/skills/lapis/` into a user skills
directory (for example `~/.agents/skills/` or `~/.claude/skills/`).

## Install

Repo: [Hedronite/lapis-lattice](https://github.com/Hedronite/lapis-lattice).

| Artifact | Install | What you get |
|---|---|---|
| **CLI / TUI / MCP** (`lapis` binary) | `install.sh` or `cargo install --git … --bin lapis` | The app: vault, TUI, JSON CLI, MCP |
| **Desktop app** (`Lapis.app` / Linux `.desktop`) | Desktop Release archive (macOS arm64 / Linux x64) or build with `--features desktop` | Native notes workspace with graph, code graph and media viewer |
| **Engine library** (`lapis-lattice`) | `cargo add lapis-lattice` (this tree: `0.8.1`; crates.io until publish: `0.4.2`) | Embedded SQLite+FTS5 index crate — no `lapis` binary |

**One command** — `install.sh` downloads the latest GitHub Release binary (currently `v0.4.2`, `lapis --version` → `0.4.2`) for Apple Silicon, Linux x64, or Linux arm64. Rust is only needed if there is no asset for your machine (Intel Mac today):

```bash
curl -fsSL https://raw.githubusercontent.com/Hedronite/lapis-lattice/main/scripts/install.sh | bash
```

Or, from source (app binary):

```bash
cargo install --git https://github.com/Hedronite/lapis-lattice --locked --bin lapis
lapis init ~/Notes
```

Engine only (library, not the app). This tree is `0.8.1`. crates.io remains `0.4.2` until this version is published.

```bash
cargo add lapis-lattice@0.4.2
```

`init` records the vault in `~/.config/lapis/config.toml`, so a bare `lapis`
finds it. `--vault` and `$LAPIS_VAULT` override it per command. A second
`init` of a different path creates that vault but does **not** retarget the
config; use `--vault` / `$LAPIS_VAULT`, or edit the `vault` key.

Do **not** run `cargo install lapis` (someone else’s yanked crate), `brew install lapis` (no formula or tap yet), or anything from `lapis.sh` (not us).

**macOS (Apple Silicon).** The Release binary is ad-hoc / linker-signed, not Developer ID + notarized. `curl | bash` is the supported path. A browser download of `lapis-darwin-arm64.tar.gz` is quarantined; Gatekeeper/`spctl` will reject it until you clear the flag and (if needed) ad-hoc sign:

```bash
xattr -d com.apple.quarantine ./lapis
codesign -s - -f ./lapis
```

### Desktop app (macOS arm64 and Linux x64)

Desktop Release assets are separate from the CLI binaries:

- `lapis-desktop-darwin-arm64.tar.gz` — `Lapis.app` with a 10-size `Lapis.icns`, optional bundled PDFium (`Contents/Frameworks/libpdfium.dylib` plus notices and `pdfium-runtime.json` under `Contents/Resources/pdfium/`), bundled `libghostty-vt.1.1.0.dylib` with preserved `.1`/`.dylib` symlinks and license under `Contents/Resources/licenses/`, and inside-out ad-hoc signatures. No `nu` binary is bundled.
- `lapis-desktop-linux-x64.tar.gz` — `lapis`, `libghostty-vt.so.1.1.0` with `.so.1`/`.so` symlinks, `libghostty-vt-LICENSE`, `libghostty-vt-manifest.json`, `libpdfium.so`, `pdfium/`, `lapis.desktop`, `lapis-app-icon.png` and `install-desktop-linux.sh`. No `nu` binary is bundled.

Run `lapis init ~/Notes` once before launching from Finder: a Finder-launched app has no shell arguments, so the first-run config must already record the vault. From a source checkout:

```bash
cargo build --release --locked --bin lapis --features desktop
python3 scripts/ghostty-vt-runtime.py --out-dir dist/ghostty-vt --zig /path/to/zig-0.17.0
python3 scripts/pdfium-runtime.py --platform mac-arm64 --destination dist/pdfium
scripts/bundle-macos.sh --binary target/release/lapis --pdfium-dir dist/pdfium --ghostty-vt-dir dist/ghostty-vt --install
```

`scripts/ghostty-vt-runtime.py` verifies Zig `0.17.0` (via `--zig`, `ZIG`, or `zig-0.17.0`/`zig` on `PATH`), downloads and SHA-256-verifies the pinned `libghostty-vt 1.1.0` source and offline dependency tarballs, builds with `--system`, and emits only the dynamic library, relative symlink chain, MIT `LICENSE` and `manifest.json` (never `.pc` or CMake build files; pass `--static` to also copy `libghostty-vt.a` for `--features terminal-ghostty` builds). `bundle-macos.sh --install` writes `/Applications/Lapis.app` unless `--out` is given. On Linux extract `lapis-desktop-linux-x64.tar.gz` and run its `install-desktop-linux.sh` (or build with `--features desktop`, prepare `python3 scripts/ghostty-vt-runtime.py --out-dir dist/ghostty-vt`, `python3 scripts/pdfium-runtime.py --platform linux-x64 --destination dist/pdfium-linux`, and run `scripts/install-desktop-linux.sh --ghostty-vt-dir dist/ghostty-vt --pdfium-dir dist/pdfium-linux`). The Linux installer writes `lapis`, the sibling `libghostty-vt.so.1.1.0` chain + `libghostty-vt-LICENSE`, optional `libpdfium.so`/`pdfium/`, the hicolor icon and a rewritten `lapis.desktop` under the current user's directories.

### Embedded terminal

Desktop terminals live in a bottom drawer (`` Ctrl+` `` or `Cmd+J`) with tabs, drag-resizable height and session scrollback. **Promote to Pane** moves a live terminal into a workspace pane; **Move to Drawer** returns the same live session without respawning. The toolbar has a click-to-cycle **engine pill** (`Auto` → `Ghostty` → `Alacritty`); `Auto` prefers `GhosttyEngine` when `libghostty-vt` is available and falls back cleanly to the pure-Rust `AlacrittyEngine`, while an explicit Ghostty request reports a clear error when the runtime is unavailable. `[terminal]` in `~/.config/lapis/config.toml` configures:

```toml
[terminal]
engine = "auto"      # "auto" | "ghostty" | "alacritty"
mux = "herdr"        # "herdr" | "none" | "zellij" | "rex"
shell = "auto"       # "auto" | "fish" | "nu" | absolute executable path
scrollback = 5000    # clamped to 100..=50000
```

The default `herdr` mux degrades to a direct shell when absent; Herdr sessions are vault-scoped and `HERDR_*` variables are stripped from children. Palette actions launch shells, attach Herdr/Zellij/Rex, toggle the drawer and open `KittyBrowser` (`kb`) on `GhosttyEngine`. Kitty graphics draw strictly from the render-state image iterator with generation-keyed texture caching; direct (`t=d`, including zlib and PNG) and temporary-file (`t=t`, scoped to the child `TMPDIR` and auto-deleted) media are enabled, while local-file (`t=f`) and shared-memory (`t=s`) media are strictly disabled with error replies. Storage is capped at 128 MiB, PNG decode at 16 MP / 64 MiB (straight 8-bit RGBA), and graphics animations advance via the engine tick. Direct panes show an **OSC 7501 program-status pill** (idle/working/blocked/done/error) when a program reports status. `LAPIS_GHOSTTY_VT_LIBRARY` is a strict absolute override for the dynamic library; `--features terminal-ghostty` supports static linkage when built with `LAPIS_GHOSTTY_VT_STATIC_DIR`.

On macOS a Finder-launched app has no shell path: Lapis prefers `fish` from its clean `PATH` and falls back to `$SHELL`/`/bin/sh`. **Nushell is never bundled**. The toolbar terminal card offers **Install Nushell 0.118.0 (MIT)** when `nu` is missing (also `lapis terminal install-nu`): it performs an explicitly confirmed download, SHA-256 verification, extraction, and macOS ad-hoc signing.

macOS bundles are ad-hoc signed, not Developer ID notarized. If a browser download is quarantined, clear the flag and re-sign ad hoc:

```bash
xattr -dr com.apple.quarantine /Applications/Lapis.app
codesign --force --deep --sign - /Applications/Lapis.app
```

Full contract: [docs/install.md](docs/install.md).

## First run

There is **no implicit default vault**: nothing is guessed. A bare `lapis` with no `--vault`, no `$LAPIS_VAULT` and no config `vault` exits 1 and tells you to run `lapis init <path>`, which creates a vault and records it so the next run resolves.

Default search, list, neighbors (hop-1), and doctor talk to the embedded index. They open **no listening socket**. Hop-2 ego and `tree-retrieve` on embedded say they require `lattice.mode = http` rather than failing empty.

Search is keyword (BM25) until you name an embedder. With [Ollama](https://ollama.com) running, add this to `~/.config/lapis/config.toml` and run `lapis reindex --all`; `search` is then hybrid (BM25 + vectors):

```toml
[embedder]
provider = "ollama"            # or "auto", or "none"
model = "nomic-embed-text"
ollama_url = "http://127.0.0.1:11434"
timeout_ms = 5000              # per query; index_timeout_ms (120000) per batch
mcp = "search"                 # what an MCP client may send: "search", "all" or "off"
```

The index covers Markdown, HTML and YAML under the vault root, except `.git`, `.obsidian`, `.lapis`, `node_modules`, `.venv` and `target`. A folder that holds its own `.lapis/` or `.obsidian/` is another vault and is left to its own index. For generated output that lives inside the vault, such as test fixtures or build logs, list gitignore patterns in `.lapisignore` at the vault root. Then run `lapis reindex --all`:

```text
# .lapisignore
evidence/runtime/
*.generated.md
```

If Ollama is down or slow, search falls back to BM25 and the stored vectors stay; `lapis reindex --vectors` later embeds whatever was missed. `search --embedder none` skips the vector arm for one query. `lapis doctor` reports the embedder, how many chunks have vectors, and one query round trip.

Only `reindex --all`, `reindex --vectors`, `doctor` and the TUI and desktop build actions ask Ollama for a model's width or switch the index to a newly configured model. Other commands use the space the index already records, or stay keyword-only until a reindex settles it. Note text goes only to `ollama_url`, and lapis never follows a redirect from it. `doctor` and the reindex commands warn when that URL is plain `http` to a host other than this machine, because notes then cross the network unencrypted.

`mcp` bounds what a `lapis mcp` client can make lapis send. With `search`, the default, its queries are embedded, but a note it writes is indexed keyword-only until `lapis reindex --vectors` embeds it. `all` embeds those notes as they are written. `off` keeps MCP keyword-only.

### HTTP lattice

The embedded index is the default. `lattice.mode = "http"` in config, `--lattice URL`, or `$LAPIS_LATTICE_URL` point lapis at a lattice HTTP service instead (default URL `http://127.0.0.1:8080`). `$LAPIS_LATTICE_URL` overrides the config URL, and the gate that checks notes as they are written reads the same service. If the URL carries credentials (`https://user:password@host`), they are a secret: lapis strips them from what it prints and caches, but anything that can read your environment or config file can read them. Prefer `https` for any host other than this machine.

```text
lapis init ~/Notes
lapis --vault ~/Notes
lapis --vault ~/Notes --json search welcome
lapis --vault ~/Notes --json search welcome --rerank-jev
lapis --vault ~/Notes --json list
lapis --vault ~/Notes doctor
```

## Desktop and Phantom integration

`lapis desktop` (built with `--features desktop`; off in the default CLI asset) opens the GPUI workspace. The graph view carries a `Notes` / `Code` source toggle in its toolbar: `Notes` stays the default vault graph, and `Code` loads the live code graph from a local `phantom-fractal` `v0.4.0` (`PHANTOM_PIN` `a7be9b72`) subprocess. Discovery accepts only an executable named `phantom-fractal`: an absolute `$LAPIS_PHANTOM_BINARY` when set, otherwise `[phantom] binary` from the config, otherwise `PATH`; only when launched inside a macOS `*.app/Contents/MacOS` bundle does it try a trailing `$HOME/.local/bin` then `/opt/homebrew/bin` fallback. Never `fract`. A configured path that is relative or not an executable `phantom-fractal` is refused with a warning naming only the variable or config key and does not fall back. Lapis talks to Phantom directly with zero daemon and no Phantom database access. Probe and non-graph calls are capped at `1 MiB` / `5s`, while `graph` calls use an `8 MiB` / `15s` cap; each call runs `phantom-fractal --json` once with an allowlisted child environment. If Phantom is absent, `lapis desktop --check` prints `Phantom not found` and exits 0, and the desktop shows a graceful `Phantom not found` status card instead of a modal or crash.

In `Code` mode the toolbar provides a repo selector with a `[stale]` marker, a `Files` / `Symbols` granularity toggle, and focus `Depth 1..5` plus `Clear focus` controls. Clicking or pressing Enter on a `Files` node focuses it with `--kind=file --focus=<path> --depth=N`; `Inspect symbols` drills into that file with a client-side filter over a `2,000`-node symbol snapshot, keeping the file's symbols and their 1-hop neighbours with an honest truncation banner when capped. In `Symbols` mode, selecting a symbol focuses it server-side with `--kind=symbol --focus=<stable_key> --depth=N`. The preview card builds a file preview locally from the `GraphNode` and incident edges with zero subprocess spawn, while symbol previews run off-thread through `show --id=<stable_key>`. The honest HUD surfaces `stale`, `exact: false` / `inexact`, `reasons` with optional counts, and `truncated` / `2,000`-node cap notices; the legend shows language colour swatches for Rust, Go, TypeScript and Other plus a dashed key for inexact/heuristic edges. Both `Notes` and `Code` snapshots pass through the same Lua `graph_view` pipeline. Absent Phantom, an empty repository registry and graph errors render status cards with refresh guidance.

### Desktop media

The workspace opens standalone `jpg`, `jpeg`, `png`, `webp`, `gif` and `svg` files in a read-only Image Viewer tab. The toolbar shows format, dimensions and human file size (GIF adds frame count and a `capped` notice when the frame budget truncates). Fit is the default: it preserves aspect ratio and never upscales a small image above 100%. Manual zoom covers `0.25x`–`8.0x` (`+`/`=`, `-`, `0` for 100%, `f` for Fit, or the toolbar buttons), arrow keys scroll, and the checkerboard backdrop toggle (`b` or toolbar) reveals transparency. Decode is bounded: at most 25 MiB per file, 16 MP for a static image or SVG raster, SVG width/height up to 2400 px with 16 MP max and external image href resolvers disabled, and animated GIFs up to 120 frames, 64 MiB and 8 MP per frame (delays clamp to at least 20 ms, defaulting to 100 ms). SVG re-rasterizes when rendered width changes by more than 32 px (raster width clamped to 320–2400 px). The viewer keeps a stable image id so animated GIFs advance, and leaving or hiding the tab cancels work and drops cached GPU textures.

Reading view runs an AST-safe sanitizer before `wiki::to_markdown_links`. A standalone local image such as `![[pic.png|320]]` or `![alt](rel/pic.png)` becomes a cached inline image card (64–720 px wide); an inline local image rewrites to `[alt](<lapis-image:target>)`. Every remote/external Markdown image (`http://`, `https://`, `file://`, `data:`, protocol-relative `//`) and every raw HTML `<img>` tag — single-line, multiline inside an HTML block, or unclosed — becomes `[Remote image blocked (offline): <host-or-alt>]`, so no remote request or `ImageNode` is created. Fenced and inline code stay verbatim, and non-image wiki embeds such as `![[other-note]]`, `![[other-note|Alias]]` and `![[paper.pdf]]` pass through untouched for normal wiki links. Clicking an inline image card, a `lapis-image:` Reading link, or a Live `![[...]]` pill opens the standalone Image Viewer; image tabs are read-only and report no word count.

Configure Phantom in `~/.config/lapis/config.toml` with:

```toml
[phantom]
binary = "/opt/homebrew/bin/phantom-fractal"
```

## In-place edit

`lapis` 0.4.2 could only add text. `replace` and `insert` change a note in place. The match is the raw bytes of the body (everything after the closing frontmatter `---`, or the whole file when there is no frontmatter). There is no regex and no CRLF or trailing-newline folding. Overlapping hits count, so `aa` in `aaa` is two matches. Zero or many matches exit 1, leave the file byte-identical, and the JSON error carries `error.matches`.

The recommended agent path is read, then edit under that hash:

```text
lapis --vault ~/Notes --json read notes/plan.md
lapis --vault ~/Notes --json replace notes/plan.md --old 'exact text' --new 'replacement' --if-hash fnv1a64:…
lapis --vault ~/Notes --json insert notes/plan.md --after 'anchor' --text 'inserted' --if-hash fnv1a64:…
lapis --vault ~/Notes replace notes/plan.md --old 'exact text' --new 'replacement' --dry-run
```

`--if-hash` and `--if-mtime` are the same stale guards as `append`. The hash is FNV-1a 64 over the exact on-disk bytes (`hashAlgo` is `fnv1a64` in the JSON; `oldHash` / `newHash` use that prefix). A mismatch exits 1 and writes nothing. `--dry-run` prints a unified diff, writes nothing, does not bump `updated:` on disk, and does not reindex. Its `newHash` is the unbumped preview, so it excludes the `updated:` line a real write stores. The dry-run still runs the same frontmatter and wikilink gate as that write, on the bumped text, and fails when the write would refuse. `--stdin` reads the replacement or the inserted text.

A real write is a temp file in the note's directory, then rename, and it keeps the original file mode. It bumps top-level `updated:` to today, or inserts that line immediately before the closing `---` when the key is absent, and leaves every other frontmatter byte unchanged. A note with no frontmatter block stays headerless. The frontmatter block is not searched, so a needle that lives only there is zero matches. The index kick reindexes that one path. `..`, an absolute path, and a symlink that resolves outside the vault exit 3 and touch nothing.

`--json` errors from these commands set `error.kind` and `error.exit`. `kind` is `not_found` or `sandbox` (both exit 3), or `stale_guard`, `match_count`, or `bad_args` (exit 1). `match_count` also sets `error.matches`.

MCP exposes one tool, `lapis_edit`. `mode` is an enum: `replace`, `insert_after`, or `insert_before`. Same guards and the same match rule. A tool error's `data` carries `kind` and `exit`, plus `matches` when the kind is `match_count`. The base server is 15 tools.

Coding agents with a shell should use the skill in `.agents/skills/lapis/` (see Agent use, above). This stdio config is for harnesses that talk MCP:

```json
{ "mcpServers": { "lapis": { "command": "lapis", "args": ["mcp"] } } }
```

## Plugins (Lua)

Plugins are Lua (Luau) chunks from the config directory: `<config dir>/lapis/plugins/*.luau`, which is `~/.config/lapis/plugins` unless `XDG_CONFIG_HOME` says otherwise. The vault is never a plugin source, and a symlink that resolves outside that directory is refused.

`lapis plugin list` shows what it found; `lapis plugin list --limits` also prints the limits below. `lapis plugin check` loads and runs every plugin, and `lapis plugin check NAME.luau` one of them, reporting per plugin whether it ran and, if not, one line saying why. Both take `--json`, and `check` exits 1 when any plugin fails.

Each plugin runs in its own Luau state with `sandbox(true)`, so the libraries it sees are read-only. Beyond the sandbox, the host:

- removes `require`, `loadstring`, `getfenv` and `setfenv` before the sandbox freezes the global table, so a plugin cannot read another `.luau` file relative to its own name;
- loads plugin files as text only, so a bytecode chunk is refused rather than run;
- caps each state at 16 MiB and stops a chunk at 300 ms or 4,000,000 interrupt steps, including inside `pcall`;
- drops a state after any memory or time-limit failure instead of reusing it;
- gives every plugin a fresh state, so a global one plugin writes is invisible to the next.

A plugin can compute and nothing more: no filesystem, process, network, environment, secret or Geode access exists in the state.

### The graph table

A plugin that defines `graph_view(snapshot)` is asked to filter the desktop graph. The snapshot arrives as a plain table with the same field names as the JSON: `generated_at`, `vault`, `truncated`, `nodes` and `edges`, and on each node `id`, `path`, `title`, `domain`, `kind`, `degree`, `dangling`, `x`, `y`, `lang` and `rank`, and on each edge `src`, `dst`, `dst_raw`, `resolved`, `exact`, `confidence`, `reasons` and `weight`. A `None` field is `nil`. The table is a copy, frozen at every level: a write to it, or to any table inside it, raises instead of landing anywhere the plugin can read back, and nothing a plugin does reaches the host's snapshot.

```lua
function graph_view(s)
  local hide, labels = {}, {}
  for _, n in ipairs(s.nodes) do
    if n.kind == "file" and n.degree == 0 then hide[#hide + 1] = n.id end
    labels[n.id] = n.title
  end
  return { hide = hide, labels = labels }
end
```

- `hide` is an array of node ids; a hidden node's edges go with it.
- `labels` maps a node id to the text drawn in its place. Labels are trimmed of control characters and cut to 120 characters.
- Unknown ids are dropped. A wrong type anywhere is an error.
- The hook runs under the same limits as a plugin's own chunk, in a fresh state per call; the state is dropped afterwards.
- One plugin owns the view: the first by file name that defines `graph_view`. Plugins are not composed, and a failing first hook does not hand the view to the next.
- A file the loader refuses — outside the plugins directory, a link that resolves out of it, the wrong extension, or over the 1 MiB cap — is never run and never owns the view. It is skipped, the refusal is reported with the same line `lapis plugin check` prints, and the first allowed plugin that defines `graph_view` decides. Every file a hook runs from is read through the same guarded loader that `plugin check` uses.
- On any failure (an error, a wrong type, a timeout, the memory cap) the graph is drawn unfiltered and one line names the plugin and the error. With no plugin defining the hook, the desktop draws exactly what it draws today.

### The manifest

A plugin may ship `<name>.manifest.json` beside `<name>.luau`:

```json
{
  "name": "demo",
  "version": "0.1.0",
  "app": "lapis",
  "commands": [
    { "name": "index", "argv": ["lapis", "refresh"], "surface": "action" },
    { "name": "plugins", "argv": ["lapis", "plugin", "list"], "surface": "pane" }
  ]
}
```

`app` is one of `lapis`, `phantom`, `geode`, `facet`, `bezel` or `tops`; `surface` is `pane`, `action` or `status`. The file is validated against [`schema/plugin-manifest.schema.json`](schema/plugin-manifest.schema.json) with unknown fields refused, and `lapis plugin check` reports each plugin's manifest. **Nothing in a manifest is executed in this pack:** `argv` is data, no process is spawned, no path is resolved, and a manifest that names a script never runs it. The manifest loader gets the plugin loader's guards: a regular `.json` file directly in the plugins directory, under the 1 MiB cap, and a symlink that resolves outside the directory is refused.

## Using Lapis as a library

Two crates in this repo are libraries an app can link, a phone app included. `lapis-lattice` is the index: open, refresh, search. `lapis-notes` creates a note with the same bytes `lapis create` writes. Neither pulls in `tokio`, `reqwest` or GPUI, neither spawns a process, and CI checks both for `aarch64-apple-ios` and `aarch64-linux-android`.

`lapis-notes` is not on crates.io. Depend on both from this repo and pin the commit you tested:

```toml
[dependencies]
lapis-lattice = { git = "https://github.com/Hedronite/lapis-lattice", rev = "<commit>" }
lapis-notes = { git = "https://github.com/Hedronite/lapis-lattice", rev = "<commit>" }
```

Open the index with `Engine::open_in` and keep its directory in your app's data. `open_in` refuses an `index_dir` that is the vault or inside it, through a symlink too, before it writes anything: the vault walk would index the index. Call `refresh` on every launch. It compares the vault with the index by modification time and size, and writes nothing when nothing changed. `create_new` takes the date to stamp, so the app owns the clock, and an optional classifier. With `None`, the domain is the note's first folder.

```rust
use lapis_lattice::Engine;
use lapis_notes::{CreateRequest, create_new};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let base = std::env::temp_dir().join(format!("lapis-readme-{}-{nanos}", std::process::id()));
    let vault = base.join("Notes"); // the user's Markdown files
    let index_dir = base.join("app-data/lapis"); // the app's data, never inside the vault
    std::fs::create_dir_all(vault.join("inbox"))?;
    std::fs::write(vault.join("inbox/hello.md"), "# Hello\n\nFirst note.\n")?;

    let mut engine = Engine::open_in(&vault, &index_dir, None)?;
    let launch = engine.refresh()?; // safe on every launch
    assert_eq!(launch.added, 1);

    let request = CreateRequest {
        title: "Grocery list".into(),
        body: Some("- lapis lazuli\n".into()),
        created: "2026-10-29".into(), // the app owns the clock
        ..Default::default()
    };
    let note = create_new(&vault, &request, None)?; // no classifier: the domain is `inbox`
    assert_eq!(note.path, "inbox/grocery-list.md");

    let changed = engine.refresh()?;
    assert_eq!((changed.added, changed.updated, changed.removed), (1, 0, 0));
    let hits = engine.search("lazuli", 5)?;
    assert_eq!(hits[0].path, "inbox/grocery-list.md");
    assert!(!vault.join(".lapis").exists(), "the vault gains no index files");

    std::fs::remove_dir_all(&base)?;
    Ok(())
}
```

Both crates bundle C (SQLite and sqlite-vec). For iOS, set `IPHONEOS_DEPLOYMENT_TARGET` to your app's minimum, or the C is built for the SDK's version. For Android, point `CC_aarch64_linux_android` and `AR_aarch64_linux_android` at the NDK's `aarch64-linux-android<api>-clang` and `llvm-ar`.

## What works / what does not

| Works today | Not yet |
|---|---|
| TUI (files / editor / tasks), JSON CLI envelope, skill (`.agents/skills/lapis/`), MCP | Windows |
| Embedded CLI search / list / hop-1 / doctor (no `:8080`) | Homebrew tap / formula; macOS Developer ID + notarization |
| `lapis search … --rerank-jev` (shadow Jev gate; Facet TypeSafe) | TUI palette Jev rerank |
| Tasks, dailies, templates (`note`, `daily`, `weekly`, `monthly`, `adr`) | Hop-2 ego and `tree-retrieve` on the embedded default (honest HTTP-required) |
| HTML and YAML as first-class kinds | Dummy / fallback embeddings (will not ship) |
| TUI Omarchy live-follow (`colors.toml`) | TUI palette search on the embedded default (still talks HTTP `:8080`) |
| Desktop canvas: vault graph and live Phantom code graph with drill-down, previews and honest HUD | Intel Mac prebuilt (`darwin-x64` is an honest refuse) |

## Status

**Beta**.

| | Live today |
|---|---|
| GitHub Release binary | previous: `v0.4.2` (`lapis --version` → `0.4.2`): darwin-arm64, linux-arm64, linux-x64, `SHA256SUMS` |
| crates.io `lapis-lattice` | previous: [`0.4.2`](https://crates.io/crates/lapis-lattice/0.4.2) |
| `main` (this repo) | Cargo `0.8.1`; `lapis --version` → `0.8.1`. This release is under `0.8.1` in [CHANGELOG.md](CHANGELOG.md) |

The `v0.4.0` Release binary still reports crate `0.1.0` and is not rewritten. `cargo add lapis-lattice` resolves to **0.4.2**. Neither that library pin nor `cargo install lapis` is the app binary.

Requirements: macOS (Apple Silicon prebuilt) or Linux. Embeddings (Ollama / ONNX) are optional. Do **not** install Turso, DuckDB, Xcode, or Python to use the default binary.

Inspired by [ZenNotes](https://github.com/ZenNotes/tui) and Obsidian. Notices: [CREDITS.md](CREDITS.md).
