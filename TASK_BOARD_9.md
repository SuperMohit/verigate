# VeriGate Task Board 9 — Pipeline Correctness Fixes

## Context

Four structural problems exist in the current pipeline that undermine correctness, performance,
and reliability. This board fixes them in order of severity.

| # | Problem | Severity |
|---|---|---|
| A | Input hash hashes the source *path*, not file contents — incremental re-runs are silently broken | Critical |
| B | Mapping agent ignores most discovery artifacts — endpoints, error paths, side effects, concurrency, security never reach the agent deciding Go structure | High |
| C | Schema Translation runs before Dependency Resolution — generates ORM-specific Go structs before the ORM is chosen | High |
| D | Parity gate uses the same agent that did the translation as its own judge — no independence | High |
| E | Security audit runs after Integration — critical findings are discovered after `main.go` is wired | Medium |

---

## Fix A — Content-based input hash

**Root cause:** [`main.rs:882`](crates/cli/src/main.rs#L882) computes `sha256(source_dir_path_string)`.
Changing file contents does not change this hash, so `resume` logic never re-runs discovery even
when the codebase has changed.

| # | Task | Status |
|---|------|--------|
| 1 | Replace path-string hash with a **merkle hash of file contents**: walk `source_dir`, sort paths, hash each file's bytes, feed all hashes into a final SHA-256 — use this as `input_hash` in `phase_discovery` | `pending` |
| 2 | Extract the merkle hash logic into `crates/engine/src/hashing.rs` as `pub fn merkle_hash_dir(root: &Path) -> Result<String, std::io::Error>` | `pending` |
| 3 | Apply the same merkle hash to `phase_schema_translation` and `phase_mapping` resume checks — both currently skip on artifact existence alone with no content validation | `pending` |
| 4 | Add a unit test in `hashing.rs`: write two temp dirs with different file contents, assert their merkle hashes differ; write the same content in different order, assert hashes are equal (sorted traversal is deterministic) | `pending` |

---

## Fix B — Feed full discovery context to Mapping agent

**Root cause:** [`main.rs:1270`](crates/cli/src/main.rs#L1270) only passes `class_inventory.json`
and `function_inventory.json`. The remaining six artifact types are never mentioned in the task file.

| # | Task | Status |
|---|------|--------|
| 5 | Extend the mapping task file template to include all relevant discovery artifacts as readable inputs: `endpoint_inventory.json`, `error_path_inventory.json`, `concurrency_inventory.json`, `side_effect_inventory.json`, `security_inventory.json` | `pending` |
| 6 | Extend `MappingEntry` with optional behavioral annotation fields: `is_async: bool`, `has_side_effects: bool`, `error_handling: Option<String>` (e.g. `"raises ValueError"`) — agent populates these from the richer context | `pending` |
| 7 | Update `PatternMap` schema in the task prompt to document the new fields so the agent knows to emit them | `pending` |
| 8 | Pass `MappingEntry.is_async` and `MappingEntry.has_side_effects` through to the Restructure task file so skeleton stubs are pre-annotated — agent generates `// async: true` or `// side-effect: network` comments in stubs for Module Transform to act on | `pending` |

---

## Fix C — Schema Translation must follow Dependency Resolution

**Root cause:** `WorkflowPhase::SchemaTranslation` is ordered before `DependencyResolution` in the
pipeline. The schema translation agent generates Go ORM structs without knowing which ORM was chosen.

| # | Task | Status |
|---|------|--------|
| 9  | Reorder phase execution: `SchemaTranslation` must declare a dependency edge on `DependencyResolution` in the pipeline graph — it cannot start until `dependency_resolution.json` is written and all HITL items are resolved | `pending` |
| 10 | Pass the resolved ORM choice from `dependency_resolution.json` into the schema translation task file — agent reads `resolved[].go_module` for the ORM package and generates structs/queries using that specific package's conventions | `pending` |
| 11 | Add a `SchemaTranslationOrmGate` — fails if `dependency_resolution.json` has no resolved entry for the Python ORM package (e.g. `sqlalchemy`) before schema translation starts | `pending` |
| 12 | Update `flask_pipeline.json` and `flask_mongo_pipeline.json` — add a `depends_on: ["node.dependency_resolution"]` edge to `node.schema_translation` | `pending` |

---

## Fix D — Adversarial parity judge

**Root cause:** [`phase_parity`](crates/cli/src/main.rs#L1494) uses the same `agent_config` (same
model, same session context) that ran the translation phases. The judge is not independent — it
cannot reliably find its own mistakes.

The fix introduces a second agent with a separate config and an explicitly adversarial prompt.
Its only job is to find failures, not confirm success.

| # | Task | Status |
|---|------|--------|
| 13 | Add `adversarial_agent_config: Option<AgentConfig>` to the pipeline node config for `node.parity` — when present, runs the adversarial judge; when absent, falls back to current behavior (with a deprecation warning) | `pending` |
| 14 | Implement `AdversarialParityJudge<R: SubprocessRunner>` in `crates/engine/src/phase_agents.rs` — separate struct from `ParityGate`, different prompt posture | `pending` |
| 15 | Adversarial judge prompt: *"Your only goal is to find behavioral differences between the Python and Go implementations. Assume the translation has bugs. List every discrepancy you find. If you cannot find any after exhaustive checking, say so explicitly and explain what you checked."* — never ask it to confirm correctness | `pending` |
| 16 | Two-stage verdict: `ParityGate` runs first and produces its report; `AdversarialParityJudge` runs second and receives **both the Go source and the ParityGate's report** as inputs — it looks specifically for gaps in what the first judge claimed was clean | `pending` |
| 17 | Final `parity_report.json` includes both verdicts: `gate_verdict` (from `ParityGate`) and `adversarial_verdict` (from `AdversarialParityJudge`) — pipeline only marks `ParityGate` as `Succeeded` when both agree there are zero violations | `pending` |
| 18 | Add `AdversarialParityJudge` to `lib.rs` pub exports | `pending` |

---

## Fix E — Security audit before Integration

**Root cause:** `WorkflowPhase::SecurityAudit` currently runs after `Integration` — critical findings
are raised after `main.go` is already wired. A `CRITICAL` bandit/gosec finding at that point means
undoing the entire integration step.

| # | Task | Status |
|---|------|--------|
| 19 | Move `SecurityAudit` to run after `ModuleTransform` and before `Integration` — at that point all Go module files exist and can be linted, but `main.go` has not been generated yet | `pending` |
| 20 | Add a `SecurityAuditBlockingGate` — fails on any finding with severity `CRITICAL` or `HIGH`; blocks `Integration` from starting | `pending` |
| 21 | Reorder the `WorkflowPhase` match arms in `cmd_run_real_impl` to reflect the new position | `pending` |
| 22 | Update `flask_pipeline.json` and `flask_mongo_pipeline.json` — move `node.security_audit` between `node.module_transform` and `node.integration`; update `depends_on` edges accordingly | `pending` |

---

## Regression tests

| # | Task | Status |
|---|------|--------|
| 23 | Add an integration test that modifies a source file after discovery runs and asserts the merkle hash changes — verifying Fix A does not regress | `pending` |
| 24 | Add a unit test for `AdversarialParityJudge` using `MockSubprocessRunner` — mock a case where `ParityGate` says `passed: true` but the adversarial judge finds a violation — assert final report is `passed: false` | `pending` |
