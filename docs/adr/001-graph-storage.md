# ADR-001: Neo4j for workflow graph and lineage storage

**Status:** Accepted  
**Decided:** initial implementation

## Context

VeriGate needs a store for:

- The workflow DAG (nodes, dependency edges, phase assignments)
- Lineage relationships between artifacts and the nodes that produced them
- The coverage registry and its forward/reverse trace links
- Discovered code entities projected from canonical artifacts

The engine must be able to load a full graph snapshot, validate it, plan execution order, and traverse lineage chains.

## Decision

Use Neo4j as the graph store.

## Reasons

1. **Native graph traversal.** Lineage chains, dominator paths, and reverse-trace queries are natural graph traversals.  A relational database would require self-joins or recursive CTEs that grow complex as query depth increases.  Neo4j expresses these as single Cypher path queries.

2. **Projection/query separation.** Canonical artifacts are the source of truth.  Neo4j is a projection layer only.  This means we can delete and rebuild the graph at any time without losing the underlying data, which reduces the cost of schema evolution.

3. **No ORM required.** The graph model maps directly to Neo4j nodes and relationships without an intermediary ORM layer.  The `GraphRepository` in `verigate-graph-store` owns all Cypher queries explicitly.

4. **Separation from run state.** Run-time state (node status, gate results, artifact materializations) does not belong in the graph store.  Keeping it in SQLite (see ADR-002) means Neo4j schema only evolves when the workflow model evolves, not when execution logic changes.

## Trade-offs accepted

- Neo4j requires a running process.  Local development uses a Docker container; tests that exercise the graph store are integration tests that need the container.
- Cypher is a proprietary query language.  If we ever need to replace Neo4j, the queries in `verigate-graph-store` are the migration surface.
- The community edition of Neo4j does not support multi-database deployments.  We use a single database with well-prefixed labels.

## Alternatives rejected

- **PostgreSQL with JSONB or recursive CTEs.** Viable but requires materializing traversal paths in application code or using poorly-indexed recursive queries.
- **An in-memory graph (petgraph).** Used for validation and planning within a single run, but not suitable as a durable store across runs.
- **DynamoDB / other NoSQL.** No native graph traversal; lineage queries would require secondary indexes and application-side joins.
