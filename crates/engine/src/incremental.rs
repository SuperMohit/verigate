use std::collections::BTreeMap;

use verigate_core::{ArtifactId, GraphSnapshot, NodeExecutionStatus, NodeId, WorkflowGraphNode};

use crate::{DagPlanner, DagPlannerError, NodeHash, NodeHashInput, RunSnapshot};

/// Deterministic incremental execution plan derived from a prior run snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncrementalExecutionPlan {
    pub reverify_node_ids: Vec<NodeId>,
    pub reused_node_ids: Vec<NodeId>,
    pub node_decisions: Vec<IncrementalNodeDecision>,
}

/// Per-node decision produced by the incremental planner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncrementalNodeDecision {
    pub node_id: NodeId,
    pub current_hash: NodeHash,
    pub action: IncrementalNodeAction,
    pub reason: IncrementalNodeReason,
}

/// Action the engine should take for a node in the next run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncrementalNodeAction {
    Reverify,
    Reuse,
}

/// Deterministic explanation for why a node must rerun or can be reused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncrementalNodeReason {
    NewNode,
    MissingPreviousHash,
    HashChanged {
        previous_hash: String,
        current_hash: String,
    },
    PreviouslyUnsuccessful {
        status: NodeExecutionStatus,
    },
    UpstreamInvalidated {
        upstream_node_id: NodeId,
    },
    Unchanged,
}

/// Incremental planner that re-runs only changed or downstream-invalidated nodes.
#[derive(Debug, Default)]
pub struct IncrementalReverificationPlanner;

impl IncrementalReverificationPlanner {
    pub fn new() -> Self {
        Self
    }

    pub fn plan(
        snapshot: &GraphSnapshot,
        previous_run: &RunSnapshot,
    ) -> Result<IncrementalExecutionPlan, IncrementalReverificationError> {
        let ordered_node_ids = DagPlanner::plan(snapshot)
            .map_err(IncrementalReverificationError::Planner)?
            .ordered_node_ids;

        let node_by_id: BTreeMap<&str, &WorkflowGraphNode> = snapshot
            .nodes
            .iter()
            .map(|node| (node.node.id.0.as_str(), node))
            .collect();
        let artifact_hash_by_id: BTreeMap<&str, &str> = snapshot
            .artifacts
            .iter()
            .map(|artifact| (artifact.id.0.as_str(), artifact.content_hash.as_str()))
            .collect();
        let prior_state_by_id: BTreeMap<&str, _> = previous_run
            .node_states
            .iter()
            .map(|state| (state.node_id.0.as_str(), state))
            .collect();

        let mut parents_by_node: BTreeMap<&str, Vec<&str>> = snapshot
            .nodes
            .iter()
            .map(|node| (node.node.id.0.as_str(), Vec::new()))
            .collect();
        for edge in &snapshot.dependency_edges {
            parents_by_node
                .get_mut(edge.to.0.as_str())
                .expect("validated graph contains dependency target")
                .push(edge.from.0.as_str());
        }
        for parents in parents_by_node.values_mut() {
            parents.sort_unstable();
        }

        let mut current_hashes: BTreeMap<&str, NodeHash> = BTreeMap::new();
        let mut decisions = Vec::with_capacity(ordered_node_ids.len());

        for node_id in ordered_node_ids {
            let node = node_by_id
                .get(node_id.0.as_str())
                .expect("planned node exists in validated snapshot");
            let parent_ids = parents_by_node
                .get(node_id.0.as_str())
                .expect("planned node has parent list");
            let parent_hashes = parent_ids
                .iter()
                .map(|parent_id| {
                    current_hashes
                        .get(parent_id)
                        .cloned()
                        .expect("parent nodes are hashed before dependents")
                })
                .collect();
            let (artifact_id, artifact_hash) =
                aggregate_output_artifacts(node, &artifact_hash_by_id)?;
            let current_hash = NodeHashInput {
                node_id: node.node.id.clone(),
                parent_hashes,
                artifact_id,
                artifact_hash,
                node_version: node.node.version.clone(),
            }
            .compute();

            let decision = if let Some(parent_id) = parent_ids.iter().find(|parent_id| {
                decisions.iter().any(|decision: &IncrementalNodeDecision| {
                    decision.node_id.0.as_str() == **parent_id
                        && decision.action == IncrementalNodeAction::Reverify
                })
            }) {
                IncrementalNodeDecision {
                    node_id: node.node.id.clone(),
                    current_hash: current_hash.clone(),
                    action: IncrementalNodeAction::Reverify,
                    reason: IncrementalNodeReason::UpstreamInvalidated {
                        upstream_node_id: NodeId((*parent_id).to_owned()),
                    },
                }
            } else if let Some(previous_state) = prior_state_by_id.get(node.node.id.0.as_str()) {
                match previous_state.status {
                    NodeExecutionStatus::Succeeded => match previous_state.output_hash.as_deref() {
                        Some(previous_hash) if previous_hash == current_hash.0 => {
                            IncrementalNodeDecision {
                                node_id: node.node.id.clone(),
                                current_hash: current_hash.clone(),
                                action: IncrementalNodeAction::Reuse,
                                reason: IncrementalNodeReason::Unchanged,
                            }
                        }
                        Some(previous_hash) => IncrementalNodeDecision {
                            node_id: node.node.id.clone(),
                            current_hash: current_hash.clone(),
                            action: IncrementalNodeAction::Reverify,
                            reason: IncrementalNodeReason::HashChanged {
                                previous_hash: previous_hash.to_owned(),
                                current_hash: current_hash.0.clone(),
                            },
                        },
                        None => IncrementalNodeDecision {
                            node_id: node.node.id.clone(),
                            current_hash: current_hash.clone(),
                            action: IncrementalNodeAction::Reverify,
                            reason: IncrementalNodeReason::MissingPreviousHash,
                        },
                    },
                    status => IncrementalNodeDecision {
                        node_id: node.node.id.clone(),
                        current_hash: current_hash.clone(),
                        action: IncrementalNodeAction::Reverify,
                        reason: IncrementalNodeReason::PreviouslyUnsuccessful { status },
                    },
                }
            } else {
                IncrementalNodeDecision {
                    node_id: node.node.id.clone(),
                    current_hash: current_hash.clone(),
                    action: IncrementalNodeAction::Reverify,
                    reason: IncrementalNodeReason::NewNode,
                }
            };

            current_hashes.insert(node.node.id.0.as_str(), current_hash);
            decisions.push(decision);
        }

        let reverify_node_ids = decisions
            .iter()
            .filter(|decision| decision.action == IncrementalNodeAction::Reverify)
            .map(|decision| decision.node_id.clone())
            .collect();
        let reused_node_ids = decisions
            .iter()
            .filter(|decision| decision.action == IncrementalNodeAction::Reuse)
            .map(|decision| decision.node_id.clone())
            .collect();

        Ok(IncrementalExecutionPlan {
            reverify_node_ids,
            reused_node_ids,
            node_decisions: decisions,
        })
    }
}

/// Incremental planning failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncrementalReverificationError {
    Planner(DagPlannerError),
    MissingArtifactHash {
        node_id: String,
        artifact_id: String,
    },
}

impl std::fmt::Display for IncrementalReverificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Planner(error) => write!(f, "incremental planning failed: {}", error),
            Self::MissingArtifactHash {
                node_id,
                artifact_id,
            } => write!(
                f,
                "node '{}' references missing output artifact '{}'",
                node_id, artifact_id
            ),
        }
    }
}

impl std::error::Error for IncrementalReverificationError {}

fn aggregate_output_artifacts(
    node: &WorkflowGraphNode,
    artifact_hash_by_id: &BTreeMap<&str, &str>,
) -> Result<(Option<ArtifactId>, Option<String>), IncrementalReverificationError> {
    if node.output_artifact_ids.is_empty() {
        return Ok((None, None));
    }

    let mut pairs = Vec::with_capacity(node.output_artifact_ids.len());
    for artifact_id in &node.output_artifact_ids {
        let artifact_hash = artifact_hash_by_id
            .get(artifact_id.0.as_str())
            .ok_or_else(|| IncrementalReverificationError::MissingArtifactHash {
                node_id: node.node.id.0.clone(),
                artifact_id: artifact_id.0.clone(),
            })?;
        pairs.push((artifact_id.0.as_str(), *artifact_hash));
    }
    pairs.sort_unstable();

    let combined_ids = pairs
        .iter()
        .map(|(artifact_id, _)| *artifact_id)
        .collect::<Vec<_>>()
        .join("|");
    let combined_hashes = pairs
        .iter()
        .map(|(artifact_id, artifact_hash)| format!("{}={}", artifact_id, artifact_hash))
        .collect::<Vec<_>>()
        .join("|");

    Ok((
        Some(ArtifactId(combined_ids)),
        Some(format!("sha256:{}", combined_hashes)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::{
        ArtifactKind, ArtifactRef, DependencyEdge, EdgeId, GateDefinition, GateId, GateSeverity,
        GateStatus, LineageDirection, LineageEdge, NodeKind, PipelineRun, RunId, RunStatus,
        WorkflowNode, WorkflowPhase,
    };

    use crate::{GateRunState, MaterializedArtifact, NodeRunState};

    #[test]
    fn planner_reuses_unchanged_subgraphs() {
        let snapshot = sample_snapshot();
        let previous_run = sample_run_snapshot(&snapshot);

        let plan = IncrementalReverificationPlanner::plan(&snapshot, &previous_run).unwrap();

        assert!(plan.reverify_node_ids.is_empty());
        assert_eq!(
            plan.reused_node_ids,
            vec![
                NodeId("node.discovery".into()),
                NodeId("node.mapping".into()),
                NodeId("node.integration".into()),
            ]
        );
        assert!(plan
            .node_decisions
            .iter()
            .all(|decision| decision.reason == IncrementalNodeReason::Unchanged));
    }

    #[test]
    fn planner_invalidates_downstream_closure_of_changed_node() {
        let mut snapshot = sample_snapshot();
        snapshot.artifacts[0].content_hash = "sha256:discovery-v2".into();
        let previous_run = sample_run_snapshot(&sample_snapshot());
        let previous_discovery_hash = previous_run.node_states[0].output_hash.clone().unwrap();

        let plan = IncrementalReverificationPlanner::plan(&snapshot, &previous_run).unwrap();

        assert_eq!(
            plan.reverify_node_ids,
            vec![
                NodeId("node.discovery".into()),
                NodeId("node.mapping".into()),
                NodeId("node.integration".into()),
            ]
        );
        assert_eq!(
            plan.node_decisions[0].reason,
            IncrementalNodeReason::HashChanged {
                previous_hash: previous_discovery_hash,
                current_hash: plan.node_decisions[0].current_hash.0.clone(),
            }
        );
        assert_eq!(
            plan.node_decisions[1].reason,
            IncrementalNodeReason::UpstreamInvalidated {
                upstream_node_id: NodeId("node.discovery".into()),
            }
        );
        assert_eq!(
            plan.node_decisions[2].reason,
            IncrementalNodeReason::UpstreamInvalidated {
                upstream_node_id: NodeId("node.mapping".into()),
            }
        );
    }

    #[test]
    fn planner_retries_previous_failures_without_invalidating_parallel_roots() {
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

        let mut previous_run = sample_run_snapshot(&snapshot);
        previous_run.node_states[1].status = NodeExecutionStatus::Failed;

        let plan = IncrementalReverificationPlanner::plan(&snapshot, &previous_run).unwrap();

        assert_eq!(
            plan.reverify_node_ids,
            vec![
                NodeId("node.mapping".into()),
                NodeId("node.integration".into()),
            ]
        );
        assert_eq!(
            plan.reused_node_ids,
            vec![NodeId("node.audit".into()), NodeId("node.discovery".into()),]
        );
    }

    fn sample_run_snapshot(snapshot: &GraphSnapshot) -> RunSnapshot {
        let node_hashes = compute_hashes(snapshot);

        RunSnapshot {
            run: PipelineRun {
                id: RunId("run-001".into()),
                pipeline_name: "sample-pipeline".into(),
                status: RunStatus::Succeeded,
                started_at: Some("2026-04-03T12:00:00Z".into()),
                finished_at: Some("2026-04-03T12:01:00Z".into()),
                root_node_id: Some(NodeId("node.discovery".into())),
            },
            node_states: snapshot
                .nodes
                .iter()
                .map(|node| NodeRunState {
                    node_id: node.node.id.clone(),
                    status: NodeExecutionStatus::Succeeded,
                    output_artifact_id: node.output_artifact_ids.first().cloned(),
                    output_hash: Some(
                        node_hashes
                            .get(node.node.id.0.as_str())
                            .expect("sample node hash exists")
                            .0
                            .clone(),
                    ),
                })
                .collect(),
            gate_states: vec![GateRunState {
                gate_id: GateId("gate.discovery.schema".into()),
                status: GateStatus::Passed,
                evidence_artifact_id: Some(ArtifactId("artifact.discovery".into())),
                message: None,
            }],
            artifacts: snapshot
                .artifacts
                .iter()
                .map(|artifact| MaterializedArtifact {
                    artifact_id: artifact.id.clone(),
                    storage_uri: artifact.uri.clone(),
                    content_hash: artifact.content_hash.clone(),
                })
                .collect(),
        }
    }

    fn compute_hashes(snapshot: &GraphSnapshot) -> BTreeMap<&str, NodeHash> {
        let ordered_node_ids = DagPlanner::plan(snapshot).unwrap().ordered_node_ids;
        let node_by_id: BTreeMap<&str, &WorkflowGraphNode> = snapshot
            .nodes
            .iter()
            .map(|node| (node.node.id.0.as_str(), node))
            .collect();
        let artifact_hash_by_id: BTreeMap<&str, &str> = snapshot
            .artifacts
            .iter()
            .map(|artifact| (artifact.id.0.as_str(), artifact.content_hash.as_str()))
            .collect();
        let mut parents_by_node: BTreeMap<&str, Vec<&str>> = snapshot
            .nodes
            .iter()
            .map(|node| (node.node.id.0.as_str(), Vec::new()))
            .collect();
        for edge in &snapshot.dependency_edges {
            parents_by_node
                .get_mut(edge.to.0.as_str())
                .unwrap()
                .push(edge.from.0.as_str());
        }
        for parents in parents_by_node.values_mut() {
            parents.sort_unstable();
        }

        let mut hashes: BTreeMap<&str, NodeHash> = BTreeMap::new();
        for node_id in ordered_node_ids {
            let node = node_by_id.get(node_id.0.as_str()).unwrap();
            let parent_hashes = parents_by_node
                .get(node_id.0.as_str())
                .unwrap()
                .iter()
                .map(|parent_id| hashes.get(parent_id).unwrap().clone())
                .collect();
            let (artifact_id, artifact_hash) =
                aggregate_output_artifacts(node, &artifact_hash_by_id).unwrap();
            let hash = NodeHashInput {
                node_id: node.node.id.clone(),
                parent_hashes,
                artifact_id,
                artifact_hash,
                node_version: node.node.version.clone(),
            }
            .compute();
            hashes.insert(node.node.id.0.as_str(), hash);
        }

        hashes
    }

    fn sample_snapshot() -> GraphSnapshot {
        GraphSnapshot {
            nodes: vec![
                WorkflowGraphNode {
                    node: WorkflowNode {
                        id: NodeId("node.discovery".into()),
                        name: "Discovery".into(),
                        phase: WorkflowPhase::Discovery,
                        kind: NodeKind::Discovery,
                        status: NodeExecutionStatus::Pending,
                        version: "v1".into(),
                    },
                    input_artifact_ids: vec![],
                    output_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
                    gate_ids: vec![GateId("gate.discovery.schema".into())],
                },
                WorkflowGraphNode {
                    node: WorkflowNode {
                        id: NodeId("node.mapping".into()),
                        name: "Mapping".into(),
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
                        name: "Integration".into(),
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
