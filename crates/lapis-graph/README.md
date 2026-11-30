# lapis-graph

The graph snapshot contract shared by [Lapis](https://github.com/Hedronite/lapis-lattice)
and [Phantom](https://github.com/Hedronite/phantom): one JSON document, one
renderer, no converter.

A snapshot is a flat list of nodes and edges. Lapis fills the vault fields
(`path`, `domain`, `kind`, `degree`, `dangling`, `dst_raw`, `resolved`); Phantom
adds the code fields (`lang`, `rank`, `exact`, `confidence`, `reasons`, `weight`)
and omits them when its store does not know them.

The crate is a leaf. `serde` is its only dependency; indexing, wikilink parsing,
layout and language support stay in the host.
