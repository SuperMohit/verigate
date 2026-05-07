# Sample Pipeline

`examples/sample_pipeline.json` is a minimal end-to-end `GraphSnapshot` that exercises every major system property without requiring a real codebase or a running Neo4j instance.

## What it covers

| Property | Where it appears |
|---|---|
| All 6 workflow phases | One node per phase in strict dependency order |
| Merkle hash chain | Each node's hash is derived from its parents' and output artifacts' hashes |
| Registry seed | `artifact.registry_seed` emitted from discovery, representing PENDING entities |
| Restructure barrier | Two ERROR gates on `node.restructure` that must pass before module transform |
| Reverse-trace failure | `gate.parity.reverse_trace` is WARNING status, surfaced in `unresolved_omissions` |
| Artifact manifest | 7 canonical artifacts with stable SHA-256 content hashes |

## Node chain

```
node.discovery  →  node.mapping  →  node.restructure  →  node.module_transform  →  node.integration  →  node.parity
   DISCOVERY         MAPPING          RESTRUCTURE           MODULE_TRANSFORM          INTEGRATION         PARITY_GATE
```

## Restructure barrier

`node.restructure` has two ERROR-severity gates:

- `gate.restructure.compile` — skeleton compile success
- `gate.restructure.interface` — interface resolution

Both are `PASSED` in the sample. In a real pipeline, `node.module_transform` must not start until both pass. The severity=ERROR / status=PASSED combination shows what a clean barrier looks like; changing either gate to `FAILED` produces a run report where module transform proceeds but the barrier violation is recorded.

## Reverse-trace gate

`gate.parity.reverse_trace` has `severity: WARNING` and `status: WARNING`. This gate represents the six-level reverse-trace completeness check (module → type → function → endpoint → branch → side effect). The WARNING status means the check ran but found omissions that have not been resolved or excluded. It appears in `unresolved_omissions` in the JSON report.

## Running the sample

```sh
# Plan
verigate plan examples/sample_pipeline.json

# Execute and persist
verigate run examples/sample_pipeline.json --run-id sample-001

# Human-readable inspection
verigate inspect sample-001

# Machine-readable report
verigate report sample-001 --pretty
```

The `unresolved_omissions` array in the report will contain `gate.parity.reverse_trace` with status `WARNING`, demonstrating that a pipeline can complete (all nodes SUCCEEDED) while still surfacing open verification issues that require resolution or explicit exclusion.
