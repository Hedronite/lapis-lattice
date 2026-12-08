<!-- Rust-TOPS adoption record (PROTOCOL.md §14.4). `cargo tops init` fills
the marks in double braces from the rust-tops.yaml it writes. Keep this file
current by hand: one row per rust-tops.yaml, every exemption in force, every
deviation. -->
# Rust-TOPS adoption record

This repository adopts the Rust-TOPS protocol from
[Hedronite/rust-tops](https://github.com/Hedronite/rust-tops).

| Item | Value |
| --- | --- |
| Protocol version | `1.6.0` |
| Spec | <https://github.com/Hedronite/rust-tops/blob/v0.7.0/PROTOCOL.md> |
| cargo-tops | 0.7.0 (`cargo install cargo-tops --version 0.7.0 --locked`) |

## Crates and thresholds

One row per `rust-tops.yaml`. The numbers are that file's `gates`.

| Crate | Class | Instance | Line % | Region % | Per-file line % | CRAP agent | CRAP human |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `lapis` | `binary-cli` | `rust-tops.yaml` | 80 | 75 | 90 | 8 | 6 |
| `lapis-desktop` | `library-util` | `crates/lapis-desktop/rust-tops.yaml` | 90 | 85 | 90 | 6 | 4 |
| `lapis-graph` | `library-core` | `crates/lapis-graph/rust-tops.yaml` | 95 | 90 | 90 | 6 | 4 |
| `lapis-lattice` | `library-core` | `crates/lapis-lattice/rust-tops.yaml` | 95 | 90 | 90 | 6 | 4 |
| `lapis-notes` | `library-core` | `crates/lapis-notes/rust-tops.yaml` | 95 | 90 | 90 | 6 | 4 |
| `tome-eval` | `library-util` | `crates/tome-eval/rust-tops.yaml` | 90 | 85 | 90 | 6 | 4 |
| `tome-tree` | `library-core` | `crates/tome-tree/rust-tops.yaml` | 95 | 90 | 90 | 6 | 4 |

## Run the gate locally

```sh
cargo tops check
cargo tops gate --max-tier 1
```

The gate fails when coverage is under a floor above, when a new production
function's CRAP is over the agent threshold, or when an existing function's
CRAP rises (PROTOCOL.md §2.1, §7.5, §16).

## CRAP baseline

Baseline: `rust-tops-baseline.json`

The crap layer compares each production function with this file. Without it,
every function is judged as new. To refresh it, run the gate, then
`cargo tops crap-baseline`, and commit the result with the change that moved
the scores. Refresh it to record code that got better or code that is new
and under the threshold. Never refresh it to let a score rise.

## Exemptions in force

Copy each `exemptions` entry of each `rust-tops.yaml` here.

| Path | Symbol | Layer | Reason | Owner | Expires |
| --- | --- | --- | --- | --- | --- |

None.

## Known deviations

None recorded.

## Why each class

- `lapis`: given with --class.
- `lapis-desktop`: given with --class.
- `lapis-graph`: given with --class.
- `lapis-lattice`: given with --class.
- `lapis-notes`: given with --class.
- `tome-eval`: given with --class.
- `tome-tree`: given with --class.
