# Discovery Projection

The discovery projection path in `verigate-graph-store` ingests canonical discovery artifacts into Neo4j-oriented projection statements without re-reading source files.

Current inputs:

- `file_inventory.json`
- `class_inventory.json`
- `function_inventory.json`
- `endpoint_inventory.json`
- `cross_reference_index.json`
- `registry_seed.json`

Current behavior:

- stores a `DiscoveryProjection` bundle directly from canonical artifacts
- emits Neo4j-style statements for source files, discovered types, discovered functions, discovered endpoints, source locations, and registry seed entities
- keeps discovery projection separate from the workflow `GraphSnapshot` path so artifact ingestion does not distort the DAG model

Why this matters:

- canonical discovery artifacts remain the source of truth
- Neo4j stays a projection/query layer for both workflow structure and discovered code entities
- the projection can be reproduced from artifacts alone, which is required for deterministic replay and auditability
