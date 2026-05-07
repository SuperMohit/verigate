# HITL review checkpoints

Human-in-the-loop (HITL) review is a first-class execution concept in VeriGate, not a fallback for unhandled failures.  The review queue lives in `crates/engine/src/hitl.rs`.

## What triggers a review item

Five distinct reasons can route work to the HITL queue:

| Reason | When it fires |
|---|---|
| `GateFailure` | A gate result maps to `HoldForReview` via the failure policy |
| `DominatorDecision` | A dominator node requires explicit human sign-off before downstream execution |
| `UnresolvedTraceViolation` | An entity is unresolved at a trace level ≥ 4 (Endpoint / Branch / SideEffect) at the parity gate |
| `DangerousOmissionCategory` | A discovered entity carries an elevated omission label (`BackgroundJob`, `ErrorHandler`, `Middleware`, `SideEffect`) that has not been cleared by a passing gate |
| `ExclusionRequest` | A proposed entity exclusion needs human justification before it is recorded in the registry |
| `DependencyDecision` | A Tier 2 or Tier 3 Python dependency needs a Go module choice before mapping can safely proceed |

## Review decisions

A reviewer resolves each pending item with one of four decisions:

| Decision | Meaning |
|---|---|
| `Approved` | Accept the current state; execution may proceed |
| `Rejected` | Reject; the run stops |
| `Retry` | Re-queue the node for another execution attempt |
| `Exclude { justification }` | Explicitly exclude the entity with a recorded justification |

Every decision is stored alongside an optional free-form rationale string.  Rationale is not validated — its presence in the record is what matters for auditability.

Dependency decisions carry a boxed `DependencyAnalysis` payload. Tier 2 items
may include a `recommended_option` that a reviewer can confirm; Tier 3 items
have no default and require an explicit architectural choice.

## Queue semantics

- Items are appended with `enqueue(reason) -> ReviewItemId`.
- IDs are sequential (`review-000001`, `review-000002`, …).
- Once resolved, an item cannot be re-resolved.
- The queue retains all items (pending and resolved) so the full audit trail is preserved across the lifetime of a run.
- `pending()` and `resolved()` return slices filtered by status; `get(id)` looks up a specific item.

## Relationship to the failure policy

The failure policy (`determine_action`) produces an `ExecutionAction`.  When that action is `HoldForReview`, the caller is responsible for creating a `GateFailure` review item.  The queue does not observe gate results directly — it is a passive store that the execution layer writes to and reads from.

## Example

```rust
let mut queue = HitlReviewQueue::new();

// The failure policy routed a gate result to HoldForReview.
let id = queue.enqueue(ReviewReason::GateFailure {
    gate_id: GateId("gate-completeness".into()),
    node_id: NodeId("node-transform".into()),
    determined_action: ExecutionAction::HoldForReview,
});

// A human reviewer approves the item via the CLI or a UI.
queue.resolve(&id, ReviewDecision::Approved, Some("false positive — decorator is @property".into())).unwrap();

assert_eq!(queue.pending().len(), 0);
assert_eq!(queue.resolved().len(), 1);
```

## Trade-offs

The queue is in-memory.  Persistence across process restarts is not implemented; a future version should serialize the queue to SQLite alongside the rest of the run state.  The current design prioritizes correctness of the model over durability.
