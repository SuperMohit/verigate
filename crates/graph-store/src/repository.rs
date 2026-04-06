use std::collections::BTreeMap;

use verigate_core::{
    ClassInventoryArtifact, CrossReferenceIndexArtifact, EndpointInventoryArtifact,
    FileInventoryArtifact, FunctionInventoryArtifact, GraphSnapshot, GraphValidationError,
    PersistedGraphRecords, RegistrySeedArtifact,
};

/// Repository error for graph persistence operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphStoreError {
    Validation(GraphValidationError),
    Backend(String),
    NotFound(String),
}

impl std::fmt::Display for GraphStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation(error) => write!(f, "graph validation failed: {}", error),
            Self::Backend(error) => write!(f, "graph backend error: {}", error),
            Self::NotFound(key) => write!(f, "graph snapshot not found: {}", key),
        }
    }
}

impl std::error::Error for GraphStoreError {}

impl From<GraphValidationError> for GraphStoreError {
    fn from(value: GraphValidationError) -> Self {
        Self::Validation(value)
    }
}

/// Flat Cypher statement description emitted by the Neo4j repository adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CypherStatement {
    pub query: String,
    pub params_json: String,
}

/// Canonical discovery artifacts projected into Neo4j as code-entity views.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryProjection {
    pub file_inventory: FileInventoryArtifact,
    pub class_inventory: ClassInventoryArtifact,
    pub function_inventory: FunctionInventoryArtifact,
    pub endpoint_inventory: EndpointInventoryArtifact,
    pub cross_reference_index: CrossReferenceIndexArtifact,
    pub registry_seed: RegistrySeedArtifact,
}

/// Backend contract used by the Neo4j repository.
pub trait Neo4jGraphStore {
    fn write_graph(
        &mut self,
        graph_key: &str,
        records: PersistedGraphRecords,
        statements: Vec<CypherStatement>,
    ) -> Result<(), GraphStoreError>;

    fn read_graph(&self, graph_key: &str) -> Result<PersistedGraphRecords, GraphStoreError>;

    fn write_discovery_projection(
        &mut self,
        projection_key: &str,
        projection: DiscoveryProjection,
        statements: Vec<CypherStatement>,
    ) -> Result<(), GraphStoreError>;

    fn read_discovery_projection(
        &self,
        projection_key: &str,
    ) -> Result<DiscoveryProjection, GraphStoreError>;
}

/// Neo4j-oriented repository that validates and projects graph snapshots.
pub struct Neo4jGraphRepository<S> {
    store: S,
}

impl<S> Neo4jGraphRepository<S>
where
    S: Neo4jGraphStore,
{
    pub fn new(store: S) -> Self {
        Self { store }
    }

    pub fn save_snapshot(
        &mut self,
        graph_key: &str,
        snapshot: &GraphSnapshot,
    ) -> Result<(), GraphStoreError> {
        snapshot.validate()?;

        let records: PersistedGraphRecords = snapshot.clone().into();
        let statements = cypher_statements_for(graph_key, &records)?;

        self.store.write_graph(graph_key, records, statements)
    }

    pub fn load_snapshot(&self, graph_key: &str) -> Result<GraphSnapshot, GraphStoreError> {
        let records = self.store.read_graph(graph_key)?;
        let snapshot: GraphSnapshot = records.into();
        snapshot.validate()?;
        Ok(snapshot)
    }

    pub fn project_discovery_artifacts(
        &mut self,
        projection_key: &str,
        projection: &DiscoveryProjection,
    ) -> Result<(), GraphStoreError> {
        let statements = cypher_statements_for_discovery_projection(projection_key, projection)?;
        self.store
            .write_discovery_projection(projection_key, projection.clone(), statements)
    }

    pub fn load_discovery_projection(
        &self,
        projection_key: &str,
    ) -> Result<DiscoveryProjection, GraphStoreError> {
        self.store.read_discovery_projection(projection_key)
    }

    pub fn into_store(self) -> S {
        self.store
    }
}

/// In-memory test backend that captures the last Neo4j projection statements.
#[derive(Debug, Default)]
pub struct InMemoryNeo4jStore {
    graphs: BTreeMap<String, PersistedGraphRecords>,
    statements: BTreeMap<String, Vec<CypherStatement>>,
    discovery_projections: BTreeMap<String, DiscoveryProjection>,
}

impl InMemoryNeo4jStore {
    pub fn statements_for(&self, graph_key: &str) -> Option<&[CypherStatement]> {
        self.statements.get(graph_key).map(Vec::as_slice)
    }
}

impl Neo4jGraphStore for InMemoryNeo4jStore {
    fn write_graph(
        &mut self,
        graph_key: &str,
        records: PersistedGraphRecords,
        statements: Vec<CypherStatement>,
    ) -> Result<(), GraphStoreError> {
        self.graphs.insert(graph_key.to_owned(), records);
        self.statements.insert(graph_key.to_owned(), statements);
        Ok(())
    }

    fn read_graph(&self, graph_key: &str) -> Result<PersistedGraphRecords, GraphStoreError> {
        self.graphs
            .get(graph_key)
            .cloned()
            .ok_or_else(|| GraphStoreError::NotFound(graph_key.to_owned()))
    }

    fn write_discovery_projection(
        &mut self,
        projection_key: &str,
        projection: DiscoveryProjection,
        statements: Vec<CypherStatement>,
    ) -> Result<(), GraphStoreError> {
        self.discovery_projections
            .insert(projection_key.to_owned(), projection);
        self.statements
            .insert(projection_key.to_owned(), statements);
        Ok(())
    }

    fn read_discovery_projection(
        &self,
        projection_key: &str,
    ) -> Result<DiscoveryProjection, GraphStoreError> {
        self.discovery_projections
            .get(projection_key)
            .cloned()
            .ok_or_else(|| GraphStoreError::NotFound(projection_key.to_owned()))
    }
}

fn cypher_statements_for(
    graph_key: &str,
    records: &PersistedGraphRecords,
) -> Result<Vec<CypherStatement>, GraphStoreError> {
    Ok(vec![
        CypherStatement {
            query: "MERGE (g:WorkflowGraph {graph_key: $graph_key}) SET g.node_count = $node_count, g.artifact_count = $artifact_count, g.gate_count = $gate_count".into(),
            params_json: format!(
                "{{\"graph_key\":\"{}\",\"node_count\":{},\"artifact_count\":{},\"gate_count\":{}}}",
                graph_key,
                records.node_records.len(),
                records.artifact_records.len(),
                records.gate_records.len()
            ),
        },
        CypherStatement {
            query: "UNWIND $nodes AS node MERGE (n:WorkflowNode {id: node.id}) SET n += node".into(),
            params_json: serde_json::to_string(&records.node_records)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
        CypherStatement {
            query:
                "UNWIND $edges AS edge MATCH (from:WorkflowNode {id: edge.from}) MATCH (to:WorkflowNode {id: edge.to}) MERGE (from)-[:DEPENDS_ON {id: edge.id}]->(to)".into(),
            params_json: serde_json::to_string(&records.dependency_edge_records)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
        CypherStatement {
            query:
                "UNWIND $lineage AS lineage MERGE (a:Artifact {id: lineage.artifact_id}) WITH lineage, a MATCH (n:WorkflowNode {id: lineage.node_id}) MERGE (n)-[:LINEAGE {id: lineage.id, direction: lineage.direction}]->(a)".into(),
            params_json: serde_json::to_string(&records.lineage_edge_records)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
    ])
}

fn cypher_statements_for_discovery_projection(
    projection_key: &str,
    projection: &DiscoveryProjection,
) -> Result<Vec<CypherStatement>, GraphStoreError> {
    Ok(vec![
        CypherStatement {
            query: "MERGE (p:DiscoveryProjection {projection_key: $projection_key}) SET p.file_count = $file_count, p.class_count = $class_count, p.function_count = $function_count, p.endpoint_count = $endpoint_count, p.registry_entity_count = $registry_entity_count".into(),
            params_json: format!(
                "{{\"projection_key\":\"{}\",\"file_count\":{},\"class_count\":{},\"function_count\":{},\"endpoint_count\":{},\"registry_entity_count\":{}}}",
                projection_key,
                projection.file_inventory.files.len(),
                projection.class_inventory.classes.len(),
                projection.function_inventory.functions.len(),
                projection.endpoint_inventory.endpoints.len(),
                projection.registry_seed.entities.len(),
            ),
        },
        CypherStatement {
            query: "UNWIND $files AS file MERGE (f:SourceFile {id: file.file_id}) SET f += file".into(),
            params_json: serde_json::to_string(&projection.file_inventory.files)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
        CypherStatement {
            query: "UNWIND $classes AS class MERGE (c:DiscoveredType {id: class.class_id}) SET c += class".into(),
            params_json: serde_json::to_string(&projection.class_inventory.classes)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
        CypherStatement {
            query: "UNWIND $functions AS function MERGE (fn:DiscoveredFunction {id: function.function_id}) SET fn += function".into(),
            params_json: serde_json::to_string(&projection.function_inventory.functions)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
        CypherStatement {
            query: "UNWIND $endpoints AS endpoint MERGE (e:DiscoveredEndpoint {id: endpoint.endpoint_id}) SET e += endpoint".into(),
            params_json: serde_json::to_string(&projection.endpoint_inventory.endpoints)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
        CypherStatement {
            query: "UNWIND $references AS reference MERGE (x:SourceLocation {entity_id: reference.entity_id}) SET x += reference".into(),
            params_json: serde_json::to_string(&projection.cross_reference_index.references)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
        CypherStatement {
            query: "UNWIND $entities AS entity MERGE (r:RegistryEntity {id: entity.entity_id}) SET r += entity".into(),
            params_json: serde_json::to_string(&projection.registry_seed.entities)
                .map_err(|error| GraphStoreError::Backend(error.to_string()))?,
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::{
        ArtifactId, ArtifactKind, ArtifactRef, ClassInventoryArtifact, ClassInventoryRecord,
        CrossReferenceIndexArtifact, CrossReferenceRecord, DependencyEdge,
        DiscoveryArtifactMetadata, EdgeId, EndpointInventoryArtifact, EndpointInventoryRecord,
        FileInventoryArtifact, FileInventoryRecord, FunctionInventoryArtifact,
        FunctionInventoryRecord, GateDefinition, GateId, GateSeverity, GateStatus,
        LineageDirection, LineageEdge, NodeExecutionStatus, NodeId, NodeKind, OmissionCategory,
        RegistryEntityKind, RegistrySeedArtifact, RegistrySeedRecord, SourceSpan, TraceLevel,
        WorkflowGraphNode, WorkflowNode, WorkflowPhase,
    };

    #[test]
    fn repository_saves_and_loads_equivalent_snapshot() {
        let snapshot = sample_snapshot();
        let mut repository = Neo4jGraphRepository::new(InMemoryNeo4jStore::default());

        repository.save_snapshot("sample-graph", &snapshot).unwrap();
        let loaded = repository.load_snapshot("sample-graph").unwrap();

        assert_eq!(loaded, snapshot);
    }

    #[test]
    fn repository_emits_neo4j_projection_statements() {
        let snapshot = sample_snapshot();
        let mut repository = Neo4jGraphRepository::new(InMemoryNeo4jStore::default());

        repository.save_snapshot("sample-graph", &snapshot).unwrap();
        let store = repository.into_store();
        let statements = store.statements_for("sample-graph").unwrap();

        assert_eq!(statements.len(), 4);
        assert!(statements[0].query.contains("MERGE (g:WorkflowGraph"));
        assert!(statements[1].query.contains("UNWIND $nodes"));
        assert!(statements[2].query.contains("DEPENDS_ON"));
        assert!(statements[3].query.contains("LINEAGE"));
    }

    #[test]
    fn repository_rejects_invalid_snapshots_before_write() {
        let mut snapshot = sample_snapshot();
        snapshot.nodes[0]
            .output_artifact_ids
            .push(ArtifactId("artifact.missing".into()));

        let mut repository = Neo4jGraphRepository::new(InMemoryNeo4jStore::default());
        let error = repository
            .save_snapshot("sample-graph", &snapshot)
            .unwrap_err();

        assert_eq!(
            error,
            GraphStoreError::Validation(GraphValidationError::MissingReference {
                field: "graph.nodes.artifact_refs",
                value: "artifact.missing".into(),
            })
        );
    }

    #[test]
    fn repository_projects_discovery_artifacts_without_source_re_read() {
        let projection = sample_discovery_projection();
        let mut repository = Neo4jGraphRepository::new(InMemoryNeo4jStore::default());

        repository
            .project_discovery_artifacts("discovery-sample", &projection)
            .unwrap();
        let loaded = repository
            .load_discovery_projection("discovery-sample")
            .unwrap();

        assert_eq!(loaded, projection);
    }

    #[test]
    fn repository_emits_reproducible_discovery_projection_statements() {
        let projection = sample_discovery_projection();
        let mut repository = Neo4jGraphRepository::new(InMemoryNeo4jStore::default());

        repository
            .project_discovery_artifacts("discovery-sample", &projection)
            .unwrap();
        let store = repository.into_store();
        let statements = store.statements_for("discovery-sample").unwrap();

        assert_eq!(statements.len(), 7);
        assert!(statements[0].query.contains("MERGE (p:DiscoveryProjection"));
        assert!(statements[1].query.contains("SourceFile"));
        assert!(statements[2].query.contains("DiscoveredType"));
        assert!(statements[3].query.contains("DiscoveredFunction"));
        assert!(statements[4].query.contains("DiscoveredEndpoint"));
        assert!(statements[5].query.contains("SourceLocation"));
        assert!(statements[6].query.contains("RegistryEntity"));
    }

    fn sample_snapshot() -> GraphSnapshot {
        GraphSnapshot {
            nodes: vec![
                WorkflowGraphNode {
                    node: WorkflowNode {
                        id: NodeId("node.discovery".into()),
                        name: "Codebase discovery".into(),
                        phase: WorkflowPhase::Discovery,
                        kind: NodeKind::Discovery,
                        status: NodeExecutionStatus::Succeeded,
                        version: "v1".into(),
                    },
                    input_artifact_ids: vec![],
                    output_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
                    gate_ids: vec![GateId("gate.discovery.schema".into())],
                },
                WorkflowGraphNode {
                    node: WorkflowNode {
                        id: NodeId("node.mapping".into()),
                        name: "Pattern mapping".into(),
                        phase: WorkflowPhase::Mapping,
                        kind: NodeKind::Transform,
                        status: NodeExecutionStatus::Pending,
                        version: "v1".into(),
                    },
                    input_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
                    output_artifact_ids: vec![ArtifactId("artifact.mapping".into())],
                    gate_ids: vec![],
                },
            ],
            dependency_edges: vec![DependencyEdge::new(
                EdgeId("edge.discovery.mapping".into()),
                NodeId("node.discovery".into()),
                NodeId("node.mapping".into()),
            )
            .unwrap()],
            lineage_edges: vec![
                LineageEdge::new(
                    EdgeId("lineage.discovery.output".into()),
                    NodeId("node.discovery".into()),
                    ArtifactId("artifact.discovery".into()),
                    LineageDirection::Output,
                )
                .unwrap(),
                LineageEdge::new(
                    EdgeId("lineage.mapping.input".into()),
                    NodeId("node.mapping".into()),
                    ArtifactId("artifact.discovery".into()),
                    LineageDirection::Input,
                )
                .unwrap(),
            ],
            artifacts: vec![
                ArtifactRef {
                    id: ArtifactId("artifact.discovery".into()),
                    kind: ArtifactKind::CanonicalJson,
                    uri: "artifacts/discovery_manifest.json".into(),
                    content_hash: "sha256:discovery".into(),
                    schema_version: "1".into(),
                },
                ArtifactRef {
                    id: ArtifactId("artifact.mapping".into()),
                    kind: ArtifactKind::CanonicalJson,
                    uri: "artifacts/mapping_manifest.json".into(),
                    content_hash: "sha256:mapping".into(),
                    schema_version: "1".into(),
                },
            ],
            gates: vec![GateDefinition {
                id: GateId("gate.discovery.schema".into()),
                node_id: NodeId("node.discovery".into()),
                name: "Discovery schema gate".into(),
                severity: GateSeverity::Error,
                status: GateStatus::Passed,
                evidence_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
            }],
        }
    }

    fn sample_discovery_projection() -> DiscoveryProjection {
        DiscoveryProjection {
            file_inventory: FileInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("enumerator@1", "sha256:fixture"),
                files: vec![FileInventoryRecord {
                    file_id: "file:service/api.py".into(),
                    path: "service/api.py".into(),
                    language: "python".into(),
                    content_hash: "sha256:file".into(),
                    is_entrypoint: false,
                }],
            }
            .normalized(),
            class_inventory: ClassInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("extractor@1", "sha256:fixture"),
                classes: vec![ClassInventoryRecord {
                    class_id: "class:service.api.UserHandler".into(),
                    qualified_name: "service.api.UserHandler".into(),
                    span: SourceSpan {
                        file_path: "service/api.py".into(),
                        line: 1,
                        column: 1,
                        end_line: Some(4),
                        end_column: Some(1),
                    },
                    base_types: vec![],
                    method_ids: vec!["function:service.api.UserHandler.helper".into()],
                    decorator_names: vec![],
                }],
            }
            .normalized(),
            function_inventory: FunctionInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("extractor@1", "sha256:fixture"),
                functions: vec![FunctionInventoryRecord {
                    function_id: "function:service.api.list_users".into(),
                    qualified_name: "service.api.list_users".into(),
                    span: SourceSpan {
                        file_path: "service/api.py".into(),
                        line: 6,
                        column: 1,
                        end_line: Some(8),
                        end_column: Some(1),
                    },
                    owning_class_id: None,
                    is_async: false,
                    decorator_names: vec!["app.get".into()],
                }],
            }
            .normalized(),
            endpoint_inventory: EndpointInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("extractor@1", "sha256:fixture"),
                endpoints: vec![EndpointInventoryRecord {
                    endpoint_id: "endpoint:function:service.api.list_users:GET:/users".into(),
                    framework: "flask".into(),
                    route_path: "/users".into(),
                    http_methods: vec!["GET".into()],
                    handler_function_id: "function:service.api.list_users".into(),
                    span: SourceSpan {
                        file_path: "service/api.py".into(),
                        line: 5,
                        column: 1,
                        end_line: Some(8),
                        end_column: Some(1),
                    },
                }],
            }
            .normalized(),
            cross_reference_index: CrossReferenceIndexArtifact {
                metadata: DiscoveryArtifactMetadata::new("xref@1", "sha256:fixture"),
                references: vec![CrossReferenceRecord {
                    entity_id: "function:service.api.list_users".into(),
                    entity_kind: RegistryEntityKind::Function,
                    trace_level: TraceLevel::Function,
                    source_name: "service.api.list_users".into(),
                    span: SourceSpan {
                        file_path: "service/api.py".into(),
                        line: 6,
                        column: 1,
                        end_line: Some(8),
                        end_column: Some(1),
                    },
                }],
            }
            .normalized(),
            registry_seed: RegistrySeedArtifact {
                metadata: DiscoveryArtifactMetadata::new("registry-seed@1", "sha256:fixture"),
                entities: vec![RegistrySeedRecord {
                    entity_id: "entity.function.service.api.list_users".into(),
                    source_name: "service.api.list_users".into(),
                    entity_kind: RegistryEntityKind::Function,
                    trace_level: TraceLevel::Function,
                    source_location: Some("service/api.py:6:1".into()),
                    omission_categories: vec![OmissionCategory::ImplicitBehavior],
                }],
            }
            .normalized(),
        }
    }
}
