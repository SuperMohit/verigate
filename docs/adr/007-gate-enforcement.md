# ADR-007: Gate enforcement — ERROR gates halt the executor loop

**Status:** Accepted  
**Decided:** Milestone 8 (VG-045)

## Context

Prior to Milestone 8, gate results were evaluated and recorded in SQLite but the executor loop
did not act on them.  A `GateSeverity::Error` failure on the mapping phase would be stored, but
the restructure node would still be scheduled and executed with whatever (possibly empty or
malformed) input it found.  The pipeline would produce garbage Go files silently.

The failure policy (ADR-006) defines `HoldForReview` as the action for `FAILED/Error` gates,
and `FailRun` for `FAILED/Critical` gates.  Neither action was wired to the executor.

## Decision

Add gate-enforcement logic to the executor loop in `cmd_run_real` (`crates/cli/src/main.rs`):

1. After evaluating all gates for a completed node, inspect the `GateSeverity` of any failed
   gate.
2. If any gate with severity `Error` or `Critical` has failed, set a `gate_blocked` flag.
3. At the top of every subsequent loop iteration, if `gate_blocked` is true, record the node
   state as `Skipped` in SQLite and continue to the next node without executing it.
4. The overall run status is set to `Failed` when any node is `Skipped` due to gate blocking
   (in addition to the existing check for `Failed` nodes).

## Reasons

1. **Phase barriers must be enforced.** The six pipeline phases form a strict dependency chain.
   Restructure can only produce valid Go if Mapping produced a valid pattern map.  Allowing
   execution to continue past a broken barrier yields a confusing run record and wastes agent
   compute.

2. **Downstream nodes show `Skipped`, not `Failed`.** A node that was never executed should not
   be reported as having failed — it was blocked by an upstream decision.  `Skipped` is the
   correct status and is queryable via `verigate inspect`.

3. **The check is at the loop boundary, not inside phase logic.** This keeps phase functions
   pure: they either succeed or fail on their own merits.  The blocking decision lives in one
   place and is visible to anyone reading the executor.

## Schema of the blocking check

```rust
// At the top of each node iteration:
if gate_blocked {
    node_states.push(NodeRunState { status: NodeExecutionStatus::Skipped, .. });
    store.save_run_snapshot(&partial_snapshot)?;
    continue;
}

// After gate evaluation for the current node:
let blocking = gate_states_for_node.iter().any(|g| {
    g.status == GateStatus::Failed
        && (g.severity == GateSeverity::Error || g.severity == GateSeverity::Critical)
});
if blocking {
    gate_blocked = true;
}
```

## Trade-offs accepted

- The blocking flag is a single boolean.  It does not track *which* gate caused the block.
  That information is in SQLite (`gate_run_state`) and visible via `verigate inspect`.
- `HoldForReview` (route to HITL queue) is not yet wired to the executor in this milestone.
  `FAILED/Error` gates block downstream nodes but do not enqueue a HITL item automatically.
  This is deferred to a future milestone when the live executor is integrated with the HITL
  queue.

## Alternatives rejected

- **Fail the entire run immediately on any ERROR gate.** Too aggressive for multi-phase
  pipelines where some later phases might still be independent.  `Skipped` is more
  informative than `Cancelled`.
- **Let each phase function check prior gate state before running.** Spreads the enforcement
  logic into every phase function and makes it easy to forget.  A single gate at the loop
  boundary is DRY and auditable.
