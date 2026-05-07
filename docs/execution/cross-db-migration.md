# Cross-Database Migration

VeriGate supports migrating applications that change their database technology as part of the
rewrite (e.g. PostgreSQL/SQLAlchemy → MongoDB/mongo-driver).  The feature adds one new pipeline
phase, three new gate types, a cross-DB parity mode, and a `target_config` field on
`PipelineConfig`.

---

## Overview

A standard in-kind migration (same database, different language) can skip the `SCHEMA_TRANSLATION`
phase.  A cross-DB migration must include it: the ORM schema must be re-expressed as a document
design before any code can be mapped.

```
DISCOVERY → SCHEMA_TRANSLATION → MAPPING → RESTRUCTURE → MODULE_TRANSFORM → INTEGRATION → PARITY_GATE
```

---

## PipelineConfig: target_config

Add a `target_config` object to any pipeline JSON to enable cross-DB behaviour:

```json
{
  "target_config": {
    "source_db": "postgresql",
    "target_db": "mongodb",
    "source_orm": "sqlalchemy"
  }
}
```

When `target_config` is absent (or `null`), the pipeline performs an in-kind migration and the
`schema_translation` node should be omitted from the DAG.

---

## Phase: SCHEMA_TRANSLATION

**Input:** `database_inventory.json` (produced by the `DISCOVERY` phase)  
**Output:** `schema_migration_spec.json`  
**Agent:** `SchemaTranslationAgent`

The `SchemaTranslationAgent` sends the database inventory and target config to Claude and receives a
`SchemaMigrationSpec`:

```rust
pub struct SchemaMigrationSpec {
    pub source_db: String,    // "postgresql"
    pub target_db: String,    // "mongodb"
    pub models: Vec<ModelMigrationEntry>,
}

pub struct ModelMigrationEntry {
    pub source_model: String,          // fully-qualified Python class
    pub target_collection: String,     // MongoDB collection name
    pub field_mappings: Vec<FieldMapping>,
}

pub struct FieldMapping {
    pub source_field: String,
    pub target_field: String,
    pub fk_strategy: Option<String>,  // "embed" | "reference" | null
}
```

### FK strategy rules

| Relationship type | Recommended strategy |
|---|---|
| One-to-many owned by parent | `"embed"` — inline as array |
| Shared reference / many-to-many | `"reference"` — store ObjectId |
| No FK | `null` |

---

## Gate: SchemaTranslationCompletenessGate

Registered as `gate.schema_translation.completeness`.

**Payload JSON** (merged at runtime):

```json
{
  "source_models": ["app.models.User", "app.models.Post"],
  "source_db": "postgresql",
  "target_db": "mongodb",
  "models": [ ... ]
}
```

**Checks:**
1. Every name in `source_models` has a matching `source_model` entry in `models`.
2. Every field whose `source_field` ends with `_id` has a non-null `fk_strategy`.

Fails with `GateSeverity::Error` if either check is violated.

---

## Gate: PatternMapCoverageGate (Task 12)

Registered as `gate.mapping.pattern_map_coverage`.

Verifies that every entity name in `discovery_entities` has a key in the `pattern_map` object.
Prevents silent gaps where a discovered route or model has no mapping decision.

**Payload JSON:**
```json
{
  "discovery_entities": ["routes.get_users", "models.User"],
  "pattern_map": {
    "routes.get_users": { "go_target": "GetUsers" },
    "models.User": { "go_target": "UserDoc" }
  }
}
```

---

## Gate: GoTargetUniquenessGate (Task 13)

Registered as `gate.mapping.go_target_uniqueness`.

Verifies that no two Python entities share the same `go_target`.  Duplicate Go identifiers would
produce compile errors in the generated code.

**Payload JSON:**
```json
{
  "pattern_map": {
    "routes.get_users": { "go_target": "GetUsers" },
    "routes.list_users": { "go_target": "ListUsers" }
  }
}
```

---

## Gate: RouteCountGate (Task 16)

Registered as `gate.integration.route_count`.

Compares the HTTP route count from discovery against the count registered in the generated Go
source.  A mismatch indicates a route was silently dropped during migration.

**Payload JSON:**
```json
{ "python_route_count": 5, "go_route_count": 5 }
```

Returns `GateExecutionError::InvalidContext` if either field is missing.

---

## Cross-DB Parity Mode

When `target_db != source_db`, create the `ParityGate` with `ParityMode::CrossDb`:

```rust
let mode = ParityMode::from_dbs(
    target_config.as_ref().map(|t| t.source_db.as_str()),
    target_config.as_ref().map(|t| t.target_db.as_str()),
);
let gate = ParityGate::with_mode(runner, config, mode);
```

In `CrossDb` mode the gate injects an equivalence note into the Claude prompt:

```
[cross-db migration: postgresql → mongodb.
 Compare HTTP/API behaviour only.
 Storage-layer differences (document structure, query syntax)
 are expected and must NOT be reported as violations.]
```

This prevents Claude from flagging expected divergences (BSON vs SQL syntax, JOIN vs embedded
reads) as parity failures.

### ParityMode API

```rust
pub enum ParityMode {
    SameDb,
    CrossDb { source_db: String, target_db: String },
}

impl ParityMode {
    pub fn from_dbs(source_db: Option<&str>, target_db: Option<&str>) -> Self { ... }
}
```

---

## Example pipeline

`examples/flask_mongo_pipeline.json` demonstrates a complete PostgreSQL → MongoDB pipeline
with all cross-DB gates wired:

- `target_config` set to `{ "source_db": "postgresql", "target_db": "mongodb", "source_orm": "sqlalchemy" }`
- `node.schema_translation` between discovery and mapping
- `gate.schema_translation.completeness` on the schema translation node
- `gate.mapping.pattern_map_coverage` and `gate.mapping.go_target_uniqueness` on the mapping node
- `gate.integration.route_count` on the integration node
- Cross-DB-aware prompt on `node.parity`

---

## Hard verification gates (Tasks 9–11, 14–15)

Independent of the cross-DB path, the engine also supports structured Go verification:

| Function | What it runs | Return type |
|---|---|---|
| `collect_go_test_output(dir)` | `go build ./...` then `go test ./...` | `(GoVerificationResult, GoVerificationResult)` |
| `run_go_vet(dir)` | `go vet ./...` | `GoVerificationResult` |
| `find_unimplemented_panics(dir)` | grep for `panic("not implemented")` | `Vec<String>` |
| `collect_python_test_output(dir)` | `pytest` | `PythonTestResult` |

`GoVerificationResult` captures `command`, `exit_code`, `stdout`, `stderr`, and `success`.
`ParityGate::run` hard-fails (without calling Claude) when `build_result.success == false`.
