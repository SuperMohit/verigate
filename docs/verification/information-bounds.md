# Information-Bound Checks

The information-bound checker in `verigate-engine` flags output entities that exceed deterministic novelty and expansion expectations for a node type.

Current inputs:

- input entity set
- output entity set
- known transform rules that legitimately derive new entities
- calibrated node type

Current checks:

- `NOVEL_ENTITY` when an output entity is not present in the input set and is not justified by a known transform rule
- `SUSPICIOUS_EXPANSION` when the output-to-input ratio exceeds the calibrated bound for the node type

Current calibrated node types:

- AST extraction
- pattern mapping
- struct generation
- function translation
- concurrency redesign
- integration assembly

Current behavior:

- passes when outputs stay within the calibrated bound and introduce no novel entities
- warns when expansion exceeds the calibrated bound but all entities are still justified
- fails when novel entities appear, with severity scaled by node type

Why this matters:

- novelty is the deterministic proxy for hallucination risk in transformation steps
- expansion bounds help catch suspicious output growth even when every entity is technically explainable
- downstream gate execution can use the emitted evidence directly instead of re-deriving novelty calculations
