# ADR-006: Failure handling and gate result disposition

**Status:** Accepted  
**Decided:** initial implementation

## Context

Gates produce three outcomes: PASSED, WARNING, FAILED.  The engine must decide what to do with each outcome: stop the run, continue with a note, require human review, or allow retry.  This decision must be deterministic and auditable.

## Decision

Map gate outcomes to execution actions through a **failure policy** keyed on (severity, status, trace_level, omission_category).  The mapping is deterministic: the same gate result always produces the same action.  Human review is a first-class action, not a fallback for unhandled cases.

## Action vocabulary

| Action | Meaning |
|---|---|
| `Continue` | Proceed; record the result but do not block downstream nodes |
| `ContinueWithWarning` | Proceed; record the result and surface it in the run report |
| `RetryNode` | Re-queue the node for execution (up to the configured retry limit) |
| `HoldForReview` | Block downstream nodes; route to the HITL review queue |
| `FailRun` | Stop the run immediately; mark all pending nodes as Cancelled |

## Policy rules

Rules are evaluated in order; the first match wins.

| Condition | Action |
|---|---|
| `status = PASSED` | `Continue` |
| `status = WARNING, severity = Info` | `ContinueWithWarning` |
| `status = WARNING, severity = Warning` | `ContinueWithWarning` |
| `status = WARNING, severity ∈ {Error, Critical}` | `HoldForReview` |
| `status = FAILED, severity = Info` | `ContinueWithWarning` |
| `status = FAILED, severity = Warning, omission_category ∉ elevated` | `RetryNode` |
| `status = FAILED, severity = Warning, omission_category ∈ elevated` | `HoldForReview` |
| `status = FAILED, severity = Error` | `HoldForReview` |
| `status = FAILED, severity = Critical` | `FailRun` |
| `status = FAILED, trace_level ∈ {4,5,6}` | `HoldForReview` (overrides `RetryNode`) |

"Elevated omission category" means the entity is labeled `BackgroundJob`, `ErrorHandler`, `Middleware`, or `SideEffect` (see ADR-005).

## Reasons

1. **Every gate result must map to exactly one action.** Ambiguous dispositions (e.g. "FAILED might be okay") produce pipelines that cannot be reasoned about.

2. **Human review is not exceptional.** For elevated-scrutiny entities, `HoldForReview` is the expected path on first failure, not a sign that something went wrong with the engine.

3. **Retry is bounded.** `RetryNode` is appropriate for transient failures (network timeouts, flaky test environments).  Without a retry limit it becomes an infinite loop.  The retry limit is configurable; the default is 3.

4. **Critical failures stop the run immediately.** A Critical gate failure indicates a state where continuing would produce meaningless results (e.g. the skeleton failed to compile at the restructure barrier).  Stopping early preserves the clarity of the run record.

## Trade-offs accepted

- The policy table is static.  There is no per-node or per-pipeline policy override yet.  Adding that capability requires a policy DSL and is deferred.
- `RetryNode` does not distinguish between transient and permanent failures.  A gate that always fails will exhaust its retry budget and then route to `HoldForReview`.  This is acceptable: after `n` retries, human review is appropriate.
- `FailRun` cancels all pending nodes.  It does not attempt to complete already-running nodes gracefully.  This is a simplification; graceful cancellation is deferred.

## Alternatives rejected

- **Always fail-fast on any FAILED gate.** Too aggressive; WARNING-level failures on non-critical paths should not stop the pipeline.
- **Always continue and collect all failures.** Loses the ability to enforce phase barriers.  A phase 3 failure that is not enforced allows phase 4 to start on a broken foundation.
- **Let the gate implementation decide the action.** Mixing policy into gate logic makes policy invisible and inconsistent.  Separating them means the policy can be audited and changed independently.
