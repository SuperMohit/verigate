# VeriGate Docs

This folder holds implementation-oriented notes for the system as it is being built.

## How to Read These Docs

- Start with `execution/cli.md` when you want to run VeriGate locally. It explains
  simulation mode, source-backed execution, run persistence, HITL commands, and
  the terminal UI.
- Read `execution/sample-pipeline.md` before editing example pipeline JSON. It
  explains what the minimal DAG demonstrates and how warnings surface in reports.
- Read `foundation/workspace.md`, `foundation/core-models.md`, and
  `foundation/graph-model.md` before changing shared graph or run-state types.
- Read `execution/python-file-enumeration.md`,
  `execution/python-ast-extraction.md`, and `execution/cross-reference-index.md`
  before changing source discovery.
- Read `execution/failure-policy.md`, `verification/gate-framework.md`, and the
  verification docs before changing gate behavior.
- Read the ADRs before changing storage choices, artifact contracts, HITL
  persistence, agent task files, or terminal UI behavior.

## Architecture Decision Records

ADRs capture *why* the first implementation choices were made.  Read these before changing a foundational constraint.

- `adr/001-graph-storage.md` — why Neo4j for the workflow graph and lineage store
- `adr/002-run-storage.md` — why SQLite for run state and artifact metadata
- `adr/003-canonical-artifacts.md` — why canonical JSON artifacts are the source of truth
- `adr/004-registry-lifecycle.md` — the coverage registry state machine and trace-level model
- `adr/005-tracing-policy.md` — reverse-trace design and omission-prone category labeling
- `adr/006-failure-handling.md` — gate result disposition and the failure policy table
- `adr/007-gate-enforcement.md` — how ERROR gates halt the executor loop and mark downstream nodes Skipped
- `adr/008-hitl-persistence.md` — HITL queue persisted to SQLite; `hitl list` and `hitl resolve` commands
- `adr/009-sdk-task-runner.md` — SdkTaskRunner replaces blob injection with tool-enabled Claude sessions
- `adr/010-task-file-pattern.md` — compact per-phase markdown task files as the agent input boundary
- `adr/011-discovery-scope.md` — excluding test, build, and venv directories from Python file enumeration
- `adr/012-tui.md` — ratatui/crossterm TUI with DAG, gate, HITL, artifact, and log panels

## Foundation

- `foundation/workspace.md` for the crate layout and responsibility split
- `foundation/core-models.md` for shared domain types
- `foundation/discovery-artifacts.md` for canonical discovery-phase artifact contracts
- `foundation/graph-model.md` for the canonical graph snapshot and validation rules
- `foundation/graph-repository.md` for the Neo4j-oriented repository boundary
- `foundation/discovery-projection.md` for Neo4j projection from canonical discovery artifacts
- `foundation/planner.md` for DAG validation and deterministic planning

## Execution

- `execution/run-store.md` for SQLite-backed run state persistence
- `execution/merkle-hashing.md` for node hash derivation and invalidation behavior
- `execution/incremental-reverification.md` for downstream invalidation and skip planning from prior runs
- `execution/python-file-enumeration.md` for deterministic Python source file discovery
- `execution/python-ast-extraction.md` for tree-sitter based Python artifact extraction
- `execution/cross-reference-index.md` for canonical entity-to-source location indexing
- `execution/cli.md` for the plan/run/inspect/report/HITL/watch CLI commands, simulation and source-backed execution modes, JSON report schema, and toolchain note
- `execution/sample-pipeline.md` for the minimal sample pipeline and what it demonstrates
- `execution/fixture-project.md` for the real-world Python fixture used in discovery acceptance tests
- `execution/failure-policy.md` for the deterministic gate-result-to-action mapping table and action vocabulary
- `execution/hitl-review.md` for the HITL review queue, review reasons, decisions, and audit trail model
- `execution/cross-db-migration.md` for cross-database migration support (`schema_translation` phase, `TargetConfig`, `SchemaTranslationAgent`, and cross-DB parity mode)
- `execution/security-audit.md` for the `SecurityAudit` pipeline phase, static analysis tool runners (gosec/staticcheck/errcheck/bandit/mypy), security gates, agent role, HITL flow, and severity disposition table
- `execution/dependency-resolution.md` for the dependency-resolution layer — `python_dependencies.json`, three-tier Python→Go package mapping, `DependencyAnalysisAgent` analysis-only role, HITL flow, `dependency_resolution.json` schema, current wiring status, and known hard cases table

## Analysis

- `analysis/dominators.md` for critical-node identification in the DAG
- `analysis/scc.md` for feedback-loop detection in dependency graphs
- `analysis/verification-tiers.md` for deterministic tier assignment from graph structure

## Registry

- `registry/discovery-initialization.md` for seeding the coverage registry from discovery outputs
- `registry/omission-categories.md` for elevated-scrutiny labels on omission-prone entities
- `registry/schema.md` for coverage registry entities, mappings, levels, and exclusions

## Verification

- `verification/gate-framework.md` for deterministic gate execution plumbing
- `verification/completeness.md` for six-level omission and hallucination checks
- `verification/information-bounds.md` for novelty and suspicious-expansion detection
- `verification/parity-harness.md` for the differential and replay-style test harnesses
- `verification/fuzzy-nodes.md` for the `FuzzyJudge` trait, `ConsensusNode`, and the `LlmJudgeStub` placeholder

## Working rule

- Add or update a focused doc in `docs/` when a task materially changes how the system works.
- Add an ADR in `docs/adr/` when a foundational choice is made that would be non-obvious to revisit later.
- Keep these docs explanatory rather than duplicating Rust API docs line-by-line.
- Use rustdoc for code-level API details and `docs/` for system behavior, examples, and design intent.
