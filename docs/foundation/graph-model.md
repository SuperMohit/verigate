# Graph Model

The canonical graph model lives in `verigate-core::graph`.

Main types:

- `WorkflowGraphNode`: a workflow node plus its artifact and gate references
- `DependencyEdge`: execution dependency between two nodes
- `LineageEdge`: relationship between a node and an input or output artifact
- `GraphSnapshot`: the complete in-memory graph
- `PersistedGraphRecords`: the flat record form used by storage adapters

Why both snapshot and record forms exist:

- `GraphSnapshot` is the canonical in-memory view used by validation and planning
- `PersistedGraphRecords` is the projection shape used when storing and loading graphs

Validation rules:

- node, artifact, gate, and edge identifiers must be non-empty
- identifiers must be unique in their scope
- dependency edges must reference existing nodes
- lineage edges must reference existing nodes and artifacts
- node-local artifact and gate references must resolve
- dependency edges may not be self-loops

This matters because VeriGate treats canonical graph state as a source of truth. If invalid graph states are allowed to flow freely, every later layer has to defend against corruption separately.
