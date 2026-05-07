# Parity Test Harness

`crates/engine/src/parity.rs` provides two complementary harnesses for differential and replay-style verification checks.  They are published from `verigate-engine` and can be used in any test that needs to assert determinism or catch regressions.

## Why this exists

The deterministic core of VeriGate is only meaningful if "deterministic" is verifiable.  Inline unit tests check individual behaviors, but two classes of failure are harder to catch that way:

- **Non-determinism** — the same computation run twice on identical input produces different output (common with unordered collections, hash map iteration, floating point, timestamps).
- **Silent regression** — a change to an extractor, gate, or hash function changes output in a way the unit tests do not cover.

The parity harness makes both classes first-class test primitives.

## DifferentialHarness

Runs two labeled computations and compares their JSON-serialised outputs.

```rust
let report = DifferentialHarness::compare(
    "run-a", || extract(&input),
    "run-b", || extract(&input),
).unwrap();
assert!(report.is_parity(), "{}", report.summary().unwrap());
```

Or more compactly:

```rust
DifferentialHarness::assert_parity(
    "run-a", || extract(&input),
    "run-b", || extract(&input),
);
```

`assert_parity` panics with a line-level diff if the two outputs differ.

### When to use it

- Asserting that an extractor or hasher is deterministic over multiple calls.
- Comparing two versions of a function (e.g. before and after a refactor) when both should produce the same canonical artifact.
- Smoke-testing that a graph snapshot serializes identically across runs.

### Report

`DifferentialReport` contains:

- `left_label` / `right_label` — the human-readable run names.
- `violations` — each `DifferentialViolation` records a `path` (e.g. `line:42`) and both values.
- `is_parity()` — `true` when `violations` is empty.
- `summary()` — `None` when parity holds; otherwise a newline-separated list of violations.

## ReplayHarness

Captures a computation's output into a `ReplaySnapshot`, then later re-runs the computation and asserts the result matches.

```rust
// Record the golden output.
let snapshot = ReplayHarness::capture("extraction-v1", || extract(&input)).unwrap();

// Later, or after a code change, replay and verify.
ReplayHarness::assert_replay(&snapshot, || extract(&input));
```

`ReplaySnapshot` is `Serialize`, so it can be persisted to disk for golden-file comparisons across commits.

### When to use it

- Locking in the output of a discovery extraction so a future change cannot silently alter canonical artifact contents.
- Regression-testing a gate's evidence output against a known-good run.
- Verifying that re-ingesting the same artifact into Neo4j produces an identical graph projection.

### Snapshot fields

| Field | Description |
|---|---|
| `label` | Human-readable name for the snapshot |
| `type_name` | Fully-qualified Rust type of the captured value |
| `payload` | Pretty-printed JSON of the value at capture time |

`restore::<T>()` deserialises `payload` back into the original type.

## Built-in integration tests

The module ships three integration-level tests that use the harnesses against real engine components:

| Test | What it checks |
|---|---|
| `merkle_hash_is_deterministic_via_differential_harness` | `NodeHashInput::compute` produces the same hash string on two calls with identical input |
| `discovery_extraction_is_deterministic_via_differential_harness` | `PythonAstExtractor::extract` produces identical function inventories on two runs against the same source file |
| `replay_harness_matches_when_computation_is_identical` | `ReplayHarness` correctly identifies a matching replay |

## Comparison mechanism

Both harnesses use line-level JSON diffing rather than structural comparison.  This means:

- Field ordering differences in the serialised JSON will be flagged as violations even if the value is semantically equal.
- Canonical artifacts from `verigate-core` all use `#[serde(rename_all = ...)]` and derive deterministic ordering, so this is not a problem in practice.
- The line-level approach gives a direct diff that is easy to read in test output.
