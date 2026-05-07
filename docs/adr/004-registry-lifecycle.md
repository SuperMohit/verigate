# ADR-004: Coverage registry lifecycle and trace-level enforcement

**Status:** Accepted  
**Decided:** initial implementation

## Context

VeriGate's primary correctness claim is that no entity in the source codebase can be silently dropped or hallucinated during a transformation pipeline.  This requires a formal model for what "covered" means and a way to prove that every entity transitions through that model correctly.

## Decision

Maintain a **coverage registry** where every extracted entity has a phase, a status, and an explicit trace-level assignment.  Status transitions are governed by a deterministic rules engine; backward transitions are rejected; omissions must be justified by an `EXCLUDED` record.

## Registry lifecycle

```
PENDING → MAPPED → STRUCTURED → IMPLEMENTED → WIRED → VERIFIED
                                                      ↘ EXCLUDED (at any stage, with justification)
```

Each state corresponds to a workflow phase:

| Status | Phase | Meaning |
|---|---|---|
| PENDING | Discovery | Entity extracted from source; not yet mapped to target |
| MAPPED | Pattern/Dependency mapping | Entity has a known target location |
| STRUCTURED | Restructure | Skeleton or interface for this entity exists |
| IMPLEMENTED | Module transform | Implementation complete |
| WIRED | Integration assembly | Wired into the running system |
| VERIFIED | Parity gate | All verification gates passed for this entity |
| EXCLUDED | Any | Entity explicitly excluded with a recorded justification |

## Six trace levels

Each entity is assigned a trace level based on its kind:

| Level | Kind | Elevated scrutiny |
|---|---|---|
| 1 | Module | No |
| 2 | Type (class) | No |
| 3 | Function | No |
| 4 | Endpoint | Yes |
| 5 | Branch | Yes |
| 6 | Side effect | Yes |

Levels 4–6 are **elevated-scrutiny** levels.  An entity at level 4–6 that remains unresolved (not VERIFIED or EXCLUDED) at the parity gate triggers a HITL escalation rather than a soft warning.

## Reasons

1. **Silent drops are the primary failure mode.** A migration pipeline that extracts 500 functions and transforms 480 of them has failed even if all 480 are correct.  The registry makes this detectable.

2. **Hallucinations need a symmetric check.** The forward coverage check (source → target) catches drops.  The reverse coverage check (target → source) catches invented entities.  Both are required.

3. **EXCLUDED is a first-class status.** Requiring explicit justification for every omission means there is no invisible "we decided not to translate this" path.  The justification is part of the audit trail.

4. **Trace levels encode verification cost.** Endpoints and side effects have external contracts and runtime behavior that are hard to verify statically.  Elevated scrutiny ensures they receive proportionally more gate coverage and human review.

## Trade-offs accepted

- The registry must be kept synchronized with the canonical artifacts.  A mismatch between the registry count and the artifact count is a first-class error.
- The EXCLUDED justification model is currently string-based.  A future version should use a structured reason type.
- Branch-level (level 5) tracking is declared in the model but not yet populated by the AST extractor.  Branches are currently covered implicitly by function-level gates.

## Alternatives rejected

- **Track coverage as a percentage.** A percentage says nothing about which entities were dropped.  The registry provides entity-level granularity.
- **Let each phase define its own coverage model.** Produces inconsistent semantics and makes cross-phase lineage queries impossible.
- **Treat EXCLUDED as equivalent to VERIFIED.** Exclusions are not verified; they are deliberately bypassed.  Conflating the two would allow unchecked omissions.
