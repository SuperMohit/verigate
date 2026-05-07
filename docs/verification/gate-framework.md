# Gate Framework

The gate framework in `verigate-engine` provides the common execution layer for deterministic verification gates.

Main pieces:

- `DeterministicGate`: trait implemented by specific gates
- `GateContext`: typed execution input
- `GateExecutionResult`: pass, warning, or failure result
- `GateEvidence`: structured evidence attached to a result
- `GateRunner`: registry and dispatcher for pluggable gates

Why this exists:

- verification logic needs a common execution contract
- different gates should report results in one consistent shape
- later schema, contract, completeness, and restructure gates can all plug into the same runner

Generic gates now implemented:

- schema validation gates for required payload fields
- precondition gates for required input markers
- postcondition gates for required output markers
- invariant gates for required and forbidden markers
- explicit restructure gate for the Phase 3 to Phase 4 barrier

Result model:

- `PASSED` for success
- `WARNING` for non-blocking issues
- `FAILED` for blocking violations

Each result carries:

- severity
- structured evidence
- optional artifact linkage through evidence entries

Python-to-Go migration example:

- a discovery artifact can be passed to a schema gate
- the gate runner invokes the gate for that node/artifact pair
- the gate returns `PASSED`, `WARNING`, or `FAILED`
- downstream execution can then decide whether the migration pipeline continues, pauses, or stops

Example:

- a restructure step can use a precondition gate to require `skeleton_compile=true`
- the same step can use a postcondition gate to require `interfaces_resolved=true`
- a parity step can use an invariant gate to reject payloads containing unresolved omissions

Restructure barrier:

- the dedicated restructure gate requires both `skeleton_compile_success=true` and `interfaces_resolved=true`
- if either check fails, the gate returns `FAILED`
- module transform should not start until that gate passes
