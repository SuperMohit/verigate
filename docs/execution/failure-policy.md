# Failure policy and gate result disposition

The failure policy is the deterministic mapping from a gate result to an execution action.  It lives in `crates/engine/src/failure_policy.rs` and is the single place in the engine that decides what happens after a gate runs.

## Why it exists

Without a policy layer, each gate implementation would need to decide whether a failure should stop the run, trigger a retry, or route to human review.  That mixes policy into logic, makes the policy invisible, and produces inconsistencies across gates.  The failure policy separates the two: gates produce evidence and a verdict; the policy converts the verdict to an action.

## Action vocabulary

| Action | Meaning |
|---|---|
| `Continue` | Proceed; record the result but do not block downstream nodes |
| `ContinueWithWarning` | Proceed; surface the result in the run report |
| `RetryNode` | Re-queue the node for execution (up to the retry limit) |
| `HoldForReview` | Block downstream nodes; route to the HITL review queue |
| `FailRun` | Stop the run; mark all pending nodes as Cancelled |

## Policy rules

Rules are evaluated in priority order; the first match wins.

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

"Elevated omission category" means `BackgroundJob`, `ErrorHandler`, `Middleware`, or `SideEffect`.  `ImplicitBehavior` and `Configuration` are not elevated.

## Key design choices

**Critical failures stop the run immediately.**  A `Critical` gate result indicates the pipeline is in a state where continuing would produce meaningless results — for example, the restructure barrier failing to compile.  Stopping early keeps the run record clean.

**Retry is bounded.**  `RetryNode` is for transient failures (e.g. flaky test environments).  After exhausting the retry budget (default: 3), the node routes to `HoldForReview`.

**Human review is not exceptional.**  For elevated-scrutiny entities and elevated trace levels, `HoldForReview` is the expected path on first failure.  It is a first-class action, not a fallback.

## API

```rust
pub fn determine_action(
    result: &GateExecutionResult,
    trace_level: Option<TraceLevel>,
    omission_categories: &[OmissionCategory],
) -> ExecutionAction

pub fn apply_trace_level_override(
    base_action: ExecutionAction,
    trace_level: Option<TraceLevel>,
) -> ExecutionAction
```

`determine_action` is the primary entry point.  It already incorporates the trace-level override.  `apply_trace_level_override` is a convenience helper for call sites that have computed a base action separately.

## Full decision rationale

See `docs/adr/006-failure-handling.md`.
