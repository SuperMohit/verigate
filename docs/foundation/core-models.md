# Core Models

The shared model layer in `verigate-core` provides the base vocabulary for the system:

- node identifiers, artifact identifiers, edge identifiers, gate identifiers, and run identifiers
- workflow phases and node kinds
- artifact, edge, gate, node-execution, and run statuses
- workflow nodes, artifact references, workflow edges, gate definitions, and pipeline runs

What this layer is for:

- give all crates a common type system
- make graph, execution, and reporting code talk about the same domain objects
- support stable serialization and deserialization for persisted state

What this layer is not for:

- scheduling
- Neo4j query logic
- execution orchestration

Those behaviors live in higher layers.
