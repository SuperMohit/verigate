# Discovery Artifacts

The discovery schema layer in `verigate-core` defines the canonical artifacts emitted before Neo4j ingestion or UI reporting.

Current artifact types:

- `file_inventory.json`
- `class_inventory.json`
- `function_inventory.json`
- `endpoint_inventory.json`
- `dependency_inventory.json`
- `python_dependencies.json`
- `error_path_inventory.json`
- `concurrency_inventory.json`
- `side_effect_inventory.json`
- `cross_reference_index.json`
- `registry_seed.json`
- `discovery_manifest.json`

Shared contract across all discovery artifacts:

- every artifact carries `schema_version`, `extractor_version`, and `input_hash`
- artifacts are typed Rust structs instead of ad hoc JSON blobs
- inventories expose `normalized()` helpers so repeated extraction can serialize in a stable order
- manifest records name the canonical artifact file and its content hash so later projection and hashing layers can treat discovery output as the source of truth

`python_dependencies.json` is the discovery-side seed for dependency
resolution. It records declared Python packages from `requirements.txt` and
basic `pyproject.toml` scans, optional version specifiers, import aliases, and
imported item names. The dependency-resolution layer uses this artifact to split
packages into auto-resolved stdlib swaps, human-confirmed choices, and
architectural redesign decisions.

Why this matters:

- discovery output becomes replayable without re-reading source files
- Merkle invalidation can key off canonical artifact content instead of query results
- later discovery nodes can build on a stable contract instead of inventing their own JSON shapes

Current scope:

- schema contracts and normalization behavior
- filesystem walking and Python AST extraction for source-derived inventories
- dependency declaration/import extraction for `python_dependencies.json`
