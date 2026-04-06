use crate::{
    ArtifactId, ArtifactRef, EdgeId, EdgeKind, GateDefinition, GateId, NodeId, WorkflowNode,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Canonical in-memory graph node used by planning and persistence boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowGraphNode {
    pub node: WorkflowNode,
    pub input_artifact_ids: Vec<ArtifactId>,
    pub output_artifact_ids: Vec<ArtifactId>,
    pub gate_ids: Vec<GateId>,
}

/// Canonical dependency edge connecting two workflow nodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyEdge {
    pub id: EdgeId,
    pub from: NodeId,
    pub to: NodeId,
}

impl DependencyEdge {
    /// Creates a dependency edge and rejects empty identifiers and self-loops.
    pub fn new(id: EdgeId, from: NodeId, to: NodeId) -> Result<Self, GraphValidationError> {
        if id.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "dependency_edge.id",
            });
        }
        if from.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "dependency_edge.from",
            });
        }
        if to.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "dependency_edge.to",
            });
        }
        if from == to {
            return Err(GraphValidationError::SelfLoop {
                edge_id: id,
                node_id: from,
            });
        }

        Ok(Self { id, from, to })
    }
}

/// Canonical lineage edge connecting a node to an artifact it consumes or emits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineageEdge {
    pub id: EdgeId,
    pub node_id: NodeId,
    pub artifact_id: ArtifactId,
    pub direction: LineageDirection,
}

impl LineageEdge {
    /// Creates a lineage edge and rejects empty identifiers.
    pub fn new(
        id: EdgeId,
        node_id: NodeId,
        artifact_id: ArtifactId,
        direction: LineageDirection,
    ) -> Result<Self, GraphValidationError> {
        if id.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "lineage_edge.id",
            });
        }
        if node_id.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "lineage_edge.node_id",
            });
        }
        if artifact_id.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "lineage_edge.artifact_id",
            });
        }

        Ok(Self {
            id,
            node_id,
            artifact_id,
            direction,
        })
    }
}

/// Direction of a lineage relationship relative to a workflow node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LineageDirection {
    Input,
    Output,
}

/// Complete canonical graph snapshot used as the source shape for planning and storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphSnapshot {
    pub nodes: Vec<WorkflowGraphNode>,
    pub dependency_edges: Vec<DependencyEdge>,
    pub lineage_edges: Vec<LineageEdge>,
    pub artifacts: Vec<ArtifactRef>,
    pub gates: Vec<GateDefinition>,
}

impl GraphSnapshot {
    /// Validates identifier presence, uniqueness, and referential integrity.
    pub fn validate(&self) -> Result<(), GraphValidationError> {
        let node_ids = collect_unique(
            self.nodes
                .iter()
                .map(|node| ("graph.nodes.id", &node.node.id.0)),
            "graph.nodes.id",
        )?;
        let artifact_ids = collect_unique(
            self.artifacts
                .iter()
                .map(|artifact| ("graph.artifacts.id", &artifact.id.0)),
            "graph.artifacts.id",
        )?;
        let gate_ids = collect_unique(
            self.gates.iter().map(|gate| ("graph.gates.id", &gate.id.0)),
            "graph.gates.id",
        )?;
        let dependency_edge_ids = collect_unique(
            self.dependency_edges
                .iter()
                .map(|edge| ("graph.dependency_edges.id", &edge.id.0)),
            "graph.dependency_edges.id",
        )?;
        let lineage_edge_ids = collect_unique(
            self.lineage_edges
                .iter()
                .map(|edge| ("graph.lineage_edges.id", &edge.id.0)),
            "graph.lineage_edges.id",
        )?;

        let mut all_edge_ids = dependency_edge_ids;
        for id in lineage_edge_ids {
            if !all_edge_ids.insert(id.clone()) {
                return Err(GraphValidationError::DuplicateIdentifier {
                    field: "graph.edge_ids",
                    value: id,
                });
            }
        }

        for node in &self.nodes {
            ensure_not_empty("graph.nodes.id", &node.node.id.0)?;
            ensure_no_duplicates(
                "graph.nodes.input_artifact_ids",
                node.input_artifact_ids.iter().map(|id| id.0.as_str()),
            )?;
            ensure_no_duplicates(
                "graph.nodes.output_artifact_ids",
                node.output_artifact_ids.iter().map(|id| id.0.as_str()),
            )?;
            ensure_no_duplicates(
                "graph.nodes.gate_ids",
                node.gate_ids.iter().map(|id| id.0.as_str()),
            )?;

            for artifact_id in node
                .input_artifact_ids
                .iter()
                .chain(node.output_artifact_ids.iter())
            {
                if !artifact_ids.contains(&artifact_id.0) {
                    return Err(GraphValidationError::MissingReference {
                        field: "graph.nodes.artifact_refs",
                        value: artifact_id.0.clone(),
                    });
                }
            }

            for gate_id in &node.gate_ids {
                if !gate_ids.contains(&gate_id.0) {
                    return Err(GraphValidationError::MissingReference {
                        field: "graph.nodes.gate_ids",
                        value: gate_id.0.clone(),
                    });
                }
            }
        }

        for artifact in &self.artifacts {
            ensure_not_empty("graph.artifacts.id", &artifact.id.0)?;
        }

        for gate in &self.gates {
            ensure_not_empty("graph.gates.id", &gate.id.0)?;
            if !node_ids.contains(&gate.node_id.0) {
                return Err(GraphValidationError::MissingReference {
                    field: "graph.gates.node_id",
                    value: gate.node_id.0.clone(),
                });
            }
            for artifact_id in &gate.evidence_artifact_ids {
                if !artifact_ids.contains(&artifact_id.0) {
                    return Err(GraphValidationError::MissingReference {
                        field: "graph.gates.evidence_artifact_ids",
                        value: artifact_id.0.clone(),
                    });
                }
            }
        }

        for edge in &self.dependency_edges {
            ensure_not_empty("graph.dependency_edges.id", &edge.id.0)?;
            if edge.from == edge.to {
                return Err(GraphValidationError::SelfLoop {
                    edge_id: edge.id.clone(),
                    node_id: edge.from.clone(),
                });
            }
            if !node_ids.contains(&edge.from.0) {
                return Err(GraphValidationError::MissingReference {
                    field: "graph.dependency_edges.from",
                    value: edge.from.0.clone(),
                });
            }
            if !node_ids.contains(&edge.to.0) {
                return Err(GraphValidationError::MissingReference {
                    field: "graph.dependency_edges.to",
                    value: edge.to.0.clone(),
                });
            }
        }

        for edge in &self.lineage_edges {
            ensure_not_empty("graph.lineage_edges.id", &edge.id.0)?;
            if !node_ids.contains(&edge.node_id.0) {
                return Err(GraphValidationError::MissingReference {
                    field: "graph.lineage_edges.node_id",
                    value: edge.node_id.0.clone(),
                });
            }
            if !artifact_ids.contains(&edge.artifact_id.0) {
                return Err(GraphValidationError::MissingReference {
                    field: "graph.lineage_edges.artifact_id",
                    value: edge.artifact_id.0.clone(),
                });
            }
        }

        Ok(())
    }
}

/// Persisted graph record bundle used by graph repositories and adapters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedGraphRecords {
    pub node_records: Vec<WorkflowNodeRecord>,
    pub dependency_edge_records: Vec<WorkflowEdgeRecord>,
    pub lineage_edge_records: Vec<LineageEdgeRecord>,
    pub artifact_records: Vec<ArtifactRef>,
    pub gate_records: Vec<GateDefinition>,
}

/// Flat node record shape suitable for database projections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowNodeRecord {
    pub node: WorkflowNode,
    pub input_artifact_ids: Vec<ArtifactId>,
    pub output_artifact_ids: Vec<ArtifactId>,
    pub gate_ids: Vec<GateId>,
}

/// Flat workflow edge record used for persisted dependency relationships.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowEdgeRecord {
    pub id: EdgeId,
    pub from: NodeId,
    pub to: NodeId,
    pub kind: EdgeKind,
}

/// Flat lineage record used for persisted artifact lineage relationships.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineageEdgeRecord {
    pub id: EdgeId,
    pub node_id: NodeId,
    pub artifact_id: ArtifactId,
    pub direction: LineageDirection,
}

/// Validation error for canonical graph construction and integrity checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphValidationError {
    EmptyIdentifier { field: &'static str },
    DuplicateIdentifier { field: &'static str, value: String },
    MissingReference { field: &'static str, value: String },
    SelfLoop { edge_id: EdgeId, node_id: NodeId },
}

impl std::fmt::Display for GraphValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyIdentifier { field } => write!(f, "empty identifier in {}", field),
            Self::DuplicateIdentifier { field, value } => {
                write!(f, "duplicate identifier '{}' in {}", value, field)
            }
            Self::MissingReference { field, value } => {
                write!(f, "missing reference '{}' in {}", value, field)
            }
            Self::SelfLoop { edge_id, node_id } => {
                write!(f, "self-loop edge '{}' for node '{}'", edge_id.0, node_id.0)
            }
        }
    }
}

impl std::error::Error for GraphValidationError {}

impl From<GraphSnapshot> for PersistedGraphRecords {
    fn from(snapshot: GraphSnapshot) -> Self {
        let GraphSnapshot {
            nodes,
            dependency_edges,
            lineage_edges,
            artifacts,
            gates,
        } = snapshot;

        Self {
            node_records: nodes
                .into_iter()
                .map(|node| WorkflowNodeRecord {
                    node: node.node,
                    input_artifact_ids: node.input_artifact_ids,
                    output_artifact_ids: node.output_artifact_ids,
                    gate_ids: node.gate_ids,
                })
                .collect(),
            dependency_edge_records: dependency_edges
                .into_iter()
                .map(|edge| WorkflowEdgeRecord {
                    id: edge.id,
                    from: edge.from,
                    to: edge.to,
                    kind: EdgeKind::Dependency,
                })
                .collect(),
            lineage_edge_records: lineage_edges
                .into_iter()
                .map(|edge| LineageEdgeRecord {
                    id: edge.id,
                    node_id: edge.node_id,
                    artifact_id: edge.artifact_id,
                    direction: edge.direction,
                })
                .collect(),
            artifact_records: artifacts,
            gate_records: gates,
        }
    }
}

impl From<PersistedGraphRecords> for GraphSnapshot {
    fn from(records: PersistedGraphRecords) -> Self {
        let PersistedGraphRecords {
            node_records,
            dependency_edge_records,
            lineage_edge_records,
            artifact_records,
            gate_records,
        } = records;

        Self {
            nodes: node_records
                .into_iter()
                .map(|record| WorkflowGraphNode {
                    node: record.node,
                    input_artifact_ids: record.input_artifact_ids,
                    output_artifact_ids: record.output_artifact_ids,
                    gate_ids: record.gate_ids,
                })
                .collect(),
            dependency_edges: dependency_edge_records
                .into_iter()
                .map(|record| DependencyEdge {
                    id: record.id,
                    from: record.from,
                    to: record.to,
                })
                .collect(),
            lineage_edges: lineage_edge_records
                .into_iter()
                .map(|record| LineageEdge {
                    id: record.id,
                    node_id: record.node_id,
                    artifact_id: record.artifact_id,
                    direction: record.direction,
                })
                .collect(),
            artifacts: artifact_records,
            gates: gate_records,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ArtifactKind, GateSeverity, GateStatus, NodeExecutionStatus, NodeKind, WorkflowPhase,
    };

    #[test]
    fn graph_snapshot_round_trips_through_persisted_records() {
        let snapshot = sample_snapshot();
        snapshot.validate().unwrap();
        let records: PersistedGraphRecords = snapshot.clone().into();
        let decoded: GraphSnapshot = records.into();

        assert_eq!(decoded, snapshot);
    }

    #[test]
    fn persisted_graph_records_round_trip_through_json() {
        let records: PersistedGraphRecords = sample_snapshot().into();

        let json = serde_json::to_string(&records).unwrap();
        let decoded: PersistedGraphRecords = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, records);
        assert!(json.contains("\"kind\":\"DEPENDENCY\""));
        assert!(json.contains("\"direction\":\"OUTPUT\""));
    }

    #[test]
    fn dependency_edge_rejects_self_loops() {
        let error = DependencyEdge::new(
            EdgeId("edge.same".into()),
            NodeId("node.same".into()),
            NodeId("node.same".into()),
        )
        .unwrap_err();

        assert_eq!(
            error,
            GraphValidationError::SelfLoop {
                edge_id: EdgeId("edge.same".into()),
                node_id: NodeId("node.same".into()),
            }
        );
    }

    #[test]
    fn snapshot_validation_rejects_missing_artifact_reference() {
        let mut snapshot = sample_snapshot();
        snapshot.nodes[0]
            .output_artifact_ids
            .push(ArtifactId("artifact.missing".into()));

        let error = snapshot.validate().unwrap_err();

        assert_eq!(
            error,
            GraphValidationError::MissingReference {
                field: "graph.nodes.artifact_refs",
                value: "artifact.missing".into(),
            }
        );
    }

    #[test]
    fn snapshot_validation_rejects_duplicate_node_ids() {
        let mut snapshot = sample_snapshot();
        snapshot.nodes.push(snapshot.nodes[0].clone());

        let error = snapshot.validate().unwrap_err();

        assert_eq!(
            error,
            GraphValidationError::DuplicateIdentifier {
                field: "graph.nodes.id",
                value: "node.discovery".into(),
            }
        );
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
            dependency_edges: vec![DependencyEdge {
                id: EdgeId("edge.discovery.mapping".into()),
                from: NodeId("node.discovery".into()),
                to: NodeId("node.mapping".into()),
            }],
            lineage_edges: vec![
                LineageEdge {
                    id: EdgeId("lineage.discovery.output".into()),
                    node_id: NodeId("node.discovery".into()),
                    artifact_id: ArtifactId("artifact.discovery".into()),
                    direction: LineageDirection::Output,
                },
                LineageEdge {
                    id: EdgeId("lineage.mapping.input".into()),
                    node_id: NodeId("node.mapping".into()),
                    artifact_id: ArtifactId("artifact.discovery".into()),
                    direction: LineageDirection::Input,
                },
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
}

fn ensure_not_empty(field: &'static str, value: &str) -> Result<(), GraphValidationError> {
    if value.trim().is_empty() {
        Err(GraphValidationError::EmptyIdentifier { field })
    } else {
        Ok(())
    }
}

fn collect_unique<'a>(
    values: impl Iterator<Item = (&'static str, &'a String)>,
    field: &'static str,
) -> Result<HashSet<String>, GraphValidationError> {
    let mut set = HashSet::new();
    for (_, value) in values {
        ensure_not_empty(field, value)?;
        if !set.insert(value.clone()) {
            return Err(GraphValidationError::DuplicateIdentifier {
                field,
                value: value.clone(),
            });
        }
    }
    Ok(set)
}

fn ensure_no_duplicates<'a>(
    field: &'static str,
    values: impl Iterator<Item = &'a str>,
) -> Result<(), GraphValidationError> {
    let mut set = HashSet::new();
    for value in values {
        ensure_not_empty(field, value)?;
        if !set.insert(value.to_owned()) {
            return Err(GraphValidationError::DuplicateIdentifier {
                field,
                value: value.to_owned(),
            });
        }
    }
    Ok(())
}
