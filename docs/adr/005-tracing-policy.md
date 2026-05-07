# ADR-005: Reverse-trace policy and omission-prone category labeling

**Status:** Accepted  
**Decided:** initial implementation

## Context

Forward coverage (source entity → target entity) is necessary but not sufficient.  A transformation pipeline can also *invent* entities — classes, functions, or endpoints that have no counterpart in the source.  Both errors need detection.  Additionally, certain categories of entity are structurally more likely to be silently omitted because they are not directly invoked in the main call path.

## Decision

1. Implement both forward and reverse trace checks as first-class gates.
2. Label omission-prone entity categories during discovery so downstream gates and HITL policies can apply elevated scrutiny to them without re-deriving the classification.
3. Treat elevated-scrutiny levels (4–6) as mandatory human review paths when unresolved at the parity gate.

## Omission-prone categories

| Category | Detection signal | Why prone to omission |
|---|---|---|
| `BackgroundJob` | `@celery.task`, `@shared_task`, `@background`, `@job` decorators | Not in the synchronous call graph; easy to overlook in structural analysis |
| `ErrorHandler` | Any function that contains a `raise`, `except`, or `assert` | Error paths are rarely exercised in happy-path testing; often skipped in migrations |
| `Middleware` | `@middleware`, `@app.middleware` decorators and `BaseHTTPMiddleware` subclasses | Wired implicitly; not visible as a named call in route handlers |
| `ImplicitBehavior` | Any decorated function (broader signal than `Middleware`/`BackgroundJob`) | Decorators often represent framework-specific lifecycle hooks |
| `SideEffect` | Functions referenced in `side_effect_inventory.json` | Network calls, queue publishes, and file writes may not appear in the structural AST of the function that triggers them |

Categories are additive: a Celery task that also raises exceptions will be labeled `BackgroundJob`, `ErrorHandler`, and `ImplicitBehavior`.

## Reverse-trace check design

A reverse-trace check for a given level compares:

- **Expected set:** all entities of that kind in the source registry at status ≥ MAPPED.
- **Actual set:** all entities of that kind present in the target artifact.

Any entity in the actual set that is *not* in the expected set is a hallucination.  Any entity in the expected set that is *not* in the actual set is an omission.

Both are reported as violations with a severity that scales with trace level:

| Level | Omission severity | Hallucination severity |
|---|---|---|
| 1–3 | WARNING | WARNING |
| 4–6 | ERROR | ERROR |

## Reasons

1. **Hallucinations are as dangerous as omissions.** An invented background job or middleware can have security implications, performance implications, or simply fail at runtime.  The symmetric check is not optional.

2. **Category labels belong in the registry.** Downstream phases should not need to re-parse the source to know that a given function is a background job.  The label is computed once during discovery and carried forward.

3. **Elevated-scrutiny levels force human review.** Automatic gate evaluation is good at structural checks.  Semantic correctness of endpoints and side effects requires human judgment.  Routing level 4–6 failures to a HITL queue is a deliberate design choice, not a fallback.

## Trade-offs accepted

- Category labeling is heuristic.  A function named `process_background_work` that is not decorated will not be labeled `BackgroundJob`.  The classification covers common framework patterns, not arbitrary naming conventions.
- The reverse-trace check is set-based.  It does not verify behavioral equivalence, only structural presence.  Behavioral parity is the responsibility of the parity gate and the HITL review process.
- `ImplicitBehavior` is a broad label (any decorated function).  This will produce false positives for simple decorators like `@property` or `@staticmethod`.  Narrowing the heuristic is deferred; the cost of a false positive is an extra review item, not a missed omission.

## Alternatives rejected

- **Only check forward coverage.** Catches drops but not inventions.
- **Compute omission categories on demand in each gate.** Makes the classification opaque, harder to audit, and inconsistent across gates.
- **Treat all levels uniformly.** Level 4–6 entities have externally visible contracts.  A missing endpoint silently breaks API clients; a missing side effect silently breaks data consistency.  Uniform treatment would under-weight these risks.
