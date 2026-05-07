# VeriGate Task Board 6 — OpenRewrite-Inspired Primitives

## Context

Three design patterns from OpenRewrite apply cleanly to VeriGate's cross-language migration
pipeline:

1. **Preconditions** — gate checks that run *before* a phase agent starts, not after. Prevents
   wasted Claude calls when upstream artifacts already violate invariants the agent depends on.

2. **Data tables** — structured observations emitted by agents alongside their artifact output.
   Separates "what did you produce" from "what did you observe". Gates operate on named data
   tables instead of parsing raw artifact JSON.

3. **Scan mode** — a dry-run pass that analyses source without invoking transformation agents.
   Produces a `ScanReport` per node: estimated output counts, unresolvable symbols, complexity
   signals. Used to plan a migration before committing execution budget.

These are purely additive to the existing engine — no existing phase is removed or restructured.

The cross-language nature of VeriGate (Python → Go) means the appropriate analogue to
OpenRewrite's "before/after diff" is the **semantic mapping lineage** already captured in
`pattern_map.json`. Diffs between Python source and Go output are not meaningful; what matters
is traceable equivalence, which is already recorded. These three primitives extend that model.

---

## Track A — Preconditions

Preconditions are gate IDs that must have already passed (from a prior node's output) before the
executor invokes a node's agent. Failures at this check skip the agent entirely and mark the node
`Skipped` with a recorded reason.

| # | Task | Status |
|---|------|--------|
| 1 | Add `precondition_gate_ids: Vec<GateId>` field to `WorkflowGraphNode` in `crates/core/src/graph.rs` with `#[serde(default)]` — backwards-compatible with all existing pipeline JSON files | `pending` |
| 2 | Add `PreconditionViolation` variant to `ReviewReason` in `crates/engine/src/hitl.rs` — `{ gate_id: GateId, node_id: NodeId, required_by_node_id: NodeId }` — so HITL queue can surface pre-flight failures with context | `pending` |
| 3 | Add `check_preconditions(node: &WorkflowGraphNode, gate_run_states: &[GateRunState]) -> Result<(), Vec<PreconditionViolation>>` in `crates/engine/src/gates.rs` — iterates `precondition_gate_ids`, checks each against the current `GateRunState` map, returns all violations | `pending` |
| 4 | Call `check_preconditions` in the executor loop (in `crates/cli/src/main.rs` or wherever `cmd_run_real_impl` lives) before invoking the phase agent — on violation: set node status to `Skipped`, enqueue a HITL item with `ReviewReason::PreconditionViolation`, continue to next node | `pending` |
| 5 | Add `precondition_gate_ids` entries to `flask_pipeline.json` — `node.mapping` requires `gate.discovery.schema` passed; `node.restructure` requires `gate.mapping.forward_coverage`; `node.module_transform` requires `gate.restructure.compiles` | `pending` |
| 6 | Unit test: `check_preconditions` returns `Ok(())` when all required gates are `Passed` | `pending` |
| 7 | Unit test: `check_preconditions` returns all violated gate IDs when any are `Failed` or `Pending` | `pending` |
| 8 | Unit test: node with empty `precondition_gate_ids` always passes pre-flight check | `pending` |

---

## Track B — Data Tables

Data tables are typed, named collections of structured rows emitted by an agent alongside its
artifact output. They are separate from the artifact itself — an artifact is the product of a
phase (e.g. `pattern_map.json`); a data table is an observation about the work (e.g.
`unmapped_symbols`). Gates operate on data tables by name, making gate logic independent of
artifact schema.

| # | Task | Status |
|---|------|--------|
| 9  | Add `DataTableRow` as `pub type DataTableRow = serde_json::Value` and `DataTable { name: String, rows: Vec<DataTableRow> }` struct to `crates/core/src/model.rs` | `pending` |
| 10 | Extend `AgentOutput` in `crates/engine/src/agent.rs` with `data_tables: Vec<DataTable>` field (default empty — zero breaking changes to existing callers) | `pending` |
| 11 | Add `DataTableStore` to `crates/engine/src/run_store.rs` — `insert(run_id, node_id, table: DataTable)` and `query(run_id, node_id, table_name) -> Option<&DataTable>` backed by SQLite `data_tables` table (`run_id`, `node_id`, `table_name`, `rows_json`) | `pending` |
| 12 | Persist data tables from `AgentOutput` in the executor loop after each node succeeds — call `DataTableStore::insert` for each emitted table | `pending` |
| 13 | Add `DataTableGate` to `crates/engine/src/gates.rs` — generic gate parameterised by `table_name: String` and `predicate: fn(&[DataTableRow]) -> GateExecutionResult` — replaces ad-hoc artifact JSON parsing in gate implementations | `pending` |
| 14 | Migrate `gate.mapping.forward_coverage` to use a `DataTable` named `"unmapped_symbols"` emitted by `MappingAgent` — gate passes when `rows` is empty | `pending` |
| 15 | Migrate `gate.module_transform.completeness` to use a `DataTable` named `"unimplemented_stubs"` emitted by `ModuleTransformAgent` — gate passes when `rows` is empty | `pending` |
| 16 | Add `verigate tables <run-id> [--node <node-id>]` CLI subcommand — lists all data tables for a run with row counts; `--node` filters to a single node | `pending` |
| 17 | Add `verigate tables <run-id> --node <node-id> --table <name>` flag — prints the full JSON rows for one table | `pending` |
| 18 | Unit test: `DataTableStore` round-trips a table with multiple rows through SQLite | `pending` |
| 19 | Unit test: `DataTableGate` passes when predicate returns `GateExecutionResult::pass` and fails otherwise | `pending` |
| 20 | Unit test: `MappingAgent` emits `"unmapped_symbols"` table; `gate.mapping.forward_coverage` evaluates it correctly | `pending` |

---

## Track C — Scan Mode

Scan mode is a dry-run execution pass. Each node's scan implementation analyses its input
artifacts and emits a `ScanReport` — estimates and observations — without invoking a Claude agent
or writing output artifacts. Used to gauge migration scope and surface obvious blockers before
committing execution budget.

| # | Task | Status |
|---|------|--------|
| 21 | Add `ScanReport { node_id: NodeId, estimated_output_count: usize, unresolvable_symbols: Vec<String>, complexity_score: f32, warnings: Vec<String> }` to `crates/core/src/model.rs` | `pending` |
| 22 | Add `ScanMode` trait to `crates/engine/src/agent.rs` — `fn scan(input: &AgentInput) -> Result<ScanReport, AgentError>` — implemented by each phase agent; default impl returns a zero-cost report with `estimated_output_count = 0` so existing agents opt-in gradually | `pending` |
| 23 | Implement `ScanMode::scan` for `MappingAgent` — reads `class_inventory.json` + `function_inventory.json`, counts entities, flags any entity names that have no plausible Go identifier mapping (non-ASCII, keyword clashes), returns `ScanReport` without calling Claude | `pending` |
| 24 | Implement `ScanMode::scan` for `RestructureAgent` — reads `pattern_map.json`, counts mapped Go targets, estimates file count by grouping targets by package prefix | `pending` |
| 25 | Implement `ScanMode::scan` for `ModuleTransformAgent` — reads skeleton Go files, counts `TODO` markers and function stubs, reports them as `estimated_output_count` | `pending` |
| 26 | Add `verigate scan [--pipeline <path>]` CLI subcommand — runs all scan implementations in topological order, collects `ScanReport` per node, prints a summary table: node name, estimated outputs, unresolvable count, complexity score | `pending` |
| 27 | Write `scan_report.json` to `artifacts/` when `verigate scan` completes — array of `ScanReport` objects, one per node | `pending` |
| 28 | Unit test: `MappingAgent::scan` with a small inventory fixture returns correct `estimated_output_count` and flags a known-bad symbol name | `pending` |
| 29 | Unit test: `verigate scan` exits 0 on a valid pipeline and writes `scan_report.json` | `pending` |

---

## Critical Path

```
Track A (Preconditions)
  1 (WorkflowGraphNode field)
  └─▶ 2 (PreconditionViolation in ReviewReason)
        └─▶ 3 (check_preconditions fn)
              └─▶ 4 (executor loop integration)
                    └─▶ 5 (pipeline JSON entries)
                          └─▶ 6, 7, 8 (unit tests)

Track B (Data Tables)                          [independent of Track A]
  9 (DataTable types in core)
  └─▶ 10 (AgentOutput extension)
        └─▶ 11 (DataTableStore + SQLite)
              └─▶ 12 (persist in executor)
                    └─▶ 13 (DataTableGate)
                          ├─▶ 14 (migrate mapping gate)
                          ├─▶ 15 (migrate completeness gate)
                          └─▶ 16, 17 (CLI commands)
                                └─▶ 18, 19, 20 (unit tests)

Track C (Scan Mode)                            [independent, can run in parallel]
  21 (ScanReport type)
  └─▶ 22 (ScanMode trait)
        ├─▶ 23 (MappingAgent::scan)
        ├─▶ 24 (RestructureAgent::scan)
        └─▶ 25 (ModuleTransformAgent::scan)
              └─▶ 26 (verigate scan CLI)
                    └─▶ 27 (scan_report.json output)
                          └─▶ 28, 29 (unit tests)
```

---

## Delivery Order

### Phase 1 — Core types (unblock all tracks)
- Task 1: `precondition_gate_ids` on `WorkflowGraphNode`
- Task 9: `DataTable` types in `crates/core`
- Task 21: `ScanReport` type in `crates/core`

### Phase 2 — Engine plumbing
- Tasks 2–4: `PreconditionViolation` + `check_preconditions` + executor wiring
- Tasks 10–12: `AgentOutput` extension + `DataTableStore` + persist in executor
- Task 22: `ScanMode` trait + default impl

### Phase 3 — Gate migrations and scan implementations
- Task 5: pipeline JSON precondition entries
- Tasks 13–15: `DataTableGate` + migrate existing gates
- Tasks 23–25: per-agent scan implementations

### Phase 4 — CLI surface
- Tasks 16–17: `verigate tables` subcommand
- Tasks 26–27: `verigate scan` subcommand

### Phase 5 — Tests
- Tasks 6–8, 18–20, 28–29
