# Cross-Reference Index

The cross-reference index node in `verigate-engine` projects canonical discovery inventories into `cross_reference_index.json`.

Current inputs:

- `class_inventory.json`
- `function_inventory.json`
- `endpoint_inventory.json`

Current output behavior:

- emits one cross-reference record per discovered class, function, and endpoint
- records the entity id, entity kind, trace level, source-facing name, and concrete source span
- normalizes the final index so repeated builds from the same discovery inputs serialize identically

Why this matters:

- downstream registry and reporting steps need a stable `entity -> file:line` map
- Neo4j projection should not need to re-read Python files just to locate discovered entities
- reverse-trace and omission reporting become much easier when every entity already has a canonical source location

Validation rule:

- the builder rejects any entity with a missing or non-concrete source span instead of emitting partial location data
