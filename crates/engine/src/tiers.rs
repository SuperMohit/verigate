use std::collections::{BTreeMap, BTreeSet};

use verigate_core::{GraphSnapshot, NodeId, VerificationTier};

use crate::{DagPlanner, DagPlannerError, DominatorError, DominatorTree};

/// Inputs that influence deterministic verification-tier assignment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerificationTierInput {
    pub side_effect_node_ids: Vec<NodeId>,
}

/// Per-node tier assignment with the structural reasons used to derive it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeTierAssignment {
    pub node_id: NodeId,
    pub tier: VerificationTier,
    pub dominated_count: usize,
    pub is_on_critical_path: bool,
    pub has_side_effects: bool,
}

/// Full deterministic verification-tier output for a workflow graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationTierAnalysis {
    pub critical_path_node_ids: Vec<NodeId>,
    pub assignments: Vec<NodeTierAssignment>,
}

/// Verification-tier assignment failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationTierError {
    Planner(DagPlannerError),
    Dominators(DominatorError),
    UnknownSideEffectNode { node_id: NodeId },
}

impl std::fmt::Display for VerificationTierError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Planner(error) => write!(f, "tier analysis planning failed: {}", error),
            Self::Dominators(error) => write!(f, "tier analysis dominator pass failed: {}", error),
            Self::UnknownSideEffectNode { node_id } => write!(
                f,
                "side-effect annotation references unknown node '{}'",
                node_id.0
            ),
        }
    }
}

impl std::error::Error for VerificationTierError {}

/// Assigns deterministic verification tiers from graph structure.
#[derive(Debug, Default)]
pub struct VerificationTierAssigner;

impl VerificationTierAssigner {
    pub fn analyze(
        snapshot: &GraphSnapshot,
        input: &VerificationTierInput,
    ) -> Result<VerificationTierAnalysis, VerificationTierError> {
        DagPlanner::validate(snapshot).map_err(VerificationTierError::Planner)?;
        let dominators =
            DominatorTree::analyze(snapshot).map_err(VerificationTierError::Dominators)?;

        let ordered_node_ids: Vec<NodeId> = snapshot
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect();
        let node_id_set: BTreeSet<NodeId> = ordered_node_ids.iter().cloned().collect();
        let total_nodes = ordered_node_ids.len();

        let side_effect_nodes: BTreeSet<NodeId> =
            input.side_effect_node_ids.iter().cloned().collect();
        for node_id in &side_effect_nodes {
            if !node_id_set.contains(node_id) {
                return Err(VerificationTierError::UnknownSideEffectNode {
                    node_id: node_id.clone(),
                });
            }
        }

        let outgoing = build_outgoing(snapshot);
        let incoming = build_incoming(snapshot);
        let topo = DagPlanner::plan(snapshot)
            .map_err(VerificationTierError::Planner)?
            .ordered_node_ids;

        let longest_from_root = longest_distance_from_roots(&topo, &incoming);
        let longest_to_sink = longest_distance_to_sinks(&topo, &outgoing);
        let max_path_length = ordered_node_ids
            .iter()
            .map(|node_id| {
                longest_from_root.get(node_id).copied().unwrap_or(0)
                    + longest_to_sink.get(node_id).copied().unwrap_or(0)
            })
            .max()
            .unwrap_or(0);

        let critical_path_node_ids: Vec<NodeId> = topo
            .iter()
            .filter(|node_id| {
                longest_from_root.get(*node_id).copied().unwrap_or(0)
                    + longest_to_sink.get(*node_id).copied().unwrap_or(0)
                    == max_path_length
            })
            .cloned()
            .collect();
        let critical_path_set: BTreeSet<NodeId> = critical_path_node_ids.iter().cloned().collect();

        let assignments = ordered_node_ids
            .iter()
            .map(|node_id| {
                let dominated_count = dominators
                    .dominators
                    .iter()
                    .filter(|(other_node_id, dominating_set)| {
                        *other_node_id != node_id && dominating_set.contains(node_id)
                    })
                    .count();
                let is_on_critical_path = critical_path_set.contains(node_id);
                let has_side_effects = side_effect_nodes.contains(node_id);
                let tier = assign_tier(
                    dominated_count,
                    total_nodes,
                    is_on_critical_path,
                    has_side_effects,
                );

                NodeTierAssignment {
                    node_id: node_id.clone(),
                    tier,
                    dominated_count,
                    is_on_critical_path,
                    has_side_effects,
                }
            })
            .collect();

        Ok(VerificationTierAnalysis {
            critical_path_node_ids,
            assignments,
        })
    }
}

fn assign_tier(
    dominated_count: usize,
    total_nodes: usize,
    is_on_critical_path: bool,
    has_side_effects: bool,
) -> VerificationTier {
    let downstream_nodes = total_nodes.saturating_sub(1);
    let dominates_many = dominated_count > 0 && dominated_count * 2 >= downstream_nodes.max(1);

    let mut score = 0usize;
    if dominated_count > 0 {
        score += 1;
    }
    if is_on_critical_path {
        score += 1;
    }
    if has_side_effects {
        score += 1;
    }
    if dominates_many {
        score += 1;
    }
    if has_side_effects {
        score = score.max(2);
    }

    match score {
        0 => VerificationTier::Tier0,
        1 => VerificationTier::Tier1,
        2 => VerificationTier::Tier2,
        _ => VerificationTier::Tier3,
    }
}

fn build_outgoing(snapshot: &GraphSnapshot) -> BTreeMap<NodeId, Vec<NodeId>> {
    let mut outgoing: BTreeMap<NodeId, Vec<NodeId>> = snapshot
        .nodes
        .iter()
        .map(|node| (node.node.id.clone(), Vec::new()))
        .collect();

    for edge in &snapshot.dependency_edges {
        outgoing
            .get_mut(&edge.from)
            .expect("validated node should exist")
            .push(edge.to.clone());
    }

    for children in outgoing.values_mut() {
        children.sort();
    }

    outgoing
}

fn build_incoming(snapshot: &GraphSnapshot) -> BTreeMap<NodeId, Vec<NodeId>> {
    let mut incoming: BTreeMap<NodeId, Vec<NodeId>> = snapshot
        .nodes
        .iter()
        .map(|node| (node.node.id.clone(), Vec::new()))
        .collect();

    for edge in &snapshot.dependency_edges {
        incoming
            .get_mut(&edge.to)
            .expect("validated node should exist")
            .push(edge.from.clone());
    }

    for parents in incoming.values_mut() {
        parents.sort();
    }

    incoming
}

fn longest_distance_from_roots(
    topo: &[NodeId],
    incoming: &BTreeMap<NodeId, Vec<NodeId>>,
) -> BTreeMap<NodeId, usize> {
    let mut distances = BTreeMap::new();

    for node_id in topo {
        let distance = incoming
            .get(node_id)
            .expect("validated node should exist")
            .iter()
            .map(|parent| distances.get(parent).copied().unwrap_or(0) + 1)
            .max()
            .unwrap_or(0);
        distances.insert(node_id.clone(), distance);
    }

    distances
}

fn longest_distance_to_sinks(
    topo: &[NodeId],
    outgoing: &BTreeMap<NodeId, Vec<NodeId>>,
) -> BTreeMap<NodeId, usize> {
    let mut distances = BTreeMap::new();

    for node_id in topo.iter().rev() {
        let distance = outgoing
            .get(node_id)
            .expect("validated node should exist")
            .iter()
            .map(|child| distances.get(child).copied().unwrap_or(0) + 1)
            .max()
            .unwrap_or(0);
        distances.insert(node_id.clone(), distance);
    }

    distances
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
    fn tier_assignment_matches_expected_values_for_sample_graph() {
        let analysis = VerificationTierAssigner::analyze(
            &sample_snapshot(),
            &VerificationTierInput {
                side_effect_node_ids: vec![NodeId("node.notify".into())],
            },
        )
        .unwrap();

        assert_eq!(
            analysis.critical_path_node_ids,
            vec![
                NodeId("node.discovery".into()),
                NodeId("node.mapping".into()),
                NodeId("node.restructure".into()),
                NodeId("node.module_transform".into()),
                NodeId("node.integration".into()),
                NodeId("node.parity_gate".into()),
            ]
        );
        assert_eq!(
            analysis.assignments,
            vec![
                NodeTierAssignment {
                    node_id: NodeId("node.discovery".into()),
                    tier: VerificationTier::Tier3,
                    dominated_count: 6,
                    is_on_critical_path: true,
                    has_side_effects: false,
                },
                NodeTierAssignment {
                    node_id: NodeId("node.mapping".into()),
                    tier: VerificationTier::Tier3,
                    dominated_count: 4,
                    is_on_critical_path: true,
                    has_side_effects: false,
                },
                NodeTierAssignment {
                    node_id: NodeId("node.restructure".into()),
                    tier: VerificationTier::Tier3,
                    dominated_count: 3,
                    is_on_critical_path: true,
                    has_side_effects: false,
                },
                NodeTierAssignment {
                    node_id: NodeId("node.module_transform".into()),
                    tier: VerificationTier::Tier2,
                    dominated_count: 2,
                    is_on_critical_path: true,
                    has_side_effects: false,
                },
                NodeTierAssignment {
                    node_id: NodeId("node.notify".into()),
                    tier: VerificationTier::Tier2,
                    dominated_count: 0,
                    is_on_critical_path: false,
                    has_side_effects: true,
                },
                NodeTierAssignment {
                    node_id: NodeId("node.integration".into()),
                    tier: VerificationTier::Tier2,
                    dominated_count: 1,
                    is_on_critical_path: true,
                    has_side_effects: false,
                },
                NodeTierAssignment {
                    node_id: NodeId("node.parity_gate".into()),
                    tier: VerificationTier::Tier1,
                    dominated_count: 0,
                    is_on_critical_path: true,
                    has_side_effects: false,
                },
            ]
        );
    }

    #[test]
    fn tier_assignment_rejects_unknown_side_effect_annotations() {
        let error = VerificationTierAssigner::analyze(
            &sample_snapshot(),
            &VerificationTierInput {
                side_effect_node_ids: vec![NodeId("node.unknown".into())],
            },
        )
        .unwrap_err();

        assert_eq!(
            error,
            VerificationTierError::UnknownSideEffectNode {
                node_id: NodeId("node.unknown".into()),
            }
        );
    }

    #[test]
    fn tier_assignment_rejects_cycles() {
        let mut snapshot = sample_snapshot();
        snapshot.dependency_edges.push(
            DependencyEdge::new(
                EdgeId("edge.parity.mapping".into()),
                NodeId("node.parity_gate".into()),
                NodeId("node.mapping".into()),
            )
            .unwrap(),
        );

        let error = VerificationTierAssigner::analyze(&snapshot, &VerificationTierInput::default())
            .unwrap_err();

        assert!(matches!(
            error,
            VerificationTierError::Planner(DagPlannerError::CycleDetected { .. })
        ));
    }

    fn sample_snapshot() -> GraphSnapshot {
        GraphSnapshot {
            nodes: vec![
                node("node.discovery", "Discovery", WorkflowPhase::Discovery),
                node("node.mapping", "Mapping", WorkflowPhase::Mapping),
                node(
                    "node.restructure",
                    "Restructure",
                    WorkflowPhase::Restructure,
                ),
                node(
                    "node.module_transform",
                    "Module transform",
                    WorkflowPhase::ModuleTransform,
                ),
                node("node.notify", "Notify", WorkflowPhase::Integration),
                node(
                    "node.integration",
                    "Integration",
                    WorkflowPhase::Integration,
                ),
                node("node.parity_gate", "Parity gate", WorkflowPhase::ParityGate),
            ],
            dependency_edges: vec![
                DependencyEdge::new(
                    EdgeId("edge.discovery.mapping".into()),
                    NodeId("node.discovery".into()),
                    NodeId("node.mapping".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.mapping.restructure".into()),
                    NodeId("node.mapping".into()),
                    NodeId("node.restructure".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.restructure.module_transform".into()),
                    NodeId("node.restructure".into()),
                    NodeId("node.module_transform".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.module_transform.integration".into()),
                    NodeId("node.module_transform".into()),
                    NodeId("node.integration".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.integration.parity_gate".into()),
                    NodeId("node.integration".into()),
                    NodeId("node.parity_gate".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.discovery.notify".into()),
                    NodeId("node.discovery".into()),
                    NodeId("node.notify".into()),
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
