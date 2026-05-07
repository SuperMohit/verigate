# Workspace

The repository is split into four crates:

- `verigate-core`: shared domain primitives and canonical graph types
- `verigate-engine`: in-memory validation, planning, and later execution logic
- `verigate-graph-store`: Neo4j-oriented persistence boundary for workflow graphs
- `verigate-cli`: command-line entrypoint

Why this split:

- `core` holds data models that must be shared across the system
- `engine` depends on `core` but does not own persistence
- `graph-store` depends on `core` but does not own planning logic
- `cli` wires user-facing commands to the lower layers

This keeps the deterministic engine separate from the graph persistence layer, which matches the architecture in [TASK_BOARD.md](../../sprints/TASK_BOARD.md).
