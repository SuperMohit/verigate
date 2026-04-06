use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use verigate_core::{GraphSnapshot, GraphValidationError, NodeId};

/// Stable execution plan derived from a validated DAG snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionPlan {
    pub ordered_node_ids: Vec<NodeId>,
}

/// Planner and validator for in-memory workflow DAG snapshots.
#[derive(Debug, Default)]
pub struct DagPlanner;

impl DagPlanner {
    pub fn new() -> Self {
        Self
    }

    pub fn validate(snapshot: &GraphSnapshot) -> Result<(), DagPlannerError> {
        snapshot.validate().map_err(DagPlannerError::Graph)?;

        let node_ids: BTreeMap<String, NodeId> = snapshot
            .nodes
            .iter()
            .map(|node| (node.node.id.0.clone(), node.node.id.clone()))
            .collect();

        let mut incoming_counts: BTreeMap<String, usize> =
            node_ids.keys().cloned().map(|id| (id, 0)).collect();
        let mut outgoing: BTreeMap<String, Vec<String>> = node_ids
            .keys()
            .cloned()
            .map(|id| (id, Vec::new()))
            .collect();

        for edge in &snapshot.dependency_edges {
            if !node_ids.contains_key(&edge.from.0) {
                return Err(DagPlannerError::MissingDependencyNode {
                    edge_id: edge.id.0.clone(),
                    missing_node_id: edge.from.0.clone(),
                });
            }
            if !node_ids.contains_key(&edge.to.0) {
                return Err(DagPlannerError::MissingDependencyNode {
                    edge_id: edge.id.0.clone(),
                    missing_node_id: edge.to.0.clone(),
                });
            }

            outgoing
                .get_mut(&edge.from.0)
                .expect("validated node should exist")
                .push(edge.to.0.clone());
            *incoming_counts
                .get_mut(&edge.to.0)
                .expect("validated node should exist") += 1;
        }

        let mut queue: VecDeque<String> = incoming_counts
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(node_id, _)| node_id.clone())
            .collect();
        queue.make_contiguous().sort();

        let mut visited = 0usize;

        while let Some(node_id) = queue.pop_front() {
            visited += 1;

            if let Some(children) = outgoing.get(&node_id) {
                let mut children = children.clone();
                children.sort();

                for child_id in children {
                    let count = incoming_counts
                        .get_mut(&child_id)
                        .expect("validated node should exist");
                    *count -= 1;
                    if *count == 0 {
                        insert_sorted(&mut queue, child_id);
                    }
                }
            }
        }

        if visited != node_ids.len() {
            let cycle_nodes = incoming_counts
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .map(|(node_id, _)| node_id)
                .collect();
            return Err(DagPlannerError::CycleDetected {
                node_ids: cycle_nodes,
            });
        }

        Ok(())
    }

    pub fn plan(snapshot: &GraphSnapshot) -> Result<ExecutionPlan, DagPlannerError> {
        Self::validate(snapshot)?;

        let node_ids: BTreeMap<String, NodeId> = snapshot
            .nodes
            .iter()
            .map(|node| (node.node.id.0.clone(), node.node.id.clone()))
            .collect();
        let mut incoming_counts: BTreeMap<String, usize> =
            node_ids.keys().cloned().map(|id| (id, 0)).collect();
        let mut outgoing: BTreeMap<String, Vec<String>> = node_ids
            .keys()
            .cloned()
            .map(|id| (id, Vec::new()))
            .collect();

        for edge in &snapshot.dependency_edges {
            outgoing
                .get_mut(&edge.from.0)
                .expect("validated node should exist")
                .push(edge.to.0.clone());
            *incoming_counts
                .get_mut(&edge.to.0)
                .expect("validated node should exist") += 1;
        }

        let mut ready = BinaryHeap::new();
        for (node_id, count) in &incoming_counts {
            if *count == 0 {
                ready.push(Reverse(node_id.clone()));
            }
        }

        let mut ordered_node_ids = Vec::with_capacity(node_ids.len());

        while let Some(Reverse(node_id)) = ready.pop() {
            ordered_node_ids.push(
                node_ids
                    .get(&node_id)
                    .expect("validated node should exist")
                    .clone(),
            );

            if let Some(children) = outgoing.get(&node_id) {
                let mut children = children.clone();
                children.sort();

                for child_id in children {
                    let count = incoming_counts
                        .get_mut(&child_id)
                        .expect("validated node should exist");
                    *count -= 1;
                    if *count == 0 {
                        ready.push(Reverse(child_id));
                    }
                }
            }
        }

        Ok(ExecutionPlan { ordered_node_ids })
    }
}

/// Planner validation and scheduling failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DagPlannerError {
    Graph(GraphValidationError),
    MissingDependencyNode {
        edge_id: String,
        missing_node_id: String,
    },
    CycleDetected {
        node_ids: Vec<String>,
    },
}

impl std::fmt::Display for DagPlannerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Graph(error) => write!(f, "graph validation failed: {}", error),
            Self::MissingDependencyNode {
                edge_id,
                missing_node_id,
            } => write!(
                f,
                "dependency edge '{}' references missing node '{}'",
                edge_id, missing_node_id
            ),
            Self::CycleDetected { node_ids } => {
                write!(f, "cycle detected among nodes: {}", node_ids.join(", "))
            }
        }
    }
}

impl std::error::Error for DagPlannerError {}

fn insert_sorted(queue: &mut VecDeque<String>, value: String) {
    let index = queue
        .iter()
        .position(|existing| existing > &value)
        .unwrap_or(queue.len());
    queue.insert(index, value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::{
        ArtifactId, ArtifactKind, ArtifactRef, DependencyEdge, EdgeId, GateDefinition, GateId,
        GateSeverity, GateStatus, LineageDirection, LineageEdge, NodeExecutionStatus, NodeKind,
        WorkflowGraphNode, WorkflowNode, WorkflowPhase,
    };

    #[test]
    fn planner_produces_stable_topological_order() {
        let snapshot = sample_snapshot();
        let plan = DagPlanner::plan(&snapshot).unwrap();

        assert_eq!(
            plan.ordered_node_ids,
            vec![
                NodeId("node.discovery".into()),
                NodeId("node.mapping".into()),
                NodeId("node.integration".into()),
            ]
        );
    }

    #[test]
    fn planner_rejects_cycles() {
        let mut snapshot = sample_snapshot();
        snapshot.dependency_edges.push(
            DependencyEdge::new(
                EdgeId("edge.integration.discovery".into()),
                NodeId("node.integration".into()),
                NodeId("node.discovery".into()),
            )
            .unwrap(),
        );

        let error = DagPlanner::validate(&snapshot).unwrap_err();

        assert_eq!(
            error,
            DagPlannerError::CycleDetected {
                node_ids: vec![
                    "node.discovery".into(),
                    "node.integration".into(),
                    "node.mapping".into(),
                ],
            }
        );
    }

    #[test]
    fn planner_respects_stable_order_for_parallel_roots() {
        let mut snapshot = sample_snapshot();
        snapshot.nodes.push(WorkflowGraphNode {
            node: WorkflowNode {
                id: NodeId("node.audit".into()),
                name: "Audit".into(),
                phase: WorkflowPhase::ParityGate,
                kind: NodeKind::Verification,
                status: NodeExecutionStatus::Pending,
                version: "v1".into(),
            },
            input_artifact_ids: vec![],
            output_artifact_ids: vec![ArtifactId("artifact.audit".into())],
            gate_ids: vec![],
        });
        snapshot.artifacts.push(ArtifactRef {
            id: ArtifactId("artifact.audit".into()),
            kind: ArtifactKind::Report,
            uri: "artifacts/audit.json".into(),
            content_hash: "sha256:audit".into(),
            schema_version: "1".into(),
        });

        let plan = DagPlanner::plan(&snapshot).unwrap();

        assert_eq!(
            plan.ordered_node_ids,
            vec![
                NodeId("node.audit".into()),
                NodeId("node.discovery".into()),
                NodeId("node.mapping".into()),
                NodeId("node.integration".into()),
            ]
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
                WorkflowGraphNode {
                    node: WorkflowNode {
                        id: NodeId("node.integration".into()),
                        name: "Integration assembly".into(),
                        phase: WorkflowPhase::Integration,
                        kind: NodeKind::Integration,
                        status: NodeExecutionStatus::Pending,
                        version: "v1".into(),
                    },
                    input_artifact_ids: vec![ArtifactId("artifact.mapping".into())],
                    output_artifact_ids: vec![ArtifactId("artifact.integration".into())],
                    gate_ids: vec![],
                },
            ],
            dependency_edges: vec![
                DependencyEdge::new(
                    EdgeId("edge.discovery.mapping".into()),
                    NodeId("node.discovery".into()),
                    NodeId("node.mapping".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.mapping.integration".into()),
                    NodeId("node.mapping".into()),
                    NodeId("node.integration".into()),
                )
                .unwrap(),
            ],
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
                LineageEdge::new(
                    EdgeId("lineage.mapping.output".into()),
                    NodeId("node.mapping".into()),
                    ArtifactId("artifact.mapping".into()),
                    LineageDirection::Output,
                )
                .unwrap(),
                LineageEdge::new(
                    EdgeId("lineage.integration.input".into()),
                    NodeId("node.integration".into()),
                    ArtifactId("artifact.mapping".into()),
                    LineageDirection::Input,
                )
                .unwrap(),
            ],
            artifacts: vec![
                ArtifactRef {
                    id: ArtifactId("artifact.discovery".into()),
                    kind: ArtifactKind::CanonicalJson,
                    uri: "artifacts/discovery.json".into(),
                    content_hash: "sha256:discovery".into(),
                    schema_version: "1".into(),
                },
                ArtifactRef {
                    id: ArtifactId("artifact.mapping".into()),
                    kind: ArtifactKind::CanonicalJson,
                    uri: "artifacts/mapping.json".into(),
                    content_hash: "sha256:mapping".into(),
                    schema_version: "1".into(),
                },
                ArtifactRef {
                    id: ArtifactId("artifact.integration".into()),
                    kind: ArtifactKind::CanonicalJson,
                    uri: "artifacts/integration.json".into(),
                    content_hash: "sha256:integration".into(),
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
