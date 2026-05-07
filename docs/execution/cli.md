# CLI — Plan, Run, Inspect, Report, HITL, Watch

The `verigate` CLI is the primary entry point for executing pipelines locally.
It accepts a pipeline definition as JSON. The JSON may be a bare
`GraphSnapshot`, or a `PipelineConfig` that flattens the snapshot fields and
adds optional `agent_configs` and `target_config`.

There are two execution modes:

- Simulation mode: `verigate run <pipeline.json>` with no `--source`. This
  validates the graph, computes node hashes from declared artifact hashes, copies
  gate statuses from the pipeline JSON, and persists a `RunSnapshot`.
- Source-backed mode: `verigate run <pipeline.json> --source <dir>`. This
  enumerates and extracts Python source artifacts, runs configured phase agents,
  writes canonical artifacts and generated Go output under `--output`, runs
  implemented deterministic gates, and persists the final run state.

## Commands

### `verigate plan <pipeline.json>`

Validates the graph and prints the deterministic topological execution order.
Fails if the graph contains a cycle or a referential integrity violation. Nodes
with entries in `agent_configs` are marked with `[agent]` so a reviewer can see
which phases will invoke an agent in source-backed mode.

```
Execution plan (6 nodes):
   1. node.discovery — Codebase discovery (Discovery / Discovery)
   2. node.mapping — Pattern and dependency mapping (Mapping / Transform) [agent]
   ...
Gates (8):
  gate.restructure.compile — Restructure barrier — skeleton compile success (Error)
  gate.parity.reverse_trace — ... (Warning)
```

Use this before `run` to confirm the plan is correct without touching the run store.

### `verigate run <pipeline.json> [--db path] [--run-id id] [--source dir] [--output dir] [--tui] [--resume]`

Executes the plan in topological order. The run ID defaults to
`run-<unix-seconds>` if not provided. The SQLite run store defaults to
`verigate-runs.db`; the output directory defaults to `verigate-output`.

In simulation mode the command:

1. Computes a Merkle hash for each node in dependency order (parent hashes → artifact hashes → node version → SHA-256).
2. Records every node as `SUCCEEDED` with its computed hash.
3. Copies gate status from the snapshot definition (gates in `WARNING` or `FAILED` remain so).
4. Persists the full `RunSnapshot` to the SQLite run store at `--db` (default `verigate-runs.db`).

In source-backed mode the command:

1. Runs deterministic discovery against the Python source directory.
2. Materializes canonical artifacts such as `discovery_manifest.json`,
   `registry_seed.json`, source inventories, cross-reference indexes, and phase
   outputs.
3. Invokes configured phase agents for mapping, schema translation, restructure,
   module transform, integration, security audit, and parity where the pipeline
   provides `agent_configs`.
4. Executes implemented tool-backed checks such as Go build/test collection,
   static analysis reports, and gate evaluation.
5. Persists the run snapshot and materialized artifact locations.

`--tui` launches the terminal UI while the run executes. In that mode agent logs
are written to `<output>/agent.log` so the UI can display them.

`--resume` skips phases whose expected output artifact already exists on disk.
It is intended for continuing an interrupted source-backed run.

### `verigate inspect <run-id> [--db path]`

Loads a `RunSnapshot` from SQLite and prints human-readable output: run metadata, per-node status and hash, gate results, and the artifact manifest.

### `verigate report <run-id> [--db path] [--pretty]`

Emits a machine-readable JSON report. Intended for consumption by CI pipelines, dashboards, and downstream tooling without parsing log output.

### `verigate hitl list [--db path] [--run-id id] [--all]`

Lists human-in-the-loop review items persisted in the SQLite run store. By
default it shows pending items; `--all` includes resolved items. `--run-id`
narrows the list to one run.

### `verigate hitl resolve <item-id> <approve|retry|reject> [--db path] [--rationale text]`

Records a reviewer decision for a pending HITL item. Decisions are persisted
with the optional rationale and become visible in `hitl list --all` and the TUI.

### `verigate watch [--db path] [--run-id id] [--output dir]`

Launches the terminal UI for a live or completed run. If `--run-id` is omitted,
the UI loads the latest run from the SQLite store. It shows run progress, nodes,
gates, HITL items, artifacts under `--output`, and the agent log stream.

## Report schema (schema_version: "1")

```json
{
  "schema_version": "1",
  "run": {
    "id": "...",
    "pipeline_name": "...",
    "status": "SUCCEEDED | FAILED | ...",
    "started_at": null,
    "finished_at": null
  },
  "summary": {
    "total_nodes": 6,
    "succeeded": 6,
    "failed": 0,
    "pending": 0,
    "skipped": 0,
    "total_gates": 8,
    "gates_passed": 7,
    "gates_warned": 1,
    "gates_failed": 0,
    "total_artifacts": 7
  },
  "nodes": [
    { "node_id": "...", "status": "SUCCEEDED", "output_artifact_id": "...", "output_hash": "sha256:..." }
  ],
  "gates": [
    { "gate_id": "...", "status": "PASSED | WARNING | FAILED", "evidence_artifact_id": "...", "message": null }
  ],
  "artifacts": [
    { "artifact_id": "...", "storage_uri": "...", "content_hash": "sha256:..." }
  ],
  "unresolved_omissions": [
    { "gate_id": "...", "status": "WARNING", "message": null }
  ]
}
```

`unresolved_omissions` is derived from gates whose status is `WARNING` or `FAILED`. It is the primary field a consumer should check to detect reverse-trace violations or coverage failures without inspecting every gate individually.

## Gate status preservation

In simulation mode, `verigate run` preserves the `status` from each
`GateDefinition` in the snapshot rather than overriding all gates to `PASSED`.
This means a pipeline author can embed known-failing or warning gates directly
in the snapshot definition and have them surface correctly in reports.

In source-backed mode, implemented gates can evaluate generated artifacts and
tool output. ERROR and CRITICAL dispositions can halt execution or skip
downstream nodes according to the failure policy.

## SQLite run store

Run state is persisted in a SQLite file (default `verigate-runs.db`) separate
from the graph store. Saving a snapshot for an existing run ID updates the
persisted rows for that run. The graph store (Neo4j) is not touched by CLI
commands; it is updated separately via the graph repository.

## Toolchain note

The repository pins Rust `1.88.0` in `rust-toolchain.toml`. If a non-rustup
Cargo binary shadows the pinned toolchain, use:

```sh
rustup run 1.88.0 cargo run -p verigate-cli -- <command>
```
