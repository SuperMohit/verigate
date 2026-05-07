# Graph Repository

The graph repository in `verigate-graph-store` is the persistence boundary between canonical graph state and Neo4j projection logic.

Main pieces:

- `Neo4jGraphRepository<S>`: high-level save/load API
- `Neo4jGraphStore`: backend trait used by the repository
- `InMemoryNeo4jStore`: in-memory test double
- `CypherStatement`: projected Neo4j write operation

Current behavior:

- validate a `GraphSnapshot` before writing
- convert the snapshot into `PersistedGraphRecords`
- generate Neo4j-style projection statements
- store and load the flat record form
- reconstruct a validated `GraphSnapshot` on read
- project canonical discovery artifacts into Neo4j-style discovered-entity statements through a separate discovery projection path

Why this shape exists:

- the deterministic graph model remains owned by `verigate-core`
- Neo4j stays a projection/query layer instead of becoming the source of truth
- repository behavior can be tested without requiring a live Neo4j instance
