# ADR-003: Canonical deterministic artifacts as the source of truth

**Status:** Accepted  
**Decided:** initial implementation

## Context

The discovery phase reads source files, extracts entities, and must feed downstream phases (registry seeding, Neo4j projection, gate evaluation, report generation).  There are several ways to pass this information forward:

- Query Neo4j directly in each downstream step.
- Pass in-memory structs through a shared execution context.
- Write normalized JSON files to disk and read them as needed.

## Decision

Each discovery step emits a **canonical artifact**: a normalized, deterministic, versioned JSON file on disk.  Downstream steps consume artifacts, not live queries or in-memory state.

## Reasons

1. **Reproducibility.** Given the same source files and extractor version, the canonical artifacts must be byte-for-byte identical.  This is testable: run the extractor twice and diff the output.  In-memory structs or live queries cannot provide this guarantee without special-casing.

2. **Merkle hashing.** The invalidation model is based on content hashes of artifacts, not on timestamps or database query results.  An artifact is a file with a stable hash; a live query has no natural hash.

3. **Neo4j re-ingestion.** The graph store is a projection layer.  If the Neo4j database is wiped, it must be fully rebuildable from canonical artifacts alone without re-reading source files.  This requires artifacts to be complete and self-contained.

4. **Auditability.** A canonical artifact can be inspected with any JSON tool.  The full extraction result for a codebase is visible on disk without a running database or custom tooling.

5. **Schema versioning.** Each artifact carries `schema_version`, `extractor_version`, and `input_hash` metadata.  These fields make it possible to detect stale artifacts and reject incompatible versions at ingestion time.

## Artifact set (discovery phase)

| File | Content |
|---|---|
| `file_inventory.json` | All Python files with paths, hashes, and entrypoint flags |
| `class_inventory.json` | Class definitions with base types, method IDs, and decorators |
| `function_inventory.json` | Function definitions with async flag and decorator names |
| `endpoint_inventory.json` | HTTP endpoints derived from route decorators |
| `dependency_inventory.json` | Import relationships between modules |
| `error_path_inventory.json` | Raise, except, and assert sites |
| `concurrency_inventory.json` | Async functions, await sites, task/thread/process spawns |
| `side_effect_inventory.json` | Network calls, database writes, file writes, queue publishes, metrics |
| `cross_reference_index.json` | Entity-to-source-location index for every extracted entity |
| `registry_seed.json` | Initial coverage registry entries in PENDING state |
| `discovery_manifest.json` | Hashes of all other artifacts; used as the Merkle input for the discovery node |

## Trade-offs accepted

- Artifacts are written to disk, which adds I/O that in-memory pipelines avoid.  For the codebases VeriGate targets this is negligible; the bottleneck is AST parsing, not serialization.
- The normalized JSON schema must be versioned carefully.  A field rename requires a schema version bump and migration logic in downstream consumers.
- Artifact files are not compressed.  Large codebases may produce large JSON files.  Compression can be added later if needed.

## Alternatives rejected

- **Streaming results through function calls.** Cannot hash intermediate state, cannot replay without re-running extraction.
- **Writing to Neo4j directly during extraction.** Makes extraction dependent on Neo4j availability; makes it impossible to run extraction in isolation; and loses the ability to diff two extraction runs.
- **Using SQLite as the canonical store.** SQL tables are harder to diff, harder to version, and harder to hash than JSON files.
