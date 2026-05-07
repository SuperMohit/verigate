# VeriGate Task Board 3 — Missing Features

## Repository Layer Discovery

| # | Task | Status |
|---|------|--------|
| 1 | Add `DatabaseInventory` to core types — ORM model, query site, transaction boundary records | `pending` |
| 2 | Extend Tree-sitter extractor to detect ORM models, `db.session.*` calls, raw SQL, transaction boundaries | `pending` |
| 3 | Write `database_inventory.json` to disk in `phase_discovery` and include it in discovery manifest | `pending` |

## Cross-DB Migration Support

| # | Task | Status |
|---|------|--------|
| 4 | Add `TargetConfig` to `PipelineConfig` — `source_db`, `target_db`, `source_orm` fields | `pending` |
| 5 | Add `SchemaTranslation` to `WorkflowPhase` enum in core model | `pending` |
| 6 | Implement `phase_schema_translation` — Claude reads `database_inventory.json` + `target_config`, produces `schema_migration_spec.json` | `pending` |
| 7 | Add `gate.schema_translation.completeness` — every model has a target collection, every FK has an embed/reference decision | `pending` |
| 8 | Insert `schema_translation` node into DAG between discovery and mapping in `flask_pipeline.json` | `pending` |

## Hard Verification Gates

| # | Task | Status |
|---|------|--------|
| 9  | Actually run `go build ./...` in Rust after restructure, module_transform, and integration phases | `pending` |
| 10 | Run `go vet ./...` in Rust after module_transform phase | `pending` |
| 11 | Grep for remaining `panic("not implemented")` across `go_src/` after module_transform | `pending` |
| 12 | Verify every entity in discovery appears in `pattern_map.json` (full set comparison, not count > 0) | `pending` |
| 13 | Check no two Python entities map to the same `go_target` in `pattern_map.json` | `pending` |
| 14 | Run `python -m pytest` in Rust and capture real exit code for parity gate | `pending` |
| 15 | Run `go test ./...` in Rust and capture real exit code for parity gate | `pending` |
| 16 | Cross-check HTTP route count from discovery against routes registered in Go source | `pending` |

## Parity, Examples, Docs

| # | Task | Status |
|---|------|--------|
| 17 | Update parity gate to use spec-defined equivalence when `target_db != source_db` instead of raw output equality | `pending` |
| 18 | Create `flask_mongo_pipeline.json` — example pipeline for SQL → MongoDB migration | `pending` |
| 19 | Update README to document `schema_translation` phase and cross-DB migration support | `pending` |
