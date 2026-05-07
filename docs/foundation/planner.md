# Planner

The planner in `verigate-engine` turns a validated workflow graph into a deterministic execution order.

Main pieces:

- `DagPlanner::validate(&GraphSnapshot)`: rejects invalid dependency structure and cycles
- `DagPlanner::plan(&GraphSnapshot)`: returns a stable topological ordering
- `ExecutionPlan`: ordered list of node IDs ready for later execution logic

What the planner checks:

- the snapshot passes graph-level validation
- dependency edges form a DAG rather than a cycle
- the resulting order is stable, even when multiple nodes are runnable at the same time

Why stable ordering matters:

- repeated runs on the same graph should behave the same way
- tests should not depend on hash-map iteration order
- later execution, caching, and reporting layers need reproducible scheduling

## Python-to-Go Migration Example

Imagine a migration graph with these nodes:

- `node.discovery`
- `node.pattern_mapping`
- `node.dependency_mapping`
- `node.restructure`
- `node.module_transform_users`
- `node.module_transform_billing`
- `node.integration`
- `node.parity_gate`

And these dependencies:

- `discovery -> pattern_mapping`
- `discovery -> dependency_mapping`
- `pattern_mapping -> restructure`
- `dependency_mapping -> restructure`
- `restructure -> module_transform_users`
- `restructure -> module_transform_billing`
- `module_transform_users -> integration`
- `module_transform_billing -> integration`
- `integration -> parity_gate`

The planner does not execute those nodes. It answers a narrower question:

"Given this workflow graph, what order is legal and reproducible?"

A valid planned order could be:

1. `node.discovery`
2. `node.dependency_mapping`
3. `node.pattern_mapping`
4. `node.restructure`
5. `node.module_transform_billing`
6. `node.module_transform_users`
7. `node.integration`
8. `node.parity_gate`

That means:

- module transform cannot start before restructure finishes
- integration cannot start before required module transforms finish
- parity cannot start before integration finishes

If someone models a dependency like `integration -> restructure`, the planner rejects the graph as cyclic before execution starts.
