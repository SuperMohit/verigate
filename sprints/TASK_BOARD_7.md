# VeriGate Task Board 7 — Composability & Language-Generic Pipeline

## Context

The pipeline is currently hardwired to Python → Go. The execution layer (DAG, incremental
hashing, HITL, gates, agent retry) is already generic. What's missing is a seam between the
orchestration engine and the language-specific content layer.

This board adds four composability seams in dependency order:

1. **`SourceExtractor` trait** — swap in any language backend for file enumeration and AST extraction
2. **Open `WorkflowPhase`** — remove the closed-enum lock-in so new phases require no core change
3. **`PhaseAgent` trait** — dispatch phases dynamically from a registry instead of by name
4. **`AnalysisTool` trait** — register static analysis tools without hardcoded free functions

None of these tracks removes existing behaviour. Python → Go continues to work as a first-class
registered backend. Each track is independently shippable.

---

## Track A — `SourceExtractor` Trait

The primary unlock. Once extraction is behind a trait, the rest of the pipeline (hashing,
incremental, HITL, gates) already operates on language-neutral artifact types.

| # | Task | Status |
|---|------|--------|
| A1 | Define `SourceExtractor` trait in `crates/engine/src/discovery.rs`: methods `language_id(&self) -> &str`, `file_extensions(&self) -> &[&str]`, `enumerate(&self, input: &FileEnumerationInput) -> Result<FileInventoryArtifact, ExtractionError>`, `extract_ast(&self, input: &AstExtractionInput) -> Result<AstArtifacts, ExtractionError>` | `pending` |
| A2 | Define `FileEnumerationInput` and `AstExtractionInput` as language-neutral structs (root_dir, extractor_version, input_hash) — replacing `PythonFileEnumerationInput` and `PythonAstExtractionInput` | `pending` |
| A3 | Define `AstArtifacts` as a language-neutral output bundle: `file_inventory`, `class_inventory`, `function_inventory`, `endpoint_inventory`, `error_path_inventory`, `concurrency_inventory`, `side_effect_inventory`, `dependency_artifact` (all `Option`) | `pending` |
| A4 | Implement `PythonExtractor` as a concrete `SourceExtractor` — wraps the existing `PythonFileEnumerator` and `PythonAstExtractor` logic, `language_id` returns `"python"` | `pending` |
| A5 | Add `ExtractorRegistry` in `crates/engine/src/discovery.rs`: `register(extractor: Box<dyn SourceExtractor>)`, `get(language_id: &str) -> Option<&dyn SourceExtractor>` | `pending` |
| A6 | Add `source_language: String` field to `PipelineConfig` (default `"python"` for backwards compat) | `pending` |
| A7 | Update discovery phase in CLI to look up `source_language` from `PipelineConfig`, resolve via `ExtractorRegistry`, and call `extractor.enumerate()` / `extractor.extract_ast()` | `pending` |
| A8 | Keep `PythonFileEnumerator` and `PythonAstExtractor` as public types (they are used in tests) but mark them as the default Python impl of `SourceExtractor`, not the only path | `pending` |
| A9 | Update parity test in `parity.rs` to use `ExtractorRegistry::default()` (which pre-registers `PythonExtractor`) rather than calling `PythonAstExtractor` directly | `pending` |

---

## Track B — Open `WorkflowPhase`

`WorkflowPhase` is a closed enum in `crates/core/src/model.rs`. Every new phase requires editing
core + every match site. Add an escape hatch so custom phases can be defined in pipeline JSON
without a code change.

| # | Task | Status |
|---|------|--------|
| B1 | Add `WorkflowPhase::Custom(String)` variant to the enum in `crates/core/src/model.rs` — serializes/deserializes as the inner string (e.g. `"LINT_PYTHON"`) | `pending` |
| B2 | Update all exhaustive `match` on `WorkflowPhase` in the engine and CLI to add a `Custom(_)` arm — behaviour: delegate to the `PhaseAgent` registry (Track C), or skip if no agent is registered | `pending` |
| B3 | Add `DiscoveryArtifactKind::Custom(String)` variant with `file_name()` returning `"{slug}.json"` — allows pipeline JSON to reference new artifact kinds without a core change | `pending` |
| B4 | Update `DiscoveryArtifactKind::file_name()` match to handle `Custom(s)` | `pending` |
| B5 | Add a round-trip serde test for `WorkflowPhase::Custom("MY_PHASE".into())` and `DiscoveryArtifactKind::Custom("my_artifact".into())` | `pending` |

---

## Track C — `PhaseAgent` Trait

Phase agents (`MappingAgent`, `RestructureAgent`, etc.) are concrete structs with no shared
interface. Add a trait so new phases can be registered without touching `phase_agents.rs` or
the CLI dispatch loop.

| # | Task | Status |
|---|------|--------|
| C1 | Define `PhaseAgent` trait in `crates/engine/src/phase_agents.rs`: `phase_id(&self) -> &str`, `run(&self, ctx: &PhaseContext) -> Result<PhaseOutput, PhaseAgentError>` | `pending` |
| C2 | Define `PhaseContext` — carries `root_dir`, `artifact_dir`, `agent_config: Option<&AgentConfig>`, `source_language`, `target_language` | `pending` |
| C3 | Define `PhaseOutput` — `artifacts: Vec<MaterializedArtifact>`, `notes: String` | `pending` |
| C4 | Implement `PhaseAgent` for each existing concrete agent: `MappingAgent`, `RestructureAgent`, `ModuleTransformAgent`, `IntegrationAgent`, `ParityGate`, `SchemaTranslationAgent` — `phase_id` returns the matching `WorkflowPhase` serialised string | `pending` |
| C5 | Add `PhaseAgentRegistry` in `crates/engine/src/phase_agents.rs`: `register(agent: Box<dyn PhaseAgent>)`, `get(phase_id: &str) -> Option<&dyn PhaseAgent>` | `pending` |
| C6 | Update CLI executor loop (`cmd_run_real_impl`) to dispatch phases through `PhaseAgentRegistry` instead of the current `match phase { WorkflowPhase::Mapping => ..., ... }` arms | `pending` |
| C7 | Ensure `WorkflowPhase::Custom(s)` arms in the executor loop resolve to `registry.get(s)` — unknown phase logs a warning and skips | `pending` |

---

## Track D — `AnalysisTool` Trait

`run_bandit`, `run_mypy`, `run_go_vet`, etc. are free functions. Add a trait so tools can be
registered, composed, and swapped without editing `phase_agents.rs`.

| # | Task | Status |
|---|------|--------|
| D1 | Define `AnalysisTool` trait in `crates/engine/src/gates.rs`: `tool_name(&self) -> &str`, `applicable_language(&self) -> &str`, `run(&self, root_dir: &Path) -> StaticAnalysisReport` | `pending` |
| D2 | Wrap each existing free function as a unit struct implementing `AnalysisTool`: `BanditTool`, `MypyTool`, `GosecTool`, `StaticcheckTool`, `ErrcheckTool`, `GoVetTool` | `pending` |
| D3 | Add `ToolRegistry` in `gates.rs`: `register(tool: Box<dyn AnalysisTool>)`, `tools_for(language: &str) -> Vec<&dyn AnalysisTool>` | `pending` |
| D4 | `ToolRegistry::default()` pre-registers all six existing tools with correct `applicable_language` values (`"python"` or `"go"`) | `pending` |
| D5 | Update `SecurityAuditPhase` (Task Board 4 / `phase_security_audit`) to iterate `registry.tools_for(target_language)` instead of calling the free functions by name | `pending` |
| D6 | Keep the original free functions (`run_bandit`, etc.) as public — they delegate to the corresponding struct impl, preserving the existing public API | `pending` |

---

## Track E — Core Type Cleanup (language-neutral schema)

Rename Python/Go-specific fields in `crates/core/src/discovery.rs` so the schema works for any
language pair. Purely additive or rename — no behaviour change.

| # | Task | Status |
|---|------|--------|
| E1 | Rename `PythonImportRecord` → `ImportRecord`, add `language: String` field; keep `PythonImportRecord` as a type alias for one release cycle | `pending` |
| E2 | Rename `PythonDependencyRecord` → `DependencyRecord`; `PythonDependencyArtifact` → `DependencyArtifact` | `pending` |
| E3 | Rename `GoPackageOption` → `TargetPackageOption`; `go_module` → `target_module`; `go_import_path` → `target_import_path` | `pending` |
| E4 | Rename `ResolvedDependency.go_module` → `target_module` and `go_import_path` → `target_import_path`; update all callers in CLI and dependency_resolver | `pending` |
| E5 | Replace `OrmFramework` closed enum with `orm_framework: String` on `DatabaseModelRecord` — existing serialised values (`"SQL_ALCHEMY"`, `"DJANGO_ORM"`, `"PEEWEE"`, `"UNKNOWN"`) remain valid strings | `pending` |
| E6 | Remove `DiscoveryArtifactKind::PythonDependencies` — it duplicates `DependencyInventory`; migrate any pipeline JSON references | `pending` |
| E7 | Add `target_language: String` field to `PipelineConfig` (default `"go"` for backwards compat); surface it in `PhaseContext` (Track C2) | `pending` |

---

## Track F — Tests & Validation

| # | Task | Status |
|---|------|--------|
| F1 | Add an `ExtractorRegistry` integration test: register a `StubExtractor` for `"stub"`, set `source_language: "stub"` in a minimal `PipelineConfig`, run discovery phase, assert correct artifacts are written | `pending` |
| F2 | Add a `PhaseAgentRegistry` unit test: register a `NoOpPhaseAgent` for `"CUSTOM_PHASE"`, execute via registry, assert `PhaseOutput` is returned without error | `pending` |
| F3 | Add a `ToolRegistry` unit test: register a tool for `"rust"`, call `tools_for("rust")`, assert it's returned; `tools_for("go")` returns the default set | `pending` |
| F4 | Add a pipeline JSON round-trip test with `source_language: "typescript"`, `target_language: "rust"`, and a `WorkflowPhase::Custom("TRANSPILE")` node — assert `PipelineConfig` deserializes correctly | `pending` |
| F5 | Run full existing test suite after each track merges; confirm zero regressions on `Python` extractor, existing phase agents, and static analysis tools | `pending` |
