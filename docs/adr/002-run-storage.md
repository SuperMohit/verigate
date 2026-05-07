# ADR-002: SQLite for run state and artifact metadata

**Status:** Accepted  
**Decided:** initial implementation

## Context

Each pipeline run produces mutable state: which nodes are running, which have succeeded, which gates passed, and where artifact files were written.  This state is accessed frequently during a run (to determine readiness of downstream nodes) and after a run (to reconstruct reports, drive incremental re-verification, and support HITL review).

## Decision

Use SQLite (via `rusqlite` with the `bundled` feature) as the run state store.

## Reasons

1. **No server process required.** Every developer environment and CI machine can run the full engine without a daemon.  Neo4j already requires a container; adding a second server for run state would raise the barrier to entry.

2. **Embedded, zero-config.** The `bundled` feature compiles SQLite directly into the binary.  There is nothing to install or configure; tests use `:memory:` databases that are created and destroyed in microseconds.

3. **Relational structure fits run state well.** Runs, node states, gate states, and artifact materializations are naturally tabular with foreign-key relationships.  SQL queries (JOIN, GROUP BY, WHERE) are more expressive than graph traversals for this data shape.

4. **Separation from the graph store.** Keeping transient run state out of Neo4j means the graph store only changes when the workflow model changes.  A failed or cancelled run leaves no residue in the graph.

5. **Incremental re-verification.** The `IncrementalPlanner` queries prior run state to determine which nodes to skip or retry.  SQLite's indexed lookups on `(run_id, node_id)` make this fast.

## Schema

Four tables:

| Table | Primary key | Purpose |
|---|---|---|
| `runs` | `run_id` | Top-level run record: pipeline name, status, timestamps |
| `node_run_state` | `(run_id, node_id)` | Per-node execution status, output artifact reference, output hash |
| `gate_run_state` | `(run_id, gate_id)` | Per-gate status, evidence artifact reference, message |
| `artifact_materializations` | `(run_id, artifact_id)` | Storage URI, content hash, materialized-at timestamp |

## Trade-offs accepted

- SQLite is not suitable for concurrent writes from multiple processes.  VeriGate runs are single-process; this is not a constraint in practice.
- The database file path must be provided by the caller.  There is no automatic migration tooling yet; schema changes require a `DROP TABLE / CREATE TABLE` cycle during development.

## Alternatives rejected

- **In-memory only (HashMap).** Cannot survive process restarts or support incremental re-verification across runs.
- **PostgreSQL.** Requires a running server; too much infrastructure for what is effectively a local scratch pad.
- **Appending to a JSON log file.** Querying prior state (especially "find all nodes that succeeded in run X") would require scanning the full log.
