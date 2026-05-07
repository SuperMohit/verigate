# VeriGate Task Board

Status legend: `TODO`, `IN_PROGRESS`, `BLOCKED`, `DONE`

## Goal

Build a verification-first pipeline engine for software engineering workflows, using Neo4j to store the workflow graph and lineage model while keeping execution, verification, and cache invalidation inside a deterministic Rust engine.

## Canonical Workflow Shape

Top-level phases from [`dag.md`](/Users/mohit/code/VeriGate/dag.md):

1. Codebase discovery
2. Pattern mapping and dependency mapping
3. Restructure
4. Module transform
5. Integration assembly
6. Parity gate

Registry lifecycle from [`dag.md`](/Users/mohit/code/VeriGate/dag.md):

`PENDING -> MAPPED -> STRUCTURED -> IMPLEMENTED -> WIRED -> VERIFIED`

Cross-cutting layers from [`dag.md`](/Users/mohit/code/VeriGate/dag.md):

- Merkle hashing
- Information-theoretic bounds
- Curry-Howard proof structure

Reverse-trace constraints from [`tracing.svg`](/Users/mohit/code/VeriGate/tracing.svg):

- Implement all six reverse-trace levels as first-class checks: module, type, function, endpoint, branch, and side effect
- Treat levels 4 through 6 as elevated-scrutiny omissions
- Detect omission-prone categories early: background jobs, error handlers, middleware, and implicit behavior
- No entity may remain unresolved without explicit `EXCLUDED` justification

## Canonical Artifact Contract

Discovery and later phases should first emit canonical deterministic artifacts before projecting anything into Neo4j or UI reports.

Canonical artifacts must be:

- Deterministic for the same input codebase and extractor version
- Normalized with stable IDs, ordering, and schema
- Versioned with schema version, extractor version, and input hash metadata
- Complete enough to rebuild graph projections without re-reading source files
- Hashable so Merkle invalidation operates on artifact content, not database query results

Initial discovery-phase canonical artifacts:

- `file_inventory.json`
- `class_inventory.json`
- `function_inventory.json`
- `endpoint_inventory.json`
- `dependency_inventory.json`
- `error_path_inventory.json`
- `concurrency_inventory.json`
- `side_effect_inventory.json`
- `cross_reference_index.json`
- `registry_seed.json`
- `discovery_manifest.json`

Neo4j ingestion rule:

- Canonical artifacts are the source of truth
- Neo4j is a projection/query layer for workflow structure, lineage, registry state, and discovered code entities
- Re-ingestion into Neo4j must be reproducible from canonical artifacts alone

## Board

| ID | Status | Track | Task | Deliverable | Acceptance Criteria |
|---|---|---|---|---|---|
| VG-001 | DONE | Foundation | Initialize Rust workspace and crate layout | Cargo workspace with core crates and basic CLI entrypoint | `cargo check` passes and workspace structure is documented in code |
| VG-002 | DONE | Foundation | Define core domain models | Rust types for nodes, artifacts, edges, gates, runs, and statuses | Models serialize/deserialize and unit tests cover status transitions |
| VG-003 | DONE | Foundation | Define canonical graph model | Rust types for workflow nodes, dependency edges, lineage edges, and graph snapshots | The model can round-trip between Rust and persisted graph records |
| VG-004 | DONE | Foundation | Implement Neo4j graph repository | Repository for storing and loading workflow DAGs, lineage relationships, and discovered code entities from Neo4j | A saved graph can be loaded back into an equivalent in-memory snapshot |
| VG-005 | DONE | Foundation | Implement in-memory DAG validator and planner | Cycle rejection, dependency validation, and topological planning from a loaded snapshot | Invalid graphs are rejected and stable execution order is produced for valid DAGs |
| VG-006 | DONE | Execution | Persist run state and artifact metadata in SQLite | SQLite storage for node outputs, gate results, run status, and artifact references separate from the graph store | Repeated runs can inspect prior state without mutating canonical workflow structure |
| VG-007 | DONE | Execution | Implement Merkle hashing | Node hash derived from parent hashes, artifact hash, and node version | Hash changes when any parent or artifact changes |
| VG-008 | DONE | Registry | Define coverage registry schema | Registry model for entities, phases, levels, mappings, and exclusions | Registry can represent `PENDING`, `MAPPED`, `STRUCTURED`, `IMPLEMENTED`, `WIRED`, `VERIFIED`, and `EXCLUDED` states |
| VG-009 | DONE | Registry | Implement registry lifecycle rules | Transition engine for phase/status progression | Invalid backward transitions are rejected and only approved exclusions can bypass progression |
| VG-010 | DONE | Registry | Implement forward and reverse trace links | Entity lineage between source and derived artifacts and phase-to-registry transition records | Missing source links and silent drops are surfaced as violations |
| VG-011 | DONE | Verification | Build gate execution framework | Pluggable deterministic gate runner with typed results | Gates can pass, fail, or emit warnings with structured evidence |
| VG-012 | DONE | Verification | Implement schema and contract gates | Generic schema, precondition, postcondition, and invariant checks | Invalid artifacts fail before downstream execution |
| VG-013 | DONE | Verification | Implement six-level completeness checks | Forward coverage and reverse coverage gate primitives spanning module, type, function, endpoint, branch, and side effect levels | Hallucinated entities and omitted entities are both detected, with elevated severity for levels 4 through 6 |
| VG-014 | DONE | Verification | Implement restructure gate | Explicit gate for Phase 3 output requiring skeleton compile success and interface resolution before Phase 4 | Module transform cannot start until restructure gate passes |
| VG-015 | DONE | Analysis | Implement dominator analysis | Dominator computation over the DAG for tier assignment | Dominator nodes are identified correctly in unit tests |
| VG-016 | DONE | Analysis | Implement SCC detection | Tarjan SCC analysis for feedback-loop detection | Non-trivial SCCs are detected and reported |
| VG-017 | DONE | Analysis | Implement verification tier assignment | Tier assignment from dominators, critical path, and side effects | Tier output matches expected values for sample graphs |
| VG-018 | DONE | Discovery | Define source discovery artifact schemas | Versioned schemas for file, function, class, endpoint, dependency, error-path, concurrency, side-effect, cross-reference, registry-seed, and manifest artifacts | Discovery artifacts are deterministic, typed, and stable under re-run |
| VG-019 | DONE | Discovery | Implement Python file enumeration node | Deterministic filesystem walker for Python source discovery | File counts match the filesystem and artifact snapshots are reproducible |
| VG-020 | DONE | Discovery | Implement Python AST extraction nodes | Function, class, decorator, async, error-path, and implicit-behavior extraction | Extracted counts match AST-derived expectations in fixtures |
| VG-021 | DONE | Discovery | Implement cross-reference index builder | Entity to file:line index generation | Every extracted entity resolves to a concrete source location |
| VG-022 | DONE | Discovery | Initialize registry from discovery outputs | Discovery entities inserted into coverage registry as `PENDING` | Registry count matches extracted entity count |
| VG-023 | DONE | Discovery | Detect dangerous omission categories | Discovery outputs for background jobs, error handlers, middleware, implicit behavior, and side effects | Omission-prone categories are explicitly labeled for elevated verification and HITL policy |
| VG-024 | DONE | Discovery | Project canonical artifacts into Neo4j | Ingestion pipeline from canonical discovery artifacts into graph nodes and relationships | Neo4j projections are reproducible from artifacts alone and do not require re-reading source code |
| VG-025 | DONE | Verification | Implement information-bound checks | Novel-entity and suspicious-expansion detection per node type | Novel entities are flagged with severity and evidence |
| VG-026 | DONE | Execution | Implement incremental re-verification | Re-run only nodes reachable from changed or failed nodes | Unchanged subgraphs are skipped safely |
| VG-027 | DONE | UX | Build CLI for plan, run, and inspect commands | `verigate plan`, `verigate run`, `verigate inspect` commands | User can execute a sample pipeline end-to-end locally |
| VG-028 | DONE | UX | Emit machine-readable run reports | JSON reports for node status, gate results, registry coverage, unresolved omissions by trace level, and artifact manifests | A run report can be consumed without parsing logs |
| VG-029 | DONE | Sample | Create a minimal sample pipeline | Example DAG with deterministic nodes, explicit phase transitions, verification gates, canonical artifacts, and graph projection | Example demonstrates hashes, gates, registry updates, the restructure barrier, and reverse-trace failures |
| VG-030 | DONE | Sample | Add sample Python fixture project | Small Python codebase used to test discovery and tracing | Fixture covers functions, classes, endpoints, async work, error paths, implicit behavior, and side effects |
| VG-031 | DONE | Verification | Add parity-oriented test scaffolding | Test harness for differential and replay-style checks | Harness can compare two executable outputs deterministically |
| VG-032 | DONE | Probabilistic | Define fuzzy-node integration boundary | Interface for judge/consensus nodes without coupling core engine to an LLM provider | Core engine builds and runs with probabilistic features disabled |
| VG-033 | DONE | Probabilistic | Implement LLM-as-judge stub | Configurable placeholder implementation and schemas for judge inputs/outputs | Fuzzy nodes can be represented without blocking deterministic execution |
| VG-034 | DONE | HITL | Define failure policy and escalation rules | Policy model for fail-fast, retryable, soft-fail, and human-review-required outcomes | Every gate result maps deterministically to an execution action, with mandatory review paths for elevated-scrutiny omissions |
| VG-035 | DONE | HITL | Implement HITL review checkpoints | Review queue and approval model for blocked nodes, dominator decisions, unresolved reverse-trace violations, dangerous omission categories, and exclusions | A human can approve, reject, exclude, or request retry with a recorded reason |
| VG-036 | DONE | Docs | Capture architecture decisions in repo docs | ADR-style notes for graph storage, run storage, canonical artifacts, failure handling, registry lifecycle, and tracing policy | The repo records why the first implementation choices were made |

## Suggested Delivery Order

### Milestone 1: Core Infrastructure

- `VG-001` Initialize Rust workspace and crate layout
- `VG-002` Define core domain models
- `VG-003` Define canonical graph model
- `VG-004` Implement Neo4j graph repository
- `VG-005` Implement in-memory DAG validator and planner
- `VG-011` Build gate execution framework
- `VG-027` Build CLI for plan, run, and inspect commands

Exit criteria:
- A sample DAG can be saved to Neo4j, loaded, and planned.
- Gates can run and report structured results.

### Milestone 2: Run State, Hashing, and Deterministic Tracing

- `VG-006` Persist run state and artifact metadata
- `VG-007` Implement Merkle hashing
- `VG-008` Define coverage registry schema
- `VG-009` Implement registry lifecycle rules
- `VG-010` Implement forward and reverse trace links
- `VG-012` Implement schema and contract gates
- `VG-013` Implement set-based completeness checks
- `VG-014` Implement restructure gate
- `VG-022` Initialize registry from discovery outputs
- `VG-023` Detect dangerous omission categories

Exit criteria:
- Repeated runs can distinguish unchanged nodes from invalidated nodes.
- The registry can prove no entity was silently dropped.
- Forward and reverse checks fail deterministically on fixture violations.
- The Phase 3 to Phase 4 barrier is enforced by an explicit compile/interface gate.
- Omission-prone categories are labeled for elevated verification before transformation starts.

### Milestone 3: Failure Handling and HITL

- `VG-034` Define failure policy and escalation rules
- `VG-035` Implement HITL review checkpoints

Exit criteria:
- Gate failures deterministically map to retry, stop, continue-with-warning, or human review.
- Human interventions are recorded as first-class run events with rationale.

### Milestone 4: Discovery Pipeline

- `VG-018` Define source discovery artifact schemas
- `VG-019` Implement Python file enumeration node
- `VG-020` Implement Python AST extraction nodes
- `VG-021` Implement cross-reference index builder
- `VG-023` Detect dangerous omission categories
- `VG-024` Project canonical artifacts into Neo4j
- `VG-030` Add sample Python fixture project

Exit criteria:
- A fixture Python codebase is fully inventoried.
- Extracted entity counts are verifiable against deterministic checks.
- Elevated-scrutiny omission categories are discoverable from source artifacts.
- Neo4j knowledge-graph views can be rebuilt from canonical artifacts alone.

### Milestone 5: Graph Analysis and Incrementality

- `VG-015` Implement dominator analysis
- `VG-016` Implement SCC detection
- `VG-017` Implement verification tier assignment
- `VG-025` Implement information-bound checks
- `VG-026` Implement incremental re-verification

Exit criteria:
- Critical nodes receive higher verification tiers.
- Changed inputs only invalidate affected downstream nodes.

### Milestone 6: Validation and Extension Points

- `VG-028` Emit machine-readable run reports
- `VG-029` Create a minimal sample pipeline
- `VG-031` Add parity-oriented test scaffolding
- `VG-032` Define fuzzy-node integration boundary
- `VG-033` Implement LLM-as-judge stub
- `VG-036` Capture architecture decisions in repo docs

Exit criteria:
- The deterministic core is usable without any LLM dependency.
- Fuzzy-node support exists as an extension, not a hard requirement.

---

## Milestone 7: Productionize — Replace Stubs with Claude Code Agent

**Goal:** Swap every stub artifact and `LlmJudgeStub` call for real work performed by the [Claude Code](https://github.com/anthropics/claude-code) CLI agent. After this milestone, `verigate run` on the Python fixture produces actual Go source files that compile and pass a basic parity check.

### Tasks

| ID | Status | Track | Task | Deliverable | Acceptance Criteria |
|---|---|---|---|---|---|
| VG-037 | TODO | Infrastructure | Implement Claude Code CLI subprocess wrapper | Rust module (`crates/engine/src/agent.rs`) that spawns `claude` with a structured prompt, streams stdout, and deserializes the JSON response into a VeriGate artifact | Wrapper handles timeout, non-zero exit, and malformed JSON; unit tests mock the subprocess |
| VG-038 | TODO | Infrastructure | Add per-phase agent config to `sample_pipeline.json` | `agent` block per phase node with `model`, `max_tokens`, `timeout_secs`, `retry_policy`, and `prompt_template` fields | Config round-trips through the existing pipeline deserializer without breaking VG-029 |
| VG-039 | TODO | Phase 2 | Implement real Pattern/Dependency Mapping agent | `MappingAgent` that feeds `function_inventory.json` + `class_inventory.json` to Claude Code and produces a validated `pattern_map.json` (Python class → Go struct, Python fn → Go fn, endpoint → handler) | `gate.mapping.forward_coverage` passes; every PENDING entity has a mapping target; registry transitions PENDING → MAPPED |
| VG-040 | TODO | Phase 3 | Implement real Restructure agent | `RestructureAgent` that reads `pattern_map.json` and emits a Go skeleton: `go.mod`, package declarations, empty structs, interface stubs | `go build ./...` exits 0 on the generated skeleton; `gate.restructure.compile` and `gate.restructure.interface` both pass; registry transitions MAPPED → STRUCTURED |
| VG-041 | TODO | Phase 4 | Replace `LlmJudgeStub` with real Module Transform agent | `ModuleTransformAgent` that translates each Python function body to Go using Claude Code; completeness and information-bounds gates run against real output | Six-level completeness gate passes; entities at trace level 4–6 that fail route to `HitlReviewQueue`; registry transitions STRUCTURED → IMPLEMENTED |
| VG-042 | TODO | Phase 5 | Implement real Integration Assembly agent | `IntegrationAgent` that resolves Go imports, generates `main.go`, and wires `net/http` or `gin` routes from the IMPLEMENTED entity set | `gate.integration.wiring` passes (every IMPLEMENTED endpoint has a registered route); registry transitions IMPLEMENTED → WIRED |
| VG-043 | TODO | Phase 6 | Implement real Parity gate | Run Python test suite via subprocess, run Go test suite via subprocess, feed both outputs to Claude Code as differential judge; `LlmJudgeStub` replaced by real judge call | `gate.parity.completeness` and `gate.parity.reverse_trace` pass; `DifferentialReport` has 0 unresolved violations at levels 4–6; registry transitions WIRED → VERIFIED |
| VG-044 | TODO | Testing | Write end-to-end test against fixture project | Test in `crates/engine/src/` (or `tests/`) that runs the full six-phase pipeline against `examples/fixture_project/`, asserts Go files exist, `go build` passes, and final JSON report shows `summary.succeeded = 6` | CI green; no stubs invoked; `unresolved_elevated` count in report is 0 or matches known HITL items |

### Critical Path

```
VG-037 (wrapper) → VG-039 (mapping) → VG-040 (restructure) → VG-041 (transform) → VG-042 (integration) → VG-043 (parity) → VG-044 (e2e test)
VG-038 (config) ──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────→ (runs in parallel with VG-039–VG-043)
```

### Exit Criteria for Milestone 7

- `verigate run --pipeline examples/sample_pipeline.json` produces real Go source files under an output directory
- `go build ./...` exits 0 on those files
- Final JSON report: `summary.total_nodes = 6`, `summary.succeeded = 6`, `summary.gates_passed ≥ 6`
- No call site references `LlmJudgeStub` outside of unit-test files
- All six registry states (`PENDING → MAPPED → STRUCTURED → IMPLEMENTED → WIRED → VERIFIED`) are exercised with real agent output

---

## Open Decisions For Review

1. Storage backend: SQLite for run/cache state.
2. Neo4j modeling: use the best-fit model during implementation, optimized for lineage metadata and traversal performance.
3. Crate split: split into `core`, `engine`, `graph-store`, and `cli` immediately.
4. Pipeline definition format: still open.
5. Discovery scope: Python-only initially.
6. Registry granularity: implement all six reverse-trace levels immediately.

## Proposed Next Step

After you review this board, I should start with Milestone 1 and create a library-style Rust workspace with `core`, `engine`, `graph-store`, and `cli`, backed by Neo4j for workflow storage and SQLite for run state.
