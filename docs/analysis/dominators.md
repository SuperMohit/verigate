# Dominator Analysis

The dominator analysis in `verigate-engine` computes which nodes dominate others in the workflow DAG.

Main outputs:

- root nodes
- dominator sets per node
- immediate dominator per node

What domination means:

- node `D` dominates node `N` when every path from a graph root to `N` passes through `D`

Why this matters:

- dominator nodes are high-leverage points in the workflow
- a bad decision at a dominator can corrupt all downstream work it dominates
- later verification-tier assignment can use this to spend more scrutiny where it matters

Python-to-Go migration example:

- if `discovery` feeds both `pattern_mapping` and `dependency_mapping`
- and both of those feed `integration`
- then `discovery` dominates `integration`

That means an incorrect discovery result can poison everything downstream, which is exactly why dominator analysis matters in a verification-first system.
