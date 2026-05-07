# Fuzzy nodes and LLM-as-judge

Deterministic gates handle structural checks — schema validation, set-based coverage, Merkle invalidation.  Some checks require judgment that cannot be reduced to a deterministic rule: "does this endpoint behave the same as the source?", "is this generated function semantically equivalent?".  Fuzzy nodes handle that category.

## Design goal

The core engine must build and run with probabilistic features entirely disabled.  Fuzzy nodes are an extension point, not a hard dependency.  The engine depends only on the `FuzzyJudge` trait; no LLM SDK is imported anywhere in the core or engine crates.

## The `FuzzyJudge` trait

`crates/engine/src/fuzzy.rs`

```rust
pub trait FuzzyJudge: Send + Sync {
    fn id(&self) -> &str;
    fn judge(&self, input: &JudgeInput) -> Result<JudgeOutput, FuzzyJudgeError>;
}
```

### `JudgeInput`

| Field | Type | Purpose |
|---|---|---|
| `label` | `String` | Human-readable description of what is being judged |
| `content` | `String` | The artifact or text being evaluated |
| `criteria` | `Vec<String>` | Optional rubric the judge should apply |
| `metadata` | `BTreeMap<String, String>` | Structured context (source path, entity kind, etc.) |

### `JudgeOutput`

| Field | Type | Purpose |
|---|---|---|
| `approved` | `bool` | Overall verdict |
| `criterion_results` | `Vec<JudgeCriterionResult>` | Per-criterion breakdown |
| `summary` | `String` | Human-readable explanation of the verdict |
| `confidence` | `f32` | [0.0, 1.0] — use 1.0 for deterministic implementations |

## Consensus nodes

When a single judge is not sufficient, a `ConsensusNode` runs a panel of judges and combines their verdicts using one of three strategies:

| Strategy | Rule |
|---|---|
| `Unanimous` | All judges must approve |
| `Majority` | More than half must approve |
| `Any` | At least one must approve |

Judges that return an error are skipped.  If all judges error, the consensus node propagates the first error.

```rust
let node = ConsensusNode::new(
    vec![Box::new(judge_a), Box::new(judge_b), Box::new(judge_c)],
    ConsensusStrategy::Majority,
);
let result = node.evaluate(&input)?;
assert!(result.approved);
```

## The LLM-as-judge stub

`crates/engine/src/llm_judge_stub.rs`

`LlmJudgeStub` is a configurable deterministic implementation of `FuzzyJudge`.  It is used in tests, sample pipelines, and any context where a real LLM call is not available or desired.

```rust
// Always approve — for happy-path tests.
let judge = LlmJudgeStub::approve("my-judge");

// Always reject — for failure-path tests.
let judge = LlmJudgeStub::reject("my-judge", "not equivalent");

// Always error — for error-handling tests.
let judge = LlmJudgeStub::error("my-judge", "simulated timeout");
```

Stub outputs are clearly marked in their `summary` field: `[stub:my-judge] approved — no real LLM was called`.  This makes stub runs distinguishable in run reports without extra metadata.

## Implementing a real provider

Implement `FuzzyJudge` on a struct that wraps whichever LLM SDK you choose:

```rust
struct OpenAiJudge { client: OpenAiClient, model: String }

impl FuzzyJudge for OpenAiJudge {
    fn id(&self) -> &str { "openai-judge" }
    fn judge(&self, input: &JudgeInput) -> Result<JudgeOutput, FuzzyJudgeError> {
        // Build a prompt from input.label, input.content, input.criteria.
        // Call the API.
        // Parse the response into JudgeOutput.
    }
}
```

No engine code changes are required.  Pass the `Box<dyn FuzzyJudge>` to the node or consensus panel at construction time.

## Relationship to the failure policy

A `FuzzyJudge` verdict (`approved: bool`) maps to a `GateExecutionResult` before entering the failure policy.  Approved → `GateStatus::Passed`; rejected → `GateStatus::Failed` with an appropriate severity.  The failure policy then determines the `ExecutionAction` as it does for any other gate.
