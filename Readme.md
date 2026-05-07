# VeriGate

A verification-first pipeline engine for AI-assisted code migration. VeriGate models agent
pipelines as directed acyclic graphs, surrounds every node with deterministic gates, and
enforces bidirectional traceability — so a hallucination at one step cannot silently corrupt
all downstream outputs.

The reference implementation targets **Python → Go** migration. It can run in a
deterministic simulation mode from pipeline JSON, or execute a real source-backed migration
flow that discovers Python artifacts, invokes phase agents, runs toolchain checks, persists
run state to SQLite, and exposes a terminal UI for live inspection.

## Current Implementation

This repository is a Rust workspace with four crates:

| Crate | Responsibility |
|---|---|
| `crates/core` | Shared graph, run, artifact, registry, discovery, and status models |
| `crates/engine` | DAG planning, hashing, discovery extraction, phase agents, gates, HITL, run storage, analysis utilities |
| `crates/graph-store` | Neo4j-oriented graph repository boundary |
| `crates/cli` | `verigate` command-line interface and ratatui/crossterm watch UI |

Implemented pipeline phases include discovery, schema translation, mapping, restructure,
module transform, integration, security audit, and parity gate. The security phase can
collect Go static-analysis output from `gosec`, `staticcheck`, and `errcheck`; Python
analysis helpers include tree-sitter based discovery, dependency declaration/import
extraction, and Bandit and mypy runners.

## Quick Start

The workspace pins Rust `1.88.0` in `rust-toolchain.toml`. If another Cargo binary is
earlier in your `PATH`, run the commands through `rustup run 1.88.0 cargo ...`.

Build and test the workspace:

```sh
cargo test
```

Plan a pipeline without writing run state:

```sh
cargo run -p verigate-cli -- plan examples/sample_pipeline.json
```

Run the deterministic sample and inspect the persisted run:

```sh
cargo run -p verigate-cli -- run examples/sample_pipeline.json --run-id sample-001
cargo run -p verigate-cli -- inspect sample-001
cargo run -p verigate-cli -- report sample-001 --pretty
```

Run against the fixture Python project and materialize artifacts under `verigate-output/`:

```sh
cargo run -p verigate-cli -- run examples/flask_pipeline.json \
  --source examples/fixture_project \
  --output verigate-output \
  --run-id fixture-001
```

Launch the terminal UI for the latest or a specific run:

```sh
cargo run -p verigate-cli -- watch
cargo run -p verigate-cli -- watch --run-id fixture-001 --output verigate-output
```

The `run` command also supports `--tui` for a live UI during execution and `--resume` to
skip phases whose output artifacts already exist on disk.

## CLI Surface

| Command | Purpose |
|---|---|
| `plan <pipeline.json>` | Validate graph topology and print deterministic execution order |
| `run <pipeline.json>` | Execute a simulation or source-backed run, then persist a SQLite `RunSnapshot` |
| `inspect <run-id>` | Print human-readable run state from SQLite |
| `report <run-id> [--pretty]` | Emit a machine-readable JSON report |
| `hitl list` | List pending or resolved human-in-the-loop review items |
| `hitl resolve <item-id> <approve|retry|reject>` | Persist a reviewer decision |
| `watch` | Open the terminal UI for run status, gates, HITL, artifacts, and logs |

The default run store is `verigate-runs.db`. The default artifact directory is
`verigate-output/`.

## Examples and Docs

The root README gives the system-level thesis. The implementation docs explain what the
engine is doing at each layer:

| Read this | What it explains |
|---|---|
| [`docs/README.md`](docs/README.md) | Map of all implementation notes and ADRs |
| [`docs/execution/cli.md`](docs/execution/cli.md) | How `verigate` plans, runs, persists, reports, handles HITL, and opens the watch UI |
| [`docs/execution/sample-pipeline.md`](docs/execution/sample-pipeline.md) | What the minimal sample DAG demonstrates and why warning gates still matter |
| [`docs/foundation/graph-model.md`](docs/foundation/graph-model.md) | How workflow nodes, dependency edges, lineage edges, artifacts, and gates form the canonical graph |
| [`docs/foundation/discovery-artifacts.md`](docs/foundation/discovery-artifacts.md) | What deterministic discovery emits before agents start transforming code |
| [`docs/execution/python-ast-extraction.md`](docs/execution/python-ast-extraction.md) | How Python source is converted into canonical inventories |
| [`docs/execution/dependency-resolution.md`](docs/execution/dependency-resolution.md) | How Python packages are classified into auto-resolved, human-confirmed, and human-chosen Go mappings |
| [`docs/execution/run-store.md`](docs/execution/run-store.md) | How run state, node results, gate results, artifact materializations, and HITL items are stored in SQLite |
| [`docs/execution/failure-policy.md`](docs/execution/failure-policy.md) | How gate severity and status become proceed, review, skip, halt, or fail actions |
| [`docs/registry/schema.md`](docs/registry/schema.md) | How bidirectional coverage tracks mapped, implemented, wired, verified, and excluded source entities |
| [`docs/verification/gate-framework.md`](docs/verification/gate-framework.md) | How deterministic gates execute and report evidence |

The example inputs are:

- `examples/sample_pipeline.json`: minimal simulation pipeline.
- `examples/flask_pipeline.json`: source-backed Python-to-Go fixture pipeline.
- `examples/flask_mongo_pipeline.json`: cross-database migration pipeline configuration.
- `examples/fixture_project/`: Python fixture used by discovery and execution tests.

## 1. Problem Statement

AI agents executing multi-step software engineering tasks (code generation, migration, refactoring, debugging) are vulnerable to **cascading corruption**: if one agent hallucinates at a critical step, all downstream outputs are poisoned beyond recovery. The fundamental challenge is verifying correctness at each step without relying solely on probabilistic (LLM-based) evaluation.

### Core Failure Modes

- **Hallucination propagation**: Agent fabricates a code entity, downstream agents build on it
- **Silent omission**: Agent drops a function, error handler, or background job — nothing fails, but the output is incomplete
- **Semantic drift**: Agent produces structurally valid output that subtly diverges from the intended behavior
- **Cascading corruption**: A single incorrect decision at a dominator node corrupts every downstream node

### Design Thesis

Model the agent pipeline as a **directed acyclic graph (DAG)** where each node produces a single verifiable artifact. Surround every node with **deterministic verification gates** that catch errors without LLM involvement. Reserve expensive probabilistic verification (multi-agent consensus, LLM-as-judge) for the small number of inherently fuzzy decision nodes.

---

## 2. Foundational Principles

### 2.1 Decomposition Principle

**Decompose until each node produces a single output artifact verifiable by a single deterministic tool.**

If a node requires two different tools to verify its output (e.g., type checking AND behavioral testing), split it into two nodes with a gate between them. The decomposition is driven by verification capabilities, not by natural task boundaries.

### 2.2 Tiered Verification

Not all nodes need the same verification intensity. Assign tiers based on graph analysis:

**Tier 0 — Structural (instant, always-on):** Schema validation, type checking, constraint satisfaction. Does the output parse? Are required fields present?

**Tier 1 — Provenance (low cost):** Force the agent to cite specific inputs for each output claim. Check: does the output follow from the cited evidence?

**Tier 2 — LLM-as-Judge (moderate cost):** A separate model evaluates against a specific rubric. Only used when deterministic checks are inconclusive.

**Tier 3 — Multi-Agent Consensus (high cost, dominator nodes only):** N independent generations with structured disagreement detection. Reserved for nodes that dominate many downstream nodes.

### 2.3 Bidirectional Tracing

Every verification gate operates in two directions:

**Forward trace:** Every entity in the output traces back to a source input → prevents hallucination (nothing fabricated).

**Reverse trace:** Every entity in the source input traces forward to an output → prevents omission (nothing dropped).

Together these form a **bijective completeness proof**.

### 2.4 Deterministic-First Philosophy

Exhaust deterministic checks before spending tokens on probabilistic ones. The software engineering toolchain (compilers, linters, type checkers, test frameworks, static analyzers) is a pre-built deterministic verification stack. LLM-as-judge becomes a fallback, not the primary gate.

---

## 3. Graph-Theoretic Verification Framework

### 3.1 DAG Structure

The agent pipeline is modeled as a computation graph with three interleaved layers:

**Layer 1 — Task Graph:** Nodes are subtasks, edges are dependencies. Defines what needs to happen.

**Layer 2 — Data Flow Graph:** Nodes are artifacts/outputs, edges are data lineage. Defines what flows between agents.

**Layer 3 — Verification Graph:** Nodes are verification gates, edges are verification dependencies. Defines what must be checked.

### 3.2 Dominator Analysis for Critical Path Identification

A node D **dominates** node N if every path from the source to N passes through D. Dominator nodes are critical — a hallucination there corrupts everything they dominate.

```
verification_tier(node) = f(
    dominated_count,     # How many nodes depend on this one
    total_nodes,         # Size of the graph
    is_on_critical_path, # Longest path membership
    has_side_effects     # Irreversibility
)
```

Dominator nodes get Tier 3 verification. Non-dominator leaf nodes get Tier 0.

### 3.3 Taint/Provenance Tracking

Label every data element with its source. As data flows through the graph, taint propagates via set union. At any node, if the output contains information not traceable to its taint set, it is flagged as a hallucination.


### 3.4 Strongly Connected Component Detection

Tarjan's algorithm identifies feedback loops in the agent graph. These are dangerous — they can create hallucination amplification loops. Every SCC gets a mandatory verification barrier and convergence monitor.

### 3.5 Incremental Re-verification

When a step fails and retries, only re-verify nodes reachable from the failed node in the DAG. Everything else is cached. Same principle as incremental compilation in build systems.

---

## 4. Three Cross-Cutting Verification Layers

These layers operate on the graph itself, not on individual nodes.

### 4.1 Merkle DAG — Tamper Detection and Cache Invalidation

Every node produces an output artifact. Hash it. Include parent hashes in the child hash.

```
node_hash = sha256(
    parent_hashes +
    output_hash +
    node_type_version
)
```

**Benefits:**
- **Cache invalidation**: When source changes, only nodes with changed input hash chains re-execute
- **Audit trail**: Full hash chain from every output line back to its source input
- **Retry integrity**: Retried nodes get new hashes; downstream automatically invalidates



**Pre-calibrated bounds per node type:**

| Node type | Expected info ratio | High ratio indicates |
|---|---|---|
| AST extraction | ~1.0 (lossless) | Fabricated code entities |
| Pattern mapping | ~1.0 (bijective) | Invented mappings |
| Struct generation | 1.1–1.3 | Hallucinated fields |
| Function translation | 1.2–1.5 | Invented logic |
| Concurrency redesign | 1.3–1.8 | Invented sync points |
| Integration assembly | ~1.05 | Ghost wiring code |

### 4.3 Curry-Howard Correspondence — Proof Structure

Types are propositions, programs are proofs. Applied to agent systems: node output schemas are propositions, node executions are proofs, and the DAG structure is a proof tree.

Each gate is a proposition that must be proved (satisfied). The DAG structure defines which propositions depend on which. A complete, all-gates-passing execution is a constructive proof that the output is correct.

**Practical payoff:** If a proposition is proved at node N, all downstream nodes can assume it without re-checking. This eliminates redundant verification.

The fuzzy nodes (LLM decisions) are **axioms** — propositions accepted without proof. The fewer axioms, the stronger the proof. The decomposition strategy minimizes axioms: 8 fuzzy nodes out of 79 total = 90% verified propositions, 10% axioms.

### 4.4 How the Three Layers Compose

```
Curry-Howard:    WHAT must be proved at each node (the gate condition)
Merkle DAG:      WHEN to re-prove (which nodes are invalidated)
Info-theoretic:  WHERE hallucination likely occurred (anomaly detection)
```

---

## 5. Bidirectional Coverage Registry

The coverage registry is the central data structure that enforces both forward and reverse traceability. It runs as a parallel track alongside the main pipeline.

### 5.1 Registry Lifecycle

**Phase 1 — Discovery (PENDING):** Registry is created. Every entity gets a row with status `PENDING`.

**Phase 2 — Mapping (MAPPED):** As pattern and dependency decisions are made, entities transition to `MAPPED` with their target Go entity or mapping target recorded.

**Phase 3 — Restructure (STRUCTURED):** As architectural restructuring is completed, entities transition to `STRUCTURED`. This phase ends with an explicit gate: skeleton compiles and interfaces resolve before module transform can begin.

**Phase 4 — Module Transform (IMPLEMENTED):** As code is generated, entities transition to `IMPLEMENTED`.

**Phase 5 — Integration (WIRED):** As modules are assembled, entities that need runtime registration (routes, workers, middleware) transition to `WIRED`.

**Phase 6 — Parity Gate (VERIFIED):** As behavioral tests pass, entities transition to `VERIFIED`.

**Hard rule:** At each phase boundary, no entity may remain in the previous status unless explicitly marked `EXCLUDED` with a documented justification. Silent drops are forbidden.

### 5.2 Six Levels of Reverse Tracing

Omission can happen at any granularity. The registry tracks coverage at six levels simultaneously:

**Level 1 — Module:** Every Python file → a Go package. `set(python_modules) ⊆ domain(module_mapping)`.

**Level 2 — Type:** Every Python class → a Go struct (or set of structs). One-to-many is ok, one-to-zero is not.

**Level 3 — Function:** Every Python public function/method → a Go function. `set(python_public_functions) ⊆ domain(function_mapping)`.

**Level 4 — Endpoint:** Every API route, CLI command, WebSocket handler, background task → exact Go counterpart. Bijective, not just surjective: `set(python_endpoints) == set(go_endpoints)`.

**Level 5 — Branch:** Every conditional branch, error path, and edge case → a corresponding Go branch. Verified by control flow graph comparison between Python and Go, with conditions normalized through the type mapping.

**Level 6 — Side Effect:** Every side effect call (notifications, analytics, logging, metrics) → a corresponding Go call. Side effects are the entities agents most commonly drop because they seem peripheral.

Levels 4 through 6 require elevated scrutiny. Endpoint, branch, and side-effect omissions should map to stronger failure policy and human-review requirements than lower-level misses.

### 5.3 Especially Dangerous Omission Categories

These categories require elevated scrutiny with hard gates:

- **Background/async work** — celery tasks, cron jobs, signal handlers, scheduled cleanups
- **Error/edge case handlers** — custom exception handlers, fallback logic, retry mechanisms, circuit breakers
- **Middleware and decorators** — Python decorators contain real logic that must be preserved
- **Implicit behaviors** — `__init__`, `__del__`, `__enter__`/`__exit__`, `__getattr__`
- **Configuration and initialization** — module-level code, env var reading, connection pool setup

---

## 6. Reference Architecture: Python-to-Go Migration

### 6.1 Top-Level DAG

The migration is structured as 6 top-level phases, with pattern mapping, dependency mapping, and restructure substeps expanded as explicit sub-DAGs:

```
Phase 1: Codebase Discovery
    ├── Phase 2a: Pattern Mapping
    ├── Phase 2b: Dependency Mapping
    └── Phase 3: Architecture Restructuring
        ├── 3a: Decompose Classes
        ├── 3b: Flatten Hierarchy
        ├── 3c: Redesign Packages
        └── 3d: Redesign Concurrency
Phase 4: Module Transform (per module)
Phase 5: Integration Assembly
Phase 6: Parity Gate
```

The coverage registry runs as a parallel track, receiving updates from every phase.

### 6.2 Sub-DAG: Codebase Discovery

Creates the source-of-truth registry and the canonical discovery artifacts. 9 nodes, 6 forward gates, 6 reverse gates, 0 fuzzy nodes.

**Canonical artifact contract:**

Discovery emits canonical deterministic artifacts before any Neo4j ingestion or UI rendering. These artifacts are the source of truth for hashing, diffing, replay, and graph projection.

Initial discovery artifacts:

- `file_inventory.json`
- `class_inventory.json`
- `function_inventory.json`
- `endpoint_inventory.json`
- `dependency_inventory.json`
- `error_path_inventory.json`
- `concurrency_inventory.json`
- `side_effect_inventory.json`
- `registry_seed.json`
- `discovery_manifest.json`

These artifacts must be deterministic, normalized, versioned, and sufficient to rebuild graph projections without re-reading source files.

| Step | Action | Forward gate | Reverse gate |
|---|---|---|---|
| 1a | Enumerate files (walk dir tree) | File count matches filesystem | All `.py` files accounted for |
| 1b | Identify entry points (main, wsgi, celery, cli) | Entry points exist in file list | All entry types checked |
| 2a | Extract functions (AST: def, async def) | Counts match AST parse | `grep -c "def " == extracted count` |
| 2b | Extract classes (AST: class, bases, methods) | Classes match AST | `grep -c "class " == extracted count` |
| 3a | Extract endpoints (routes, handlers, WS) | Routes match decorator scan | `grep @app.route == extracted count` |
| 3b | Extract async work (celery, cron, signals) | Tasks match decorator scan | `grep @celery.task == extracted count` |
| 4a | Extract error paths (try/except, raise, assert) | Paths match AST nodes | `grep except == extracted count` |
| 4b | Extract decorators (middleware, wrappers) | Decorators match AST | All `@` decorators accounted for |
| 5a | Extract dependencies (requirements.txt, imports) | Deps match `pip freeze` | Every import has a dep entry |
| 5b | Extract concurrency (async, threading, multiprocessing) | Patterns match AST | All async/await sites counted |
| 6 | Build cross-reference index (entity → file:line) | Every reference resolves | Every source line claimed by an entity |
| 7 | Initialize coverage registry (all entities → PENDING) | Registry count == sum of AST entities | No entity missing from registry |

### 6.3 Sub-DAG: Pattern Mapping

Maps Python idioms to Go idioms. 6 nodes, 5 forward gates, 5 reverse gates, 2 fuzzy nodes.

| Step | Action | Forward gate | Reverse gate |
|---|---|---|---|
| 1 | Extract unique patterns from source AST | Patterns derived from AST | Covers all AST node types used |
| 2a | Lookup known-correct pattern registry | Matched patterns are valid | — |
| 2b | LLM maps unknown patterns *(fuzzy)* | Go idiom is syntactically valid | Every pattern has a mapping |
| 3 | Validate semantic equivalence (micro-tests) | Micro-tests pass for each mapping | Every mapping has a micro-test |
| 4 | Check mapping consistency | No contradictions (same pattern → same idiom) | Bijective? No 1-to-many splits |
| 5 | Classify semantic gaps *(fuzzy)* | Gaps documented with mitigation | Every gap has a strategy |
| Final | — | Pattern count in == pattern count out | 0 unmapped patterns |

**Key technique:** For each mapping, generate a self-contained micro-test. Write the Python pattern and Go equivalent, feed same input, compare outputs. Deterministic validation of semantic equivalence.

### 6.4 Sub-DAG: Dependency Mapping

Maps Python libraries to Go equivalents. 6 nodes, 5 forward gates, 5 reverse gates, 1 fuzzy node.

| Step | Action | Forward gate | Reverse gate |
|---|---|---|---|
| 1a | Parse requirements (requirements.txt, setup.py) | Deps match `pip freeze` | Every import has a dep |
| 1b | Extract used API surface (which lib functions called) | API calls match AST | All lib call sites counted |
| 2a | Lookup known library equivalences | Matched libs are valid | — |
| 2b | LLM maps unknown libraries *(fuzzy)* | Go package exists (`go get` resolves) | Every Py dep has a Go target |
| 3 | Check feature surface coverage | Go API covers Py usage | Every used Py API has Go equiv |
| 4 | Flag coverage gaps (Py feature with no Go equiv) | Gaps have a mitigation plan | No gap left UNRESOLVED |
| 5 | Generate go.mod skeleton | `go mod tidy` succeeds | No phantom Go deps (reverse info bound) |
| Final | — | Py dep count ≤ Go dep count | 0 unmapped, 0 phantom |

### 6.5 Sub-DAG: Decompose Classes

Splits Python god classes into Go interfaces and structs. 10 nodes, 6 gates, 1 fuzzy node.

| Step | Action | Verification |
|---|---|---|
| 1a | Extract methods (AST: names, args, returns) | Inventory matches source AST |
| 1b | Extract fields (AST: `__init__`, class vars) | Field count matches AST |
| 2a | Build intra-class call graph (method → method edges) | Every edge traceable in AST |
| 2b | Build field access map (method → field reads/writes) | Access patterns match AST |
| 3 | Compute coupling matrix (affinity score per method pair) | Matrix symmetric, scores in range |
| 4 | Cluster responsibilities *(fuzzy — dominator)* | No high-coupling edge crosses a cluster boundary |
| 5a | Generate Go interfaces (one per cluster boundary) | `go build` passes on type declarations |
| 5b | Generate Go structs (fields + method stubs) | Structs compile |
| 6 | Verify interface satisfaction | Each struct implements its interface |
| Final | — | Method coverage 100%, no orphan methods |

### 6.6 Sub-DAG: Flatten Hierarchy

Converts Python inheritance to Go composition. 9 nodes, 5 gates, 1 fuzzy node.

| Step | Action | Verification |
|---|---|---|
| 1 | Extract class tree (AST: bases, depth) | Tree matches AST |
| 2 | Compute MRO (C3 linearization) | MRO matches `inspect.getmro()` output |
| 3 | Identify overrides (which methods redefined) | Override set matches AST diff of parent vs child |
| 4 | Detect mixins (stateless bases → interfaces) | Mixin classification matches field analysis |
| 5 | Decide embed vs interface *(fuzzy — dominator)* | No diamond embedding, no ambiguous method promotion |
| 6a | Generate embedded structs (composition fields) | `go build` passes |
| 6b | Generate override stubs (shadow embedded method) | Stubs compile |
| 7 | Generate dispatch parity tests | Go dispatch matches Python MRO for every call |

### 6.7 Sub-DAG: Redesign Packages

Transforms Python module layout to Go package structure. 8 nodes, 5 gates, 2 fuzzy nodes.

| Step | Action | Verification |
|---|---|---|
| 1a | Extract Python import graph (AST: all import stmts) | Graph matches actual file imports |
| 1b | Extract symbol usage (which module uses what) | Usage matches AST |
| 2 | Detect existing cycles (Tarjan SCC on import graph) | SCCs logged, cycle-break strategy per SCC |
| 3 | Classify modules by domain *(fuzzy — dominator)* | Every Python module assigned to exactly one Go package |
| 4 | Propose Go package layout *(fuzzy)* | Topological sort succeeds — no import cycles |
| 5 | Assign types to packages (generate pkg-level type decls) | `go build ./...` on skeleton passes |

### 6.8 Sub-DAG: Redesign Concurrency

Transforms Python asyncio to Go goroutines/channels. 9 nodes, 6 gates, 1 fuzzy node.

| Step | Action | Verification |
|---|---|---|
| 1a | Extract async functions (AST: async def, await) | Inventory matches `grep` for async/await |
| 1b | Extract sync primitives (Lock, Semaphore, Event) | Primitives match AST |
| 2 | Classify concurrency patterns (fan-out, pipeline, pub-sub) | Every async call site has a pattern label |
| 3 | Map to Go primitives *(fuzzy — dominator)* | Mapping in known-correct registry |
| 4a | Generate goroutine stubs (go func + WaitGroup) | `go vet` passes on concurrency skeleton |
| 4b | Generate channel declarations (typed, directional) | Channels compile |
| 5 | Lifecycle analysis (every goroutine has a join point) | No orphan goroutines, context cancellation wired |
| 6 | Generate stress test | `go test -race -count=100` — zero races |

### 6.9 Sub-DAG: Module Transform

Translates individual Python modules to Go. 8 nodes, 5 gates, 0 fuzzy nodes. (Previously decomposed — all verification is toolchain-based.)

| Step | Action | Verification |
|---|---|---|
| 1a | Extract signatures (AST: names, args, returns) | Matches source AST |
| 1b | Extract dependencies (imports for this module) | Matches import graph |
| 2a | Map types (Python types → Go types) | Types compile, fields match |
| 2b | Generate structs (from class definitions) | `go build` passes |
| 3a | Translate function bodies | `go vet` + unit tests pass |
| 3b | Map error handling (try/except → if err) | Error paths preserved |
| 4 | Transform concurrency (asyncio → goroutines) | `go test -race` clean |
| 5 | Assemble module | `go build` on this module |
| Final | — | Per-module parity test passes |

### 6.10 Sub-DAG: Integration Assembly

Wires modules into a runnable service. 7 nodes, 5 forward gates, 5 reverse gates, 0 fuzzy nodes.

| Step | Action | Forward gate | Reverse gate |
|---|---|---|---|
| 1a | Resolve cross-module imports | All imports resolve | — |
| 1b | Wire DI constructors (interface → concrete) | Compiles | All interfaces have a concrete |
| 2a | Generate main.go (entry point + init) | `go build` passes | Registry endpoints all WIRED |
| 2b | Register routes (router setup code) | Compiles | All endpoints in registry are WIRED |
| 3a | Register background workers (cron, queue consumers) | Workers start without panic | Registry jobs all WIRED |
| 3b | Register middleware (auth, logging, CORS) | Middleware compiles | Registry middleware all WIRED |
| 4 | Map configuration (env vars, config files, secrets) | No missing env vars at startup | Every Py env var in Go config |
| 5 | Information bound check (new code ≤ 5% of module sum) | No hallucinated logic | Every new line justified by wiring need |
| Final | — | `go build ./...` passes | All registry entities WIRED |

### 6.11 Sub-DAG: Parity Gate

Proves behavioral equivalence. 7 nodes, 6 forward gates, 6 reverse gates, 0 fuzzy nodes.

| Step | Action | Forward gate | Reverse gate |
|---|---|---|---|
| 1a | Translate test suite (pytest → go test) | Go tests compile | Every Py test has a Go test |
| 1b | Build replay corpus (recorded HTTP, events, jobs) | Corpus is valid | All endpoints represented in corpus |
| 2 | Run translated test suite (`go test ./...`) | All tests pass | Test count Py == test count Go |
| 3a | Differential testing (same input → diff outputs) | Responses match within tolerance | — |
| 3b | Replay traffic (HTTP corpus against both services) | Response diffs are empty | All endpoints hit in corpus |
| 4 | Mutation testing (inject faults → tests must catch) | Mutation score ≥ 80% | Every function mutated at least once |
| 5 | Branch coverage diff (Py CFG vs Go CFG) | No untested branches | Go branch count ≥ Py branch count per function |
| 6 | Performance benchmark (latency, throughput, memory) | Go perf ≥ Py perf | All critical paths benchmarked |
| Final | — | All behavioral tests pass | Registry 100% VERIFIED at all 6 levels |

---

## 7. Verification Techniques Catalog

### 7.1 Deterministic Techniques (Zero LLM Cost)

| Technique | What it checks | Where used |
|---|---|---|
| AST parsing + comparison | Syntactic validity, structural diffs | All discovery and extraction steps |
| Dependency graph extraction | Agent's claims about code structure match reality | Feature add, refactoring, migration |
| Test suite execution | Behavioral preservation / regression | Module transform, parity gate |
| Type checking (`go build`, `go vet`, `mypy`) | Interface compatibility, no new type errors | All code generation steps |
| Mutation testing | Test quality — do tests actually catch bugs? | Parity gate |
| Coverage mapping | Every source entity has a target entity | All phases via registry |
| Benchmark comparison | Performance preserved or improved | Parity gate |
| API surface diffing | Public contracts unchanged | Restructuring, integration |
| Topological sort | No circular dependencies | Package redesign |
| Race detection (`go test -race`) | Concurrency correctness | Concurrency redesign, parity gate |
| Schema validation | Output conforms to expected structure | Every node |
| Set operations (coverage, taint) | Completeness, provenance | Every gate |

### 7.2 Probabilistic Techniques (LLM Cost)

| Technique | When used | Cost justification |
|---|---|---|
| LLM-as-Judge | Deterministic checks inconclusive | Focused rubric, not open-ended |
| Multi-agent consensus | Dominator nodes only | High blast radius justifies cost |
| Dual-generation with diff | Architecture decisions | Uncorrelated failure modes |

### 7.3 Executable Specification Pattern

Instead of producing an answer directly, the agent produces something executable — then run it and verify deterministically. The hallucination manifests as a runtime failure rather than silent corruption.

Example: Agent produces a transformation function. Execute it on known input. Run assertions on the output. If assertions pass, the transformation is correct — regardless of whether the agent's internal reasoning was sound.

### 7.4 Contract-Based Verification (Design by Contract)

Every agent step has preconditions, postconditions, and invariants checked deterministically:

```python
@agent_step(
    preconditions=[
        lambda inp: len(inp.documents) > 0,
        lambda inp: inp.query is not None,
    ],
    postconditions=[
        lambda inp, out: out.answer is not None,
        lambda inp, out: len(out.citations) > 0,
        lambda inp, out: all(
            c.doc_id in [d.id for d in inp.documents]
            for c in out.citations
        ),
    ],
)
def research_agent(input):
    ...
```

### 7.5 Differential Verification (Dual-Path Execution)

Run an LLM path and a deterministic path, compare results. The two paths have uncorrelated failure modes — they are unlikely to both produce the same wrong answer.

### 7.6 Property-Based Verification

Even when the exact output can't be verified, properties that any correct output must satisfy can be checked:

- **Completeness**: Union of subtask outputs covers all input requirements
- **Dependency acyclicity**: Topological sort succeeds
- **Resource consistency**: No conflicting resource claims
- **Interface compatibility**: Output schema of step N matches input schema of step N+1
- **Conservation**: Information in ≈ information out (modulo well-defined transforms)

---

## 8. SDLC Activity Profiles

The verification framework applies across all software engineering activities, not just greenfield code generation. Each activity has a distinct DAG shape:

### 8.1 Greenfield Code Generation

```
Requirements → Architecture → Code Gen → Tests → Integration
   (fuzzy)      (fuzzy)     (verifiable) (verifiable) (verifiable)
```

Verification budget: heavy on the first two nodes, toolchain-based for the rest.

### 8.2 Bug Fixing

```
Bug Report → Reproduce → Localize → Fix → Verify Fix
              (determ.)   (HIGH RISK)      (determ.: test pass + no regression)
```

Dominator: Localize. Elegant bookend verification — failing test must now pass, regression suite must still pass.

### 8.3 Refactoring

```
Identify Target → Plan Refactor → Transform → Verify Equivalence
```

Core invariant: behavior must not change. Same test suite passes before and after. Strongest deterministic verification of any SDLC activity.

### 8.4 Migration (Language/Framework)

```
Analyze Existing → Map Patterns → Restructure Architecture → Transform → Verify Parity
```

Hardest case. Architecture must itself transform. Detailed sub-DAGs defined in Section 6.

### 8.5 Feature Addition

```
Understand Context → Plan Integration → Implement → Verify
      (HIGH RISK)        (HIGH RISK)
```

Two dominator nodes — most dangerous pattern. Force agents to produce specific checkable claims about the existing codebase.

### 8.6 Performance Optimization

```
Profile/Observe → Hypothesize → Implement Fix → Measure
  (deterministic)   (HIGH RISK)                (deterministic)
```

Self-correcting: if the optimization doesn't improve the benchmark, the hypothesis was wrong, rollback and retry.

### 8.7 Universal Pattern

Across all activities:

```
[Understand/Analyze] → [Plan/Decide] → [Execute/Transform] → [Verify]
     dominator           dominator        toolchain-verified    deterministic
```

Invest probabilistic verification in the first two phases. Rely on the toolchain for the last two.

---

## 9. Complete Node Inventory

### 9.1 Summary Statistics

| Sub-DAG | Nodes | Fwd gates | Rev gates | Fuzzy nodes |
|---|---|---|---|---|
| Codebase discovery | 9 | 6 | 6 | 0 |
| Pattern mapping | 6 | 5 | 5 | 2 |
| Dependency mapping | 6 | 5 | 5 | 1 |
| Decompose classes | 10 | 6 | 6 | 1 |
| Flatten hierarchy | 9 | 5 | 5 | 1 |
| Redesign packages | 8 | 5 | 5 | 2 |
| Redesign concurrency | 9 | 6 | 6 | 1 |
| Module transform | 8 | 5 | 5 | 0 |
| Integration assembly | 7 | 5 | 5 | 0 |
| Parity gate | 7 | 6 | 6 | 0 |
| **Total** | **79** | **54** | **54** | **8 (10%)** |

### 9.2 Fuzzy Node Inventory (The 8 Axioms)

These are the only nodes requiring probabilistic verification:

1. **LLM maps unknown patterns** (pattern mapping)
2. **Classify semantic gaps** (pattern mapping)
3. **LLM maps unknown libraries** (dependency mapping)
4. **Cluster responsibilities** (decompose classes)
5. **Decide embed vs interface** (flatten hierarchy)
6. **Classify modules by domain** (redesign packages)
7. **Propose Go package layout** (redesign packages)
8. **Map to Go concurrency primitives** (redesign concurrency)

Every fuzzy node is surrounded by deterministic gates on all sides. The maximum blast radius of any single hallucination is one retry at that node — never cascading corruption.

---

## 10. Traceability Matrix

### 10.1 Per-Node Traceability Properties

| Node | Info ratio | Provenance source | Novel entities indicate |
|---|---|---|---|
| Discovery | 0.1–0.3x | AST → inventory | Fabricated code elements |
| Pattern mapping | ~1.0x | Registry + LLM | Invented mappings |
| Dependency mapping | ≥1.0x | requirements.txt + registry | Ghost dependencies |
| Decompose classes | ~1.2x | Coupling matrix + LLM | Hallucinated responsibilities |
| Flatten hierarchy | ~1.1x | MRO + LLM | Phantom methods |
| Redesign packages | ~1.0x | Import graph + LLM | Fabricated modules |
| Redesign concurrency | 1.3–1.8x | Async inventory + LLM | Invented sync points |
| Module transform | 1.2–1.5x | Pattern + type maps | Hallucinated logic |
| Integration assembly | ~1.05x | Sum of modules | Ghost wiring code |
| Parity gate | 0x (verdict) | Diff of behaviors | The bugs themselves |

### 10.2 Failure Attribution via Merkle Chain

When the parity gate fails, traverse the hash chain backward:

```
Failing test case
  → Go function that produced wrong output
    → Module transform node that generated it
      → Pattern mapping that guided the translation
        → Specific Python idiom in the source

Root cause identified without LLM involvement.
```


## 12. Design Principles Summary

1. **Decompose until each node has one verifiable artifact**
2. **Exhaust deterministic checks before spending LLM tokens**
3. **Every gate checks both directions: forward (correct?) and reverse (complete?)**
4. **Graph structure determines verification budget allocation**
5. **The coverage registry is the proof of completeness**
6. **Merkle hashing gives you caching, auditability, and retry integrity for free**
7. **Information bounds detect hallucination without LLM involvement**
8. **Push architectural decisions into compilable type-level artifacts first, then generate implementation within those constraints**
9. **The type system is your verification framework — a well-typed program doesn't go wrong**
10. **90% deterministic, 10% axioms — minimize the proof surface that depends on LLM judgment**

---

## Features

- **DAG execution engine** — topological scheduling, Merkle-hashed artifacts, incremental re-verification
- **Deterministic gates** — schema, coverage, compilation, and parity checks with no LLM involvement
- **Bidirectional coverage registry** — six-level forward/reverse trace from Python entities to Go output
- **Tool-enabled agents** — Claude reads and writes files directly via `Read`/`Write`/`Bash` tools; no prompt blob injection; agents self-correct compile errors in a feedback loop
- **HITL review queue** — persisted to SQLite; approve, retry, or reject items from the CLI or TUI
- **Terminal UI** — live DAG progress, gate results, HITL queue, artifact browser, and log stream in one view
- **Failure policy** — ERROR gates block downstream nodes; Critical gates stop the run; all states queryable

## Prerequisites

- Rust 1.88+ (via `rustup`; `rust-toolchain.toml` pins the version — use `~/.cargo/bin/cargo`, not a system-installed cargo)
- [Claude Code CLI](https://github.com/anthropics/claude-code) (`claude`) on `$PATH` — required for real agent phases
- Go 1.21+ — required for `go build`/`go vet` verification of generated output

## Installation

```sh
git clone https://github.com/your-org/verigate
cd verigate
~/.cargo/bin/cargo build --release
# Binary at target/release/verigate-cli
```

## Quick start

```sh
# Clone the Python project you want to migrate
git clone <python-repo-url> /tmp/my-project

# Validate and display the execution plan
./target/release/verigate-cli plan examples/flask_pipeline.json

# Simulate a run without Claude (uses artifact hashes from the pipeline JSON)
./target/release/verigate-cli run examples/flask_pipeline.json --run-id demo-001

# Run all phases against a real Python source tree (requires claude on $PATH)
./target/release/verigate-cli run examples/flask_pipeline.json \
  --source /tmp/my-project \
  --output ./verigate-output \
  --run-id my-run

# Inspect a completed run
./target/release/verigate-cli inspect my-run

# Machine-readable JSON report
./target/release/verigate-cli report my-run --pretty

# Watch a live or completed run in the terminal UI
./target/release/verigate-cli watch --run-id my-run --output ./verigate-output
```

## Pipeline phases

Each run executes six phases in topological order. Phases 1 and 6 are pure Rust (no Claude); phases 2–5 each invoke `claude` as a subprocess with a task file.

### Phase 1 — Discovery (Rust, no Claude)

Walks the Python source tree and runs Tree-sitter AST extraction. No LLM involved.

**Produces** (written to `<output>/artifacts/`):

| File | Contents |
|---|---|
| `file_inventory.json` | Every `.py` file with path and entrypoint flag |
| `class_inventory.json` | Classes: name, bases, methods, decorators, file:line |
| `function_inventory.json` | Functions: name, args, is_async, owning class, decorators |
| `endpoint_inventory.json` | Routes: path, HTTP methods, handler function |
| `error_path_inventory.json` | try/except blocks, raise sites, assert statements |
| `concurrency_inventory.json` | async/await sites, threading, multiprocessing |
| `cross_reference_index.json` | Entity → file:line lookup table |
| `registry_seed.json` | Initial coverage registry (every entity → PENDING) |
| `discovery_manifest.json` | Consolidated summary passed to the Mapping agent |
| `discovery_manifest_toc.json` | TOC of all discovery artifacts with content hashes |

**Gate:** `gate.discovery.schema` — validates artifact schemas and entity counts.

### Phase 2 — Mapping (Claude)

Claude reads `discovery_manifest.json` and produces a Python-to-Go entity map.

**Task file:** `<output>/tasks/mapping_task.md`

**Produces:** `artifacts/pattern_map.json` — array of `{python_entity, go_target, kind}` mappings covering every class and function.

**Gate:** `gate.mapping.forward_coverage` — every Python entity in the inventory must have a mapping entry.

### Phase 3 — Restructure (Claude)

Claude reads the inventories and `pattern_map.json`, then generates the Go package skeleton.

**Task file:** `<output>/tasks/restructure_task.md`

**Produces:**
- `artifacts/skeleton.json` — JSON manifest of all Go files (paths + content)
- `go_src/*.go` — Go files materialised to disk; stubs use `panic("not implemented")` for bodies not yet implemented

**Gates:**
- `gate.restructure.compile` — counts skeleton files generated; runs `go build` on the skeleton
- `gate.restructure.interface` — warns if no interface declarations are found

### Phase 4 — Module Transform (Claude)

Claude reads every `go_src` file that contains `panic("not implemented")`, replaces each stub with a real Go implementation, then runs `go vet ./...` and `go build ./...` to verify.

**Task file:** `<output>/tasks/module_transform_task.md`

**Produces:** `artifacts/modules.json` — record of which files were updated; updated `.go` files in `go_src/`.

**Gate:** `gate.module_transform.schema` — validates `modules.json` structure and checks that implementation files have real content (no remaining stubs).

### Phase 5 — Integration Assembly (Claude)

Claude wires all handlers into a runnable entry point: creates `main.go`, registers routes on an `http.ServeMux`, sets up middleware and background workers, and writes `go.mod`.

**Task file:** `<output>/tasks/integration_task.md`

**Produces:**
- `artifacts/integration.json` — JSON manifest of integration files (paths + content)
- `go_src/main.go` (or `go_src/cmd/main.go`) — entry point with all routes registered
- `go_src/go.mod` — module file

**Gate:** `gate.integration.wiring` — checks that `go.mod` and `main.go` (at root or under `cmd/`) exist in `go_src/`. An ERROR here blocks the parity phase.

### Phase 6 — Parity Gate (toolchain, no Claude)

Runs `go build ./...` and behavioral equivalence checks. No LLM involved.

**Produces:** `artifacts/parity_report.json`

**Gates:**
- `gate.parity.completeness` — all registry entities must be in VERIFIED state
- `gate.parity.reverse_trace` (warning) — checks Go endpoint count matches Python endpoint count

## Terminal UI

`verigate-cli watch` opens a five-panel TUI. Navigate with `Tab` or the shortcut keys:

| Key | Panel | What it shows |
|---|---|---|
| `d` | DAG | Node execution state (green = Succeeded, red = Failed, yellow = Running) |
| `g` | Gates | Gate outcomes for the selected node |
| `h` | HITL | Pending review items — `a` approve, `r` retry, `x` reject |
| `f` | Artifacts | Browse and read files in `artifacts/` and `go_src/` |
| `l` | Log | Tail of `agent.log` with phase-label colouring |

Press `q` or `Ctrl-C` to exit.

## HITL review

```sh
# List pending items for a run
./target/release/verigate-cli hitl list --run-id my-run

# Record a decision
./target/release/verigate-cli hitl resolve <item-id> approve --rationale "Mapping looks correct"
./target/release/verigate-cli hitl resolve <item-id> reject  --rationale "Missing error handler"
./target/release/verigate-cli hitl resolve <item-id> retry
```

Decisions persist to SQLite and survive process restarts.

## How agents work

For each of phases 2–5, VeriGate writes a compact markdown task file (< 2 KB) to `<output>/tasks/` describing what to read, what to write, and what constraints to satisfy. It then invokes:

```sh
claude -p "Read and complete the task described in: <task_file>" \
  --allowedTools Read,Write,Bash \
  --max-turns 30 \
  --output-format json \
  --model <model>
```

Claude uses its `Read`, `Write`, and `Bash` tools to read artifact files, write Go output to disk, and run `go build`/`go vet` to self-correct compile errors — all within a single capped session. No large manifest is ever injected into a prompt. The engine reads output artifacts from disk after Claude exits.

Task files are preserved in `<output>/tasks/` after the run for inspection and debugging.





## Development

```sh
# Run all tests
cargo test

# Check without building
cargo check

# Run the SDK end-to-end test against a local Flask checkout
VERIGATE_E2E_SDK=1 VERIGATE_FLASK_SRC=/tmp/flask/src/flask \
  cargo test --test e2e_pipeline sdk_agents_flask -- --nocapture
```
