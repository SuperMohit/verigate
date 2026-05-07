# Dependency Resolution Phase

Dependency resolution maps every declared Python package found in the source
project to a Go equivalent and surfaces non-trivial mapping decisions to a human
reviewer.

```
DISCOVERY → dependency classification / HITL decisions → SCHEMA_TRANSLATION → MAPPING → ...
```

Current implementation status:

- Core artifact and decision types exist in `crates/core/src/discovery.rs`.
- `PythonDependencyExtractor` emits `python_dependencies.json` from
  `requirements.txt`, `pyproject.toml`, and import scans.
- `crates/engine/src/dependency_resolver.rs` classifies dependencies into three
  tiers and resolves human decisions into final Go mappings.
- `DependencyAnalysisAgent` can ask Claude to analyze Tier 2/3 packages, but it
  does not make final decisions.
- `ReviewReason::DependencyDecision` exists for HITL routing.
- A dedicated `WorkflowPhase::DependencyResolution`, dependency gates, and
  dependency-specific CLI filters are not wired yet.

Output artifacts:

- `python_dependencies.json` from discovery
- `dependency_resolution.json` from the dependency resolution layer

## Design principle

**Agents do not make dependency decisions.**  An agent's role in this phase is to:

1. Analyse how each package is actually used in the source (import aliases, call sites, patterns)
2. Enumerate viable Go equivalents with tradeoffs
3. Produce a recommendation with reasoning

All non-trivial decisions are surfaced to the human via HITL before the mapping phase proceeds.

## Tier Classification

| Tier | Who decides | Agent role | Human action |
|---|---|---|---|
| 1 — Stdlib swap | Nobody (automatic) | None — Rust static table | None required |
| 2 — Multiple viable options | **Human** | Analyses usage, lists options, sets a recommended default | Confirm default or override — fast path |
| 3 — Architectural redesign | **Human** | Analyses usage, lists options, explains consequences | Must actively choose — no default pre-selected |

Tier 2 and Tier 3 are intended to become HITL items.  The difference:

- **Tier 2**: HITL item has `recommended_option` pre-filled; human can approve with one keystroke.
- **Tier 3**: HITL item has no `recommended_option`; human must read the analysis and choose.

Mapping should not start until every Tier 2 and Tier 3 item is resolved. The
blocking gate is documented below as intended behavior; current code has the
data model and resolver primitives but not the full executor wiring.

## Static Classification Tables

All three tables live in `crates/engine/src/dependency_resolver.rs`.

### `STDLIB_REPLACEMENTS` (Tier 1)

Direct stdlib swaps with no human input required.  Selected entries:

| Python package | Go module | Rationale |
|---|---|---|
| `requests` | `net/http` | Standard HTTP client |
| `json` | `encoding/json` | Standard JSON encoder/decoder |
| `re` | `regexp` | Standard regex |
| `datetime` | `time` | Standard time types |
| `hashlib` | `crypto/*` | Standard crypto primitives |
| `threading` | `sync` + goroutines | Concurrency model swap |
| `logging` | `log/slog` | Structured logging |

### `TIER3_PACKAGES`

Packages that always require human choice with no default.  Include: `celery`, `dramatiq`, `rq`, `flask-login`, `flask-principal`, `flask-migrate`, `alembic`, `flask-admin`, `flask-mail`, `flask-socketio`, `wtforms`.

### `TIER2_OPTIONS`

Packages where the agent recommends and the human confirms.  Include: `sqlalchemy` (→ gorm / sqlx / ent / pgx), `marshmallow`, `pydantic`, `redis` (→ go-redis / rueidis), `jwt`, `boto3`.

## Artifact: `dependency_resolution.json`

```json
{
  "auto_resolved": [
    {
      "python_package": "requests",
      "go_module":      "net/http",
      "go_import_path": "net/http",
      "tier":           { "kind": "AUTO_RESOLVED" },
      "rationale":      "Standard HTTP client",
      "hitl_item_id":   null
    }
  ],
  "pending_human_review": [
    {
      "python_package":     "sqlalchemy",
      "category":           "Orm",
      "usage_summary":      "Uses session.query(), session.add(), session.commit() across 14 files",
      "options": [
        {
          "go_module":         "gorm.io/gorm",
          "import_path":       "gorm.io/gorm",
          "description":       "ActiveRecord-style ORM",
          "tradeoffs":         "Closest API to SQLAlchemy session model; heavier runtime",
          "closest_semantics": true
        }
      ],
      "recommended_option": "gorm.io/gorm",
      "consequences":       "",
      "hitl_status":        "PENDING"
    }
  ],
  "resolved": []
}
```

`auto_resolved` entries are written immediately by `classify_dependencies`.
`pending_human_review` entries become `resolved` entries when a reviewer choice
is applied with `resolve_dependency`.

## Discovery Seed: `python_dependencies.json`

The dependency extractor produces `python_dependencies.json` alongside the other
discovery artifacts. It contains:

- Declared packages from `requirements.txt` and basic `pyproject.toml` scans
- Optional version specifiers from requirement strings
- Per-package import aliases found in source files
- Imported item names from `from X import Y` statements

The dependency resolution phase reads this file as its primary input.

Important extraction constraints:

- Package names are normalized to lowercase with hyphens converted to underscores.
- Relative imports are ignored.
- The current scanner is line-oriented for imports; it does not yet use
  tree-sitter to recover every multi-line import or qualified call expression.
- `usage_sites` currently records imported item names rather than full call-site
  chains such as `session.query`.

## `DependencyAnalysisAgent`

For every Tier 2 and Tier 3 package the agent receives:

- Import aliases and usage site names
- Cross-reference index JSON for source-location context
- The list of pending package names

The agent produces a `DependencyAnalysis` for each package:

- `usage_summary` — prose description of how the package is used
- `options` — ranked list of Go equivalents with tradeoffs
- `recommended_option` — the best match with rationale (Tier 2 only; `null` for Tier 3)
- `consequences` — what an architectural redesign entails (Tier 3 only)

The agent does **not** record a final decision — it only analyses and recommends.

## HITL Flow

For each Tier 2 and Tier 3 package, executor wiring should enqueue a
`ReviewReason::DependencyDecision` item:

```
verigate hitl list --run-id <id>
verigate hitl resolve <item-id> approve --rationale "gorm fits our ORM patterns"
```

The generic HITL CLI supports list and resolve operations. It does not yet have
a dependency-only filter or an argument for selecting a `go_module`. That choice
is represented by `resolve_dependency(analysis, go_module, hitl_item_id,
recommended_accepted)` in the engine API.

Intended executor behavior: the dependency layer should not mark itself
complete until every dependency HITL item is resolved.

## Intended Gates

### `gate.dependency_resolution.completeness`

- **Node**: `node.dependency_resolution`
- **Severity**: ERROR (blocks pipeline)
- **Logic**: Reads `dependency_resolution.json`. Fails if
  `pending_human_review` is non-empty.

### `gate.dependency_resolution.consistency`

- **Node**: `node.dependency_resolution`
- **Severity**: ERROR (blocks pipeline)
- **Logic**: Cross-checks `python_dependencies.json` against
  `dependency_resolution.json`. Fails if any declared package has no entry in
  `auto_resolved[]` or `resolved[]`.

These gates are design targets. The current staged implementation adds the
artifact model, classifier, analysis agent, and HITL reason; gate registration
and executor integration still need to land.

## Known Hard Cases

These packages are always Tier 3.  The agent explains the situation; the human decides whether to find a Go equivalent or flag it as a manual post-migration task.

| Package | Problem | Agent output |
|---|---|---|
| `celery` | Full deployment topology change (broker, worker, beat scheduler) | Lists `asynq`, `machinery`, goroutine-based options; explains broker dependency |
| `flask-login` | Auth state coupled to Flask request context | Lists JWT middleware, session middleware options; explains context model difference |
| `alembic` / `flask-migrate` | Schema version history; migration scripts are SQL files | Flagged as manual task — no Go equivalent for existing migration history |
| `flask-admin` | Auto-generated admin UI with no Go equivalent | Flagged as manual task |
| `flask-socketio` | WebSocket protocol with different concurrency model | Lists `gorilla/websocket`, `nhooyr/websocket`; explains goroutine model |
| `wtforms` | Server-side form rendering — likely eliminated in a JSON API migration | Asks human to confirm whether the app is moving to JSON API (eliminating forms) or keeping server-side HTML |
