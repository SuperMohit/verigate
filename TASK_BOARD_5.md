# VeriGate Task Board 5 — Dependency Resolution Phase

## Context

Python → Go dependency mapping is not a lookup table problem — it is a design decision problem.
Some packages have obvious stdlib replacements (`requests` → `net/http`), some have multiple viable
Go equivalents where the right choice depends on the project's usage patterns and team preferences
(`sqlalchemy` → `gorm` vs `sqlx` vs `ent`), and some imply architectural redesigns that no agent
can decide (`celery` → `asynq` vs `machinery` vs goroutines).

**Agents do not make dependency decisions.** An agent's role in this phase is to:
1. Analyse how each package is actually used in the source
2. Enumerate viable Go equivalents with tradeoffs
3. Produce a recommendation with reasoning

All non-trivial decisions are surfaced to the human via HITL before the mapping phase proceeds.
The distinction between tiers is only how urgent the human's attention is and whether a
pre-selected default is offered.

The `DEPENDENCY_RESOLUTION` phase sits between discovery and mapping:

```
DISCOVERY → DEPENDENCY_RESOLUTION → SCHEMA_TRANSLATION → MAPPING → ...
```

Output artifact: `dependency_resolution.json`

---

## Tier Classification (revised)

| Tier | Who decides | Agent role | Human action |
|---|---|---|---|
| 1 — Stdlib swap | Nobody (automatic) | None — Rust static table | None required |
| 2 — Multiple viable options | **Human** | Analyses usage, lists options, sets a recommended default | Confirm default or override — fast path |
| 3 — Architectural redesign | **Human** | Analyses usage, lists options, explains consequences | Must actively choose — no default pre-selected |

Tier 2 and Tier 3 both become HITL items. The difference is:
- Tier 2: HITL item has `recommended_option` pre-filled; human can approve with one keystroke
- Tier 3: HITL item has no `recommended_option`; human must read the analysis and choose

The pipeline blocks on ALL unresolved Tier 2 and Tier 3 items before mapping starts.

---

## Core Types

| # | Task | Status |
|---|------|--------|
| 1 | Add `PythonDependencyRecord` to `crates/core/src/discovery.rs` — `package_name`, `import_aliases: Vec<String>`, `usage_sites: Vec<String>` (qualified function/class names that use it), `version: Option<String>` (from requirements.txt) | `pending` |
| 2 | Add `DependencyTier` enum — `AutoResolved`, `HumanConfirmed { recommended: bool }`, `HumanChosen` | `pending` |
| 3 | Add `ResolvedDependency` struct — `python_package`, `go_module`, `go_import_path`, `tier: DependencyTier`, `rationale: String`, `hitl_item_id: Option<String>` | `pending` |
| 4 | Add `DependencyAnalysis` struct — `python_package`, `category: DependencyCategory`, `usage_summary: String`, `options: Vec<GoPackageOption>`, `recommended_option: Option<String>`, `consequences: String`, `hitl_status: HitlStatus` | `pending` |
| 5 | Add `DependencyCategory` enum — `HttpClient`, `Orm`, `Auth`, `TaskQueue`, `Caching`, `Serialization`, `Validation`, `Migration`, `Cli`, `Testing`, `Observability`, `Unknown` | `pending` |
| 6 | Add `GoPackageOption` struct — `go_module`, `import_path`, `description`, `tradeoffs: String`, `closest_semantics: bool` | `pending` |
| 7 | Add `DependencyResolutionArtifact` — `auto_resolved: Vec<ResolvedDependency>`, `pending_human_review: Vec<DependencyAnalysis>`, `resolved: Vec<ResolvedDependency>` | `pending` |

---

## Discovery Extension

| # | Task | Status |
|---|------|--------|
| 8  | Parse `requirements.txt` / `pyproject.toml` in `phase_discovery` — extract package name + pinned version for every dependency | `pending` |
| 9  | Extend tree-sitter extractor to collect `import` and `from X import Y as Z` statements per file into a `PythonImportRecord` — `module`, `alias`, `items: Vec<String>`, `file_path`, `line` | `pending` |
| 10 | Build `PythonDependencyRecord` list by joining requirements with import records — correlate package name to actual import aliases used in source | `pending` |
| 11 | Write `python_dependencies.json` to disk in `phase_discovery` and include it in discovery manifest | `pending` |

---

## Static Classification Tables

| # | Task | Status |
|---|------|--------|
| 12 | Implement `STDLIB_REPLACEMENTS` static map in `crates/engine/src/dependency_resolver.rs` — Tier 1 mappings: `requests`→`net/http`, `json`→`encoding/json`, `re`→`regexp`, `datetime`→`time`, `os`→`os`, `pathlib`→`path/filepath`, `hashlib`→`crypto/*`, `base64`→`encoding/base64`, `urllib`→`net/url`, `threading`→`sync+goroutines`, `logging`→`log/slog` | `pending` |
| 13 | Implement `TIER3_PACKAGES` static set — packages that always require human choice with no default: `celery`, `dramatiq`, `rq`, `flask-login`, `flask-principal`, `flask-migrate`, `alembic`, `flask-admin`, `flask-mail`, `flask-socketio` | `pending` |
| 14 | Implement `TIER2_OPTIONS` static map — packages where agent recommends and human confirms: `sqlalchemy`→`[gorm, sqlx, ent, pgx]`, `marshmallow`→`[encoding/json+validator, go-playground/validator]`, `pydantic`→`[encoding/json+validator]`, `redis`→`[go-redis, rueidis]`, `jwt`→`[golang-jwt/jwt, lestrrat-go/jwx]`, `boto3`→`[aws-sdk-go-v2]` | `pending` |

---

## DependencyAnalysisAgent

Agent role: **analyse and recommend only — never decide.**

| # | Task | Status |
|---|------|--------|
| 15 | Implement `DependencyAnalysisAgent<R>` in `phase_agents.rs` — takes `python_dependencies_json` + `cross_reference_index_json`, returns `Vec<DependencyAnalysis>` (one per Tier 2/3 package) | `pending` |
| 16 | Agent prompt for Tier 2: provide import aliases + usage site names + call patterns (e.g. `session.query`, `session.add`, `session.commit`) — agent produces `usage_summary`, ranks `options` by fit, sets `recommended_option` to the best match with `rationale` | `pending` |
| 17 | Agent prompt for Tier 3: provide same usage context — agent produces `usage_summary`, lists `options` with `tradeoffs`, sets `consequences` explaining what an architectural redesign entails — does NOT set `recommended_option` | `pending` |
| 18 | Auto-populate Tier 1 entries from static table before calling the agent — agent only receives packages that are Tier 2 or Tier 3 | `pending` |
| 19 | Enqueue a HITL item for every `DependencyAnalysis` entry — Tier 2 items include the recommended option as the default choice; Tier 3 items have no default | `pending` |

---

## HITL Integration

| # | Task | Status |
|---|------|--------|
| 20 | HITL item payload for dependency decisions: `{ package, category, usage_summary, options: [{go_module, tradeoffs}], recommended_option, consequences }` — rendered in TUI as a selectable list | `pending` |
| 21 | Block `DEPENDENCY_RESOLUTION` phase from marking `Succeeded` until every HITL item (Tier 2 and Tier 3) is resolved | `pending` |
| 22 | When a HITL item is resolved, write the chosen `go_module` into `dependency_resolution.json` under `resolved[]` and remove the entry from `pending_human_review[]` | `pending` |
| 23 | TUI: render dependency HITL items as a selection list — highlight `recommended_option` in Tier 2; show all options equally for Tier 3; display `consequences` and `tradeoffs` in a side pane | `pending` |
| 24 | Add `verigate hitl list --pending-deps` filter to show only dependency decision items | `pending` |

---

## Pipeline Phase Wiring

| # | Task | Status |
|---|------|--------|
| 25 | Add `DependencyResolution` variant to `WorkflowPhase` enum in `crates/core/src/model.rs` (serializes as `"DEPENDENCY_RESOLUTION"`) | `pending` |
| 26 | Implement `phase_dependency_resolution` in CLI — runs tier classification, calls `DependencyAnalysisAgent` for Tier 2/3, enqueues HITL for all non-Tier-1 packages, writes initial `dependency_resolution.json`, blocks until all items resolved | `pending` |
| 27 | Add `WorkflowPhase::DependencyResolution` match arm in `cmd_run_real_impl` executor loop | `pending` |
| 28 | Update mapping phase task file template — agent reads `dependency_resolution.json` as required input; uses `resolved[].go_module` for every Python import it encounters | `pending` |

---

## Gates

| # | Task | Status |
|---|------|--------|
| 29 | Add `DependencyResolutionCompletenessGate` to `gates.rs` — fails if `pending_human_review` is non-empty (blocks mapping from starting with unresolved packages) | `pending` |
| 30 | Add `DependencyConsistencyGate` to `gates.rs` — verifies every package in `python_dependencies.json` has a corresponding entry in `resolved[]` (no silently dropped deps) | `pending` |

---

## Pipeline JSON & Examples

| # | Task | Status |
|---|------|--------|
| 31 | Insert `node.dependency_resolution` into `flask_pipeline.json` between `node.discovery` and `node.schema_translation` with gates: `gate.dependency_resolution.completeness`, `gate.dependency_resolution.consistency` | `pending` |
| 32 | Insert `node.dependency_resolution` into `flask_mongo_pipeline.json` (same position) | `pending` |
| 33 | Add agent config for `node.dependency_resolution` in both pipeline JSONs | `pending` |

---

## Docs

| # | Task | Status |
|---|------|--------|
| 34 | Write `docs/execution/dependency-resolution.md` — document the three tiers, the agent's analysis-only role, the HITL flow, the `dependency_resolution.json` schema, and the known hard cases table | `pending` |
| 35 | Update `docs/README.md` to reference `execution/dependency-resolution.md` | `pending` |

---

## Discovery Inventory Accuracy — Confidence Scoring

Static AST extraction for `side_effect_inventory` and `concurrency_inventory` is inherently
imprecise: a call through an aliased variable or an injected dependency looks the same as a
direct call at the syntax level. Rather than silently producing wrong records, each record
should carry a `confidence` field so downstream agents know how much to trust it.

Rule of thumb for assignment:
- `HIGH` — call target resolves directly to a known name (e.g. `db.session.commit()`, `asyncio.create_task(...)`)
- `MEDIUM` — call target is on a variable whose type can be inferred from local context but isn't imported directly
- `LOW` — call target is on a passed-in argument, `*args`/`**kwargs`, or a dynamic attribute access

| # | Task | Status |
|---|------|--------|
| 36 | Add `ConfidenceLevel` enum to `crates/core/src/discovery.rs` — variants `High`, `Medium`, `Low`; serialize as `"HIGH"` / `"MEDIUM"` / `"LOW"` | `pending` |
| 37 | Add `confidence: ConfidenceLevel` field to `SideEffectInventoryRecord` in `crates/core/src/discovery.rs` | `pending` |
| 38 | Add `confidence: ConfidenceLevel` field to `ConcurrencyInventoryRecord` in `crates/core/src/discovery.rs` | `pending` |
| 39 | In the tree-sitter extractor (`crates/engine/src/discovery.rs`), assign `HIGH` confidence when the call receiver is a module-level import name or a `self.x` field initialised in `__init__`; `MEDIUM` when the receiver is a local variable assigned in the same function scope; `LOW` for function parameters, `*args`, `**kwargs`, or attribute chains longer than two hops | `pending` |
| 40 | Downstream agents reading `side_effect_inventory` or `concurrency_inventory` should skip `LOW`-confidence records in automated decisions and surface them as unverified items for human review | `pending` |

---

## Known Hard Cases (document, don't solve yet)

These packages are always Tier 3. The agent explains the situation; the human decides whether to
find a Go equivalent or flag it as a manual post-migration task.

| Package | Problem | Agent output |
|---|---|---|
| `celery` | Full deployment topology change (broker, worker, beat scheduler) | Lists `asynq`, `machinery`, goroutine-based options; explains broker dependency |
| `flask-login` | Auth state coupled to Flask request context | Lists JWT middleware, session middleware options; explains context model difference |
| `alembic` / `flask-migrate` | Schema version history; migration scripts are SQL files | Flagged as manual task — no Go equivalent for existing migration history |
| `flask-admin` | Auto-generated admin UI with no Go equivalent | Flagged as manual task |
| `flask-socketio` | WebSocket protocol with different concurrency model | Lists `gorilla/websocket`, `nhooyr/websocket`; explains goroutine model |
| `wtforms` | Server-side form rendering — likely eliminated in a JSON API migration | Asks human to confirm whether the app is moving to JSON API (eliminating forms) or keeping server-side HTML |
