# Registry Schema

The coverage registry schema lives in `verigate-core::registry`.

What it models:

- registry entities
- registry phases
- registry statuses
- six reverse-trace levels
- source-to-target mappings
- explicit exclusions
- omission-prone categories

Lifecycle states currently represented:

- `PENDING`
- `MAPPED`
- `STRUCTURED`
- `IMPLEMENTED`
- `WIRED`
- `VERIFIED`
- `EXCLUDED`

Why this schema exists:

- every discovered entity needs a tracked lifecycle record
- omissions must be visible instead of implicit
- exclusions must be explicit and justifiable
- later lifecycle logic can build on a stable shared type system

Lifecycle rules now implemented:

- forward-only progression through `PENDING -> MAPPED -> STRUCTURED -> IMPLEMENTED -> WIRED -> VERIFIED`
- no backward transitions
- phase and status must align
- exclusion requires both a justification and an approval record
- excluded entities do not re-enter the normal lifecycle

Traceability rules now implemented:

- explicit forward and reverse trace links between registry entities
- explicit transition records for phase/status movement
- verified entities must have both forward and reverse trace coverage
- unresolved non-excluded entities are surfaced as violations
- trace links and transition records may not reference unknown entities

Python-to-Go migration example:

- `users.py` can exist in the registry as a module-level entity at `MODULE`
- `create_user` can exist as an endpoint-level entity at `ENDPOINT`
- a mapping can connect the Python entity to a Go package or handler
- if an entity is intentionally not carried forward, it should appear as `EXCLUDED` with a justification instead of silently disappearing
- if a verified entity lacks a forward or reverse trace link, registry validation fails instead of letting the omission remain silent
