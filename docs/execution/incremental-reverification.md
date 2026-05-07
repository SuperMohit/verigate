# Incremental Re-verification

The incremental planner in `verigate-engine` decides which nodes must run again by comparing the current workflow snapshot against a prior run snapshot.

Current inputs:

- validated workflow DAG
- current node versions and output artifact hashes
- prior run node statuses and stored node hashes

Current behavior:

- compute a deterministic Merkle-style hash for every node in topological order
- mark a node dirty if it is new, previously failed or incomplete, missing a stored hash, or its current hash differs from the prior run
- mark every downstream dependent of a dirty node dirty even if its own local artifact hash did not change
- reuse only nodes whose prior run succeeded and whose recomputed hash is identical

Why this matters:

- only the transitive closure of changed or failed work is re-run
- unaffected subgraphs can be reused without mutating the canonical workflow graph
- invalidation remains deterministic because it is derived from graph structure, node version, and artifact content
