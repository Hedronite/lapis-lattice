# lapis-graph

The graph snapshot contract shared by Lapis and Phantom: one JSON document, one
renderer, no converter.

A snapshot is a flat list of nodes and edges. Lapis fills the vault fields
(`path`, `domain`, `kind`, `degree`, `dangling`, `dst_raw`, `resolved`); Phantom
adds the code fields (`lang`, `rank`, `exact`, `confidence`, `reasons`, `weight`)
and omits them when its store does not know them.

The crate is a leaf. `serde` is its only dependency; indexing, wikilink parsing,
layout and language support stay in the host.

## Versioning

Every change to the types is additive-only while the crate is 0.x: adding a
public field breaks struct literals written outside the crate, so a new field is
a **minor** bump (0.2.0), never a patch, and consumers are told before it lands.
