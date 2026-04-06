use std::collections::{BTreeMap, BTreeSet};

use verigate_core::{GraphSnapshot, GraphValidationError, NodeId};

/// Deterministic SCC result for one dependency subgraph component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StronglyConnectedComponent {
    pub node_ids: Vec<NodeId>,
    pub has_self_loop: bool,
}

impl StronglyConnectedComponent {
    pub fn is_cyclic(&self) -> bool {
        self.has_self_loop || self.node_ids.len() > 1
    }
}

/// Result of Tarjan SCC analysis over workflow dependency edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SccAnalysis {
    pub components: Vec<StronglyConnectedComponent>,
}

impl SccAnalysis {
    pub fn has_feedback_loops(&self) -> bool {
        self.components
            .iter()
            .any(StronglyConnectedComponent::is_cyclic)
    }

    pub fn cyclic_components(&self) -> Vec<&StronglyConnectedComponent> {
        self.components
            .iter()
            .filter(|component| component.is_cyclic())
            .collect()
    }
}

/// SCC analysis failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SccError {
    Graph(GraphValidationError),
}

impl std::fmt::Display for SccError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Graph(error) => write!(f, "graph validation failed: {}", error),
        }
    }
}

impl std::error::Error for SccError {}

/// Deterministic Tarjan SCC analysis for workflow dependency graphs.
#[derive(Debug, Default)]
pub struct SccDetector;

impl SccDetector {
    pub fn analyze(snapshot: &GraphSnapshot) -> Result<SccAnalysis, SccError> {
        validate_dependency_graph(snapshot).map_err(SccError::Graph)?;

        let node_ids: Vec<NodeId> = snapshot
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect();
        let mut adjacency: BTreeMap<NodeId, Vec<NodeId>> = node_ids
            .iter()
            .cloned()
            .map(|node_id| (node_id, Vec::new()))
            .collect();
        let mut self_loops = BTreeSet::new();

        for edge in &snapshot.dependency_edges {
            adjacency
                .get_mut(&edge.from)
                .expect("validated node should exist")
                .push(edge.to.clone());
            if edge.from == edge.to {
                self_loops.insert(edge.from.clone());
            }
        }

        for neighbors in adjacency.values_mut() {
            neighbors.sort();
        }

        let mut state = TarjanState::default();
        for node_id in node_ids {
            if !state.indices.contains_key(&node_id) {
                state.visit(node_id, &adjacency, &self_loops);
            }
        }

        state
            .components
            .sort_by(|left, right| left.node_ids.cmp(&right.node_ids));

        Ok(SccAnalysis {
            components: state.components,
        })
    }
}

#[derive(Default)]
struct TarjanState {
    next_index: usize,
    indices: BTreeMap<NodeId, usize>,
    low_links: BTreeMap<NodeId, usize>,
    stack: Vec<NodeId>,
    on_stack: BTreeSet<NodeId>,
    components: Vec<StronglyConnectedComponent>,
}

impl TarjanState {
    fn visit(
        &mut self,
        node_id: NodeId,
        adjacency: &BTreeMap<NodeId, Vec<NodeId>>,
        self_loops: &BTreeSet<NodeId>,
    ) {
        let index = self.next_index;
        self.next_index += 1;

        self.indices.insert(node_id.clone(), index);
        self.low_links.insert(node_id.clone(), index);
        self.stack.push(node_id.clone());
        self.on_stack.insert(node_id.clone());

        if let Some(neighbors) = adjacency.get(&node_id) {
            for neighbor in neighbors {
                if !self.indices.contains_key(neighbor) {
                    self.visit(neighbor.clone(), adjacency, self_loops);
                    let neighbor_low_link = *self
                        .low_links
                        .get(neighbor)
                        .expect("visited node should have low-link");
                    let current_low_link = self
                        .low_links
                        .get_mut(&node_id)
                        .expect("visited node should have low-link");
                    *current_low_link = (*current_low_link).min(neighbor_low_link);
                } else if self.on_stack.contains(neighbor) {
                    let neighbor_index = *self
                        .indices
                        .get(neighbor)
                        .expect("indexed node should exist");
                    let current_low_link = self
                        .low_links
                        .get_mut(&node_id)
                        .expect("visited node should have low-link");
                    *current_low_link = (*current_low_link).min(neighbor_index);
                }
            }
        }

        let node_low_link = *self
            .low_links
            .get(&node_id)
            .expect("visited node should have low-link");
        let node_index = *self
            .indices
            .get(&node_id)
            .expect("visited node should have index");

        if node_low_link == node_index {
            let mut component_nodes = Vec::new();
            loop {
                let stack_node = self
                    .stack
                    .pop()
                    .expect("current SCC root should be on stack");
                self.on_stack.remove(&stack_node);
                component_nodes.push(stack_node.clone());
                if stack_node == node_id {
                    break;
                }
            }

            component_nodes.sort();
            let has_self_loop = component_nodes
                .iter()
                .any(|component_node| self_loops.contains(component_node));

            self.components.push(StronglyConnectedComponent {
                node_ids: component_nodes,
                has_self_loop,
            });
        }
    }
}

fn validate_dependency_graph(snapshot: &GraphSnapshot) -> Result<(), GraphValidationError> {
    let mut node_ids = BTreeSet::new();
    for node in &snapshot.nodes {
        let node_id = node.node.id.0.trim();
        if node_id.is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "graph.nodes.id",
            });
        }
        if !node_ids.insert(node.node.id.0.clone()) {
            return Err(GraphValidationError::DuplicateIdentifier {
                field: "graph.nodes.id",
                value: node.node.id.0.clone(),
            });
        }
    }

    let mut edge_ids = BTreeSet::new();
    for edge in &snapshot.dependency_edges {
        if edge.id.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "graph.dependency_edges.id",
            });
        }
        if edge.from.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "graph.dependency_edges.from",
            });
        }
        if edge.to.0.trim().is_empty() {
            return Err(GraphValidationError::EmptyIdentifier {
                field: "graph.dependency_edges.to",
            });
        }
        if !edge_ids.insert(edge.id.0.clone()) {
            return Err(GraphValidationError::DuplicateIdentifier {
                field: "graph.dependency_edges.id",
                value: edge.id.0.clone(),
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

    Ok(())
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
    fn scc_analysis_returns_singleton_components_for_acyclic_graphs() {
        let analysis = SccDetector::analyze(&sample_snapshot()).unwrap();

        assert_eq!(
            analysis.components,
            vec![
                StronglyConnectedComponent {
                    node_ids: vec![NodeId("node.discovery".into())],
                    has_self_loop: false,
                },
                StronglyConnectedComponent {
                    node_ids: vec![NodeId("node.integration".into())],
                    has_self_loop: false,
                },
                StronglyConnectedComponent {
                    node_ids: vec![NodeId("node.mapping".into())],
                    has_self_loop: false,
                },
                StronglyConnectedComponent {
                    node_ids: vec![NodeId("node.validation".into())],
                    has_self_loop: false,
                },
            ]
        );
        assert!(!analysis.has_feedback_loops());
        assert!(analysis.cyclic_components().is_empty());
    }

    #[test]
    fn scc_analysis_detects_non_trivial_feedback_loop() {
        let mut snapshot = sample_snapshot();
        snapshot.dependency_edges.push(
            DependencyEdge::new(
                EdgeId("edge.validation.mapping".into()),
                NodeId("node.validation".into()),
                NodeId("node.mapping".into()),
            )
            .unwrap(),
        );

        let analysis = SccDetector::analyze(&snapshot).unwrap();

        assert!(analysis.has_feedback_loops());
        assert_eq!(
            analysis.cyclic_components(),
            vec![&StronglyConnectedComponent {
                node_ids: vec![
                    NodeId("node.integration".into()),
                    NodeId("node.mapping".into()),
                    NodeId("node.validation".into()),
                ],
                has_self_loop: false,
            }]
        );
    }

    #[test]
    fn scc_analysis_detects_self_loop_feedback() {
        let mut snapshot = sample_snapshot();
        snapshot.dependency_edges.push(DependencyEdge {
            id: EdgeId("edge.mapping.mapping".into()),
            from: NodeId("node.mapping".into()),
            to: NodeId("node.mapping".into()),
        });

        let analysis = SccDetector::analyze(&snapshot).unwrap();

        assert!(analysis.has_feedback_loops());
        assert_eq!(
            analysis.cyclic_components(),
            vec![&StronglyConnectedComponent {
                node_ids: vec![NodeId("node.mapping".into())],
                has_self_loop: true,
            }]
        );
    }

    #[test]
    fn scc_analysis_rejects_missing_dependency_node_references() {
        let mut snapshot = sample_snapshot();
        snapshot.dependency_edges.push(DependencyEdge {
            id: EdgeId("edge.validation.missing".into()),
            from: NodeId("node.validation".into()),
            to: NodeId("node.missing".into()),
        });

        let error = SccDetector::analyze(&snapshot).unwrap_err();

        assert_eq!(
            error,
            SccError::Graph(GraphValidationError::MissingReference {
                field: "graph.dependency_edges.to",
                value: "node.missing".into(),
            })
        );
    }

    fn sample_snapshot() -> GraphSnapshot {
        GraphSnapshot {
            nodes: vec![
                node("node.discovery", "Discovery", WorkflowPhase::Discovery),
                node("node.mapping", "Mapping", WorkflowPhase::Mapping),
                node(
                    "node.integration",
                    "Integration",
                    WorkflowPhase::Integration,
                ),
                node("node.validation", "Validation", WorkflowPhase::ParityGate),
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
                DependencyEdge::new(
                    EdgeId("edge.integration.validation".into()),
                    NodeId("node.integration".into()),
                    NodeId("node.validation".into()),
                )
                .unwrap(),
            ],
            lineage_edges: vec![LineageEdge::new(
                EdgeId("lineage.discovery.output".into()),
                NodeId("node.discovery".into()),
                ArtifactId("artifact.discovery".into()),
                LineageDirection::Output,
            )
            .unwrap()],
            artifacts: vec![ArtifactRef {
                id: ArtifactId("artifact.discovery".into()),
                kind: ArtifactKind::CanonicalJson,
                uri: "artifacts/discovery.json".into(),
                content_hash: "sha256:discovery".into(),
                schema_version: "1".into(),
            }],
            gates: vec![GateDefinition {
                id: GateId("gate.discovery".into()),
                node_id: NodeId("node.discovery".into()),
                name: "Discovery gate".into(),
                severity: GateSeverity::Info,
                status: GateStatus::Passed,
                evidence_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
            }],
        }
    }

    fn node(id: &str, name: &str, phase: WorkflowPhase) -> WorkflowGraphNode {
        WorkflowGraphNode {
            node: WorkflowNode {
                id: NodeId(id.into()),
                name: name.into(),
                phase,
                kind: NodeKind::Task,
                status: NodeExecutionStatus::Pending,
                version: "v1".into(),
            },
            input_artifact_ids: vec![],
            output_artifact_ids: vec![],
            gate_ids: vec![],
        }
    }
}
