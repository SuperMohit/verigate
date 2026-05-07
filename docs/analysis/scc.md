# SCC Detection

The SCC analysis in `verigate-engine` computes strongly connected components over workflow dependency edges.

Main outputs:

- all SCCs in deterministic order
- cyclic SCCs filtered from the full component list
- self-loop detection for single-node feedback components

What an SCC means:

- nodes are in the same strongly connected component when each node is reachable from every other node in that component
- a component is treated as a feedback loop when it contains more than one node or a single node with a self-loop

Why this matters:

- feedback loops can amplify bad intermediate results instead of containing them
- SCC detection identifies where a supposedly forward-only workflow has become cyclic
- later verification-tier and HITL policy can force stronger barriers around cyclic regions

Implementation notes:

- the engine uses Tarjan's algorithm
- output ordering is normalized so repeated runs produce the same component ordering for the same graph
- SCC validation is scoped to dependency edges so self-loops can still be reported as feedback findings instead of being rejected before analysis

Example:

- if `mapping -> integration -> validation -> mapping`
- those three nodes form one non-trivial SCC
- that SCC should be reported as a feedback loop and treated as elevated-risk analysis input

Refactoring example in VeriGate:

- the intended workflow is mostly forward-only:
  `discovery -> mapping -> restructure -> module_transform -> integration -> parity_gate`
- a dangerous case is `mapping -> restructure -> integration -> mapping`
- that means a later integration step is feeding decisions back into the earlier mapping step instead of failing through an explicit gate or review checkpoint
- SCC detection marks that region as a feedback loop so planning, tier assignment, and future HITL policy can treat it as elevated risk rather than a normal DAG segment
