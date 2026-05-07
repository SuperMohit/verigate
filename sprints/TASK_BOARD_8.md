# VeriGate Task Board 8 — Pluggable Discovery Phase

## Context

The current discovery phase is a monolithic Python-AST-only pass. As VeriGate needs to understand
more of a project's reality — database schemas, service topology, message queues, API contracts —
the extractor list will grow. Hardwiring each new source into a single function is not sustainable.

The solution is a **plugin architecture**: each discovery source is an independent plugin that
declares what artifact kinds it produces and runs in isolation. The discovery runner collects all
plugin outputs, merges them into the manifest, and records which plugin produced each artifact.

```
DiscoveryRunner
  ├── PythonAstPlugin       → file, class, function, endpoint, error_path, concurrency, side_effect, security, database inventories
  ├── DatabaseSchemaPlugin  → database_inventory (authoritative, overrides AST-derived)
  ├── OpenApiPlugin         → endpoint_inventory (authoritative if spec exists)
  ├── DockerPlugin          → service_topology_inventory
  ├── MessageQueuePlugin    → message_queue_inventory
  └── GitHistoryPlugin      → churn_inventory
```

The manifest gains a `produced_by` field per artifact entry so downstream agents and debugging
tools can trace every artifact back to its source plugin.

---

## Core Trait & Types

| # | Task | Status |
|---|------|--------|
| 1 | Define `DiscoveryPlugin` trait in `crates/core/src/discovery.rs` — `fn artifact_kinds(&self) -> &[DiscoveryArtifactKind]` and `fn run(&self, ctx: &DiscoveryContext) -> Result<Vec<DiscoveryArtifactBundle>, DiscoveryPluginError>` | `pending` |
| 2 | Define `DiscoveryContext` struct — `root_dir: PathBuf`, `extractor_version: String`, `input_hash: String`, `config: DiscoveryConfig` (plugin-specific optional config, e.g. DB connection string) | `pending` |
| 3 | Define `DiscoveryArtifactBundle` — `kind: DiscoveryArtifactKind`, `produced_by: String`, `content: serde_json::Value` | `pending` |
| 4 | Define `DiscoveryPluginError` — variants `Io(std::io::Error)`, `Parse { plugin: String, detail: String }`, `Unavailable { plugin: String, reason: String }` (for optional plugins with no input to parse) | `pending` |
| 5 | Add `produced_by: String` field to `DiscoveryManifestRecord` in `crates/core/src/discovery.rs` | `pending` |
| 6 | Add new `DiscoveryArtifactKind` variants: `ServiceTopologyInventory`, `MessageQueueInventory`, `ChurnInventory` | `pending` |
| 7 | Define `DiscoveryConfig` struct — optional fields: `db_connection_string: Option<String>`, `openapi_spec_path: Option<PathBuf>`, `docker_compose_path: Option<PathBuf>` | `pending` |

---

## Discovery Runner

| # | Task | Status |
|---|------|--------|
| 8  | Implement `DiscoveryRunner` in `crates/engine/src/discovery.rs` — holds `Vec<Box<dyn DiscoveryPlugin>>`, runs each plugin, collects bundles, detects artifact kind conflicts (two plugins producing the same kind), writes all artifacts to disk | `pending` |
| 9  | Conflict resolution policy: if two plugins produce the same `DiscoveryArtifactKind`, the one with higher `priority: u8` wins; log the override at `WARN` level with both plugin names | `pending` |
| 10 | Runner builds and writes `discovery_manifest.json` after all plugins complete — one `DiscoveryManifestRecord` per artifact, with `produced_by` set to the winning plugin name | `pending` |
| 11 | Runner skips plugins that return `DiscoveryPluginError::Unavailable` — these are optional plugins (e.g. DB introspection when no connection string is provided); log at `INFO` level | `pending` |
| 12 | Runner fails fast on `DiscoveryPluginError::Io` or `DiscoveryPluginError::Parse` — these are hard errors, not optional skips | `pending` |

---

## Built-in Plugins

### PythonAstPlugin (existing logic, refactored)

| # | Task | Status |
|---|------|--------|
| 13 | Refactor existing `PythonFileEnumerator` + `PythonAstExtractor` into a `PythonAstPlugin` struct implementing `DiscoveryPlugin` | `pending` |
| 14 | `PythonAstPlugin::artifact_kinds` returns all currently produced kinds: `FileInventory`, `ClassInventory`, `FunctionInventory`, `EndpointInventory`, `ErrorPathInventory`, `ConcurrencyInventory`, `SideEffectInventory`, `SecurityInventory`, `DatabaseInventory`, `PythonDependencies` | `pending` |
| 15 | `PythonAstPlugin` priority: `100` (lowest — authoritative plugins override it) | `pending` |

### DatabaseSchemaPlugin

| # | Task | Status |
|---|------|--------|
| 16 | Implement `DatabaseSchemaPlugin` — returns `Unavailable` if `ctx.config.db_connection_string` is `None` | `pending` |
| 17 | When connection string is present: connect via `sqlx`, introspect `information_schema.columns`, `information_schema.table_constraints`, `information_schema.referential_constraints` — produce an authoritative `DatabaseInventoryArtifact` | `pending` |
| 18 | Capture indexes, unique constraints, check constraints, and triggers that ORM model analysis cannot see — extend `DatabaseModelRecord` with `indexes: Vec<String>`, `check_constraints: Vec<String>` | `pending` |
| 19 | `DatabaseSchemaPlugin` priority: `200` — overrides `PythonAstPlugin`'s `DatabaseInventory` when a live DB is available | `pending` |

### MigrationFilePlugin (offline DB schema, no live DB needed)

| # | Task | Status |
|---|------|--------|
| 20 | Implement `MigrationFilePlugin` — auto-detects Alembic (`alembic/versions/`) or Django (`*/migrations/`) migration directories in `root_dir` | `pending` |
| 21 | Parse Alembic migration files: extract `op.create_table`, `op.add_column`, `op.drop_column`, `op.create_index` calls via tree-sitter to build a schema state at HEAD | `pending` |
| 22 | Parse Django migration files: extract `CreateModel`, `AddField`, `RemoveField`, `AlterField` operations to build schema state at HEAD | `pending` |
| 23 | Produce `DatabaseInventoryArtifact` from migration-derived schema; `MigrationFilePlugin` priority: `150` — overrides AST ORM analysis, overridden by live DB introspection | `pending` |
| 24 | Return `Unavailable` if no migration directory is detected | `pending` |

### OpenApiPlugin

| # | Task | Status |
|---|------|--------|
| 25 | Implement `OpenApiPlugin` — reads `openapi_spec_path` from config; returns `Unavailable` if not set | `pending` |
| 26 | Parse OpenAPI 3.x YAML/JSON spec: extract paths, HTTP methods, operation IDs, request/response schemas — produce `EndpointInventoryArtifact` | `pending` |
| 27 | `OpenApiPlugin` priority: `200` — overrides `PythonAstPlugin`'s `EndpointInventory`; route decorator parsing is a fallback, not the authority | `pending` |

### DockerPlugin

| # | Task | Status |
|---|------|--------|
| 28 | Implement `DockerPlugin` — auto-detects `docker-compose.yml` / `docker-compose.yaml` in `root_dir`; returns `Unavailable` if absent | `pending` |
| 29 | Parse compose file: extract service names, images, environment variables, port mappings, named dependencies (`depends_on`) — produce `ServiceTopologyInventoryArtifact` | `pending` |
| 30 | Define `ServiceTopologyInventoryArtifact` in `crates/core/src/discovery.rs` — `services: Vec<ServiceRecord>` where `ServiceRecord` has `name`, `image`, `env_vars: Vec<String>`, `ports: Vec<String>`, `depends_on: Vec<String>` | `pending` |

### MessageQueuePlugin

| # | Task | Status |
|---|------|--------|
| 31 | Implement `MessageQueuePlugin` — detects Celery task definitions (`@app.task`, `@shared_task`) from the Python AST output (reads `function_inventory` + decorators); no separate config needed | `pending` |
| 32 | Produce `MessageQueueInventoryArtifact` — `tasks: Vec<TaskRecord>` with `task_name`, `function_id`, `queue_name: Option<String>`, `is_periodic: bool` | `pending` |
| 33 | Define `MessageQueueInventoryArtifact` in `crates/core/src/discovery.rs` | `pending` |

### GitHistoryPlugin

| # | Task | Status |
|---|------|--------|
| 34 | Implement `GitHistoryPlugin` — runs `git log --name-only` over the last 90 days in `root_dir`; returns `Unavailable` if not a git repo | `pending` |
| 35 | Compute per-file churn score (commit count touching that file in 90d window) — produce `ChurnInventoryArtifact` | `pending` |
| 36 | Define `ChurnInventoryArtifact` — `files: Vec<ChurnRecord>` where `ChurnRecord` has `file_path`, `commit_count: u32`, `last_changed: String` (ISO date) | `pending` |
| 37 | Downstream agents should treat high-churn files as higher-risk migration targets and surface them in HITL | `pending` |

---

## Pipeline Wiring

| # | Task | Status |
|---|------|--------|
| 38 | Replace direct `PythonFileEnumerator` + `PythonAstExtractor` calls in `phase_discovery` with `DiscoveryRunner::run(&plugins, &ctx)` | `pending` |
| 39 | Register built-in plugins in order: `PythonAstPlugin`, `MigrationFilePlugin`, `DatabaseSchemaPlugin`, `OpenApiPlugin`, `DockerPlugin`, `MessageQueuePlugin`, `GitHistoryPlugin` | `pending` |
| 40 | Read `DiscoveryConfig` from the pipeline JSON `node.discovery.config` block — pass through to `DiscoveryContext` | `pending` |
| 41 | Update `flask_pipeline.json` and `flask_mongo_pipeline.json` — add optional `config` block to `node.discovery` with commented-out `db_connection_string` and `openapi_spec_path` fields | `pending` |

---

## Gates

| # | Task | Status |
|---|------|--------|
| 42 | Add `DiscoveryManifestCompletenessGate` — verifies that at minimum `FileInventory`, `FunctionInventory`, `EndpointInventory`, and `DatabaseInventory` are present in the manifest before downstream phases start | `pending` |
| 43 | Add `DiscoveryPluginConflictGate` — fails if any artifact kind was produced by more than one plugin at the same priority level (ambiguous override) | `pending` |

---

## Docs

| # | Task | Status |
|---|------|--------|
| 44 | Write `docs/execution/discovery-plugins.md` — document the plugin trait, the runner conflict resolution policy, each built-in plugin's inputs/outputs/priority, and how to add a custom plugin | `pending` |
| 45 | Update `docs/README.md` to reference `execution/discovery-plugins.md` | `pending` |
