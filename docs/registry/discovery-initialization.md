# Discovery Registry Initialization

The discovery registry initialization step projects canonical discovery artifacts into the coverage registry at `DISCOVERY/PENDING`.

Current inputs:

- `file_inventory.json`
- `cross_reference_index.json`

Current behavior:

- emits `registry_seed.json` with one seed row per discovered module, type, function, and endpoint
- derives module-level registry entities from the enumerated Python files
- carries source names, trace levels, entity kinds, and canonical source locations into the seed
- initializes a `CoverageRegistrySnapshot` where every seeded entity starts at `phase = DISCOVERY` and `status = PENDING`

Why this matters:

- every discovered entity becomes visible to the lifecycle engine immediately
- later mapping and transform phases can transition tracked rows instead of recreating registry state
- omissions become measurable because the registry count is anchored to discovery outputs instead of inferred later

Validation rule:

- the seed builder rejects missing canonical paths or empty source names instead of emitting incomplete registry rows
