# Run Store

The SQLite run store in `verigate-engine` persists execution state separately from the workflow graph.

What it stores:

- pipeline run records
- per-node execution state
- per-gate execution results
- per-run artifact materialization metadata

What it does not store:

- canonical workflow graph structure
- dependency edges
- lineage edges

Those stay in the graph model and graph repository layers.

Why this separation matters:

- the workflow graph is canonical structure
- run state is operational history
- repeated runs should update run-local data without mutating workflow topology

Current schema tables:

- `runs`
- `node_run_state`
- `gate_run_state`
- `artifact_materializations`

Example in the Python-to-Go migration case:

- the graph still says discovery depends on nothing and mapping depends on discovery
- SQLite stores that `run-001` has `node.discovery = SUCCEEDED` and `node.mapping = RUNNING`
- later, the same graph can be reused for `run-002` without rewriting the workflow structure

This is the storage split described in the task board: Neo4j for workflow structure and lineage, SQLite for run/cache state.
