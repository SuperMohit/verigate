use std::collections::{BTreeMap, BTreeSet};

use verigate_core::{GraphSnapshot, GraphValidationError, NodeId};

/// Result of dominator analysis for a workflow DAG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DominatorAnalysis {
    pub roots: Vec<NodeId>,
    pub dominators: BTreeMap<NodeId, BTreeSet<NodeId>>,
    pub immediate_dominators: BTreeMap<NodeId, Option<NodeId>>,
}

/// Dominator analysis failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DominatorError {
    Graph(GraphValidationError),
    CycleDetected,
}

impl std::fmt::Display for DominatorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Graph(error) => write!(f, "graph validation failed: {}", error),
            Self::CycleDetected => write!(f, "dominator analysis requires an acyclic graph"),
        }
    }
}

impl std::error::Error for DominatorError {}

/// Iterative dominator analysis over a validated DAG.
#[derive(Debug, Default)]
pub struct DominatorTree;

impl DominatorTree {
    pub fn analyze(snapshot: &GraphSnapshot) -> Result<DominatorAnalysis, DominatorError> {
        snapshot.validate().map_err(DominatorError::Graph)?;

        let node_ids: Vec<NodeId> = snapshot
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect();
        let all_nodes: BTreeSet<NodeId> = node_ids.iter().cloned().collect();

        let mut predecessors: BTreeMap<NodeId, BTreeSet<NodeId>> = node_ids
            .iter()
            .cloned()
            .map(|id| (id, BTreeSet::new()))
            .collect();
        let mut incoming_count: BTreeMap<NodeId, usize> =
            node_ids.iter().cloned().map(|id| (id, 0usize)).collect();

        for edge in &snapshot.dependency_edges {
            let from = edge.from.clone();
            let to = edge.to.clone();
            predecessors
                .get_mut(&to)
                .expect("validated node should exist")
                .insert(from);
            *incoming_count
                .get_mut(&to)
                .expect("validated node should exist") += 1;
        }

        let roots: Vec<NodeId> = incoming_count
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(id, _)| id.clone())
            .collect();

        let topo = topological_order(snapshot)?;
        let topo_set: BTreeSet<NodeId> = topo.iter().cloned().collect();
        if topo_set.len() != all_nodes.len() {
            return Err(DominatorError::CycleDetected);
        }

        let mut dominators: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
        for node_id in &node_ids {
            if roots.contains(node_id) {
                dominators.insert(node_id.clone(), BTreeSet::from([node_id.clone()]));
            } else {
                dominators.insert(node_id.clone(), all_nodes.clone());
            }
        }

        let mut changed = true;
        while changed {
            changed = false;

            for node_id in topo.iter().filter(|node_id| !roots.contains(node_id)) {
                let preds = predecessors
                    .get(node_id)
                    .expect("validated node should exist");

                let mut new_set = preds
                    .iter()
                    .map(|pred| {
                        dominators
                            .get(pred)
                            .expect("predecessor should already have dominators")
                            .clone()
                    })
                    .reduce(|acc, set| acc.intersection(&set).cloned().collect())
                    .unwrap_or_default();
                new_set.insert(node_id.clone());

                let entry = dominators
                    .get_mut(node_id)
                    .expect("validated node should exist");
                if *entry != new_set {
                    *entry = new_set;
                    changed = true;
                }
            }
        }

        let mut immediate_dominators = BTreeMap::new();
        for node_id in &node_ids {
            if roots.contains(node_id) {
                immediate_dominators.insert(node_id.clone(), None);
                continue;
            }

            let strict_dominators: Vec<NodeId> = dominators
                .get(node_id)
                .expect("validated node should exist")
                .iter()
                .filter(|dom| *dom != node_id)
                .cloned()
                .collect();

            let idom = strict_dominators.iter().find(|candidate| {
                strict_dominators
                    .iter()
                    .filter(|other| *other != *candidate)
                    .all(|other| {
                        !dominators
                            .get(other)
                            .expect("validated node should exist")
                            .contains(*candidate)
                    })
            });

            immediate_dominators.insert(node_id.clone(), idom.cloned());
        }

        Ok(DominatorAnalysis {
            roots,
            dominators,
            immediate_dominators,
        })
    }
}

fn topological_order(snapshot: &GraphSnapshot) -> Result<Vec<NodeId>, DominatorError> {
    let mut incoming_count: BTreeMap<NodeId, usize> = snapshot
        .nodes
        .iter()
        .map(|node| (node.node.id.clone(), 0usize))
        .collect();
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
        *incoming_count
            .get_mut(&edge.to)
            .expect("validated node should exist") += 1;
    }

    let mut ready: BTreeSet<NodeId> = incoming_count
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(node_id, _)| node_id.clone())
        .collect();
    let mut ordered = Vec::new();

    while let Some(node_id) = ready.pop_first() {
        ordered.push(node_id.clone());

        if let Some(children) = outgoing.get(&node_id) {
            for child in children {
                let count = incoming_count
                    .get_mut(child)
                    .expect("validated node should exist");
                *count -= 1;
                if *count == 0 {
                    ready.insert(child.clone());
                }
            }
        }
    }

    if ordered.len() != snapshot.nodes.len() {
        return Err(DominatorError::CycleDetected);
    }

    Ok(ordered)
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
    fn dominator_analysis_identifies_roots_and_immediate_dominators() {
        let analysis = DominatorTree::analyze(&sample_snapshot()).unwrap();

        assert_eq!(analysis.roots, vec![NodeId("node.discovery".into())]);
        assert_eq!(
            analysis
                .immediate_dominators
                .get(&NodeId("node.discovery".into())),
            Some(&None)
        );
        assert_eq!(
            analysis
                .immediate_dominators
                .get(&NodeId("node.mapping".into())),
            Some(&Some(NodeId("node.discovery".into())))
        );
        assert_eq!(
            analysis
                .immediate_dominators
                .get(&NodeId("node.integration".into())),
            Some(&Some(NodeId("node.discovery".into())))
        );
    }

    #[test]
    fn dominator_sets_capture_fork_join_structure() {
        let analysis = DominatorTree::analyze(&sample_snapshot()).unwrap();

        assert_eq!(
            analysis.dominators.get(&NodeId("node.discovery".into())),
            Some(&BTreeSet::from([NodeId("node.discovery".into())]))
        );
        assert_eq!(
            analysis.dominators.get(&NodeId("node.mapping".into())),
            Some(&BTreeSet::from([
                NodeId("node.discovery".into()),
                NodeId("node.mapping".into())
            ]))
        );
        assert_eq!(
            analysis.dominators.get(&NodeId("node.integration".into())),
            Some(&BTreeSet::from([
                NodeId("node.discovery".into()),
                NodeId("node.integration".into())
            ]))
        );
    }

    fn sample_snapshot() -> GraphSnapshot {
        GraphSnapshot {
            nodes: vec![
                node("node.discovery", "Discovery", WorkflowPhase::Discovery),
                node("node.mapping", "Mapping", WorkflowPhase::Mapping),
                node("node.dependency", "Dependency", WorkflowPhase::Mapping),
                node(
                    "node.integration",
                    "Integration",
                    WorkflowPhase::Integration,
                ),
            ],
            dependency_edges: vec![
                DependencyEdge::new(
                    EdgeId("edge.discovery.mapping".into()),
                    NodeId("node.discovery".into()),
                    NodeId("node.mapping".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.discovery.dependency".into()),
                    NodeId("node.discovery".into()),
                    NodeId("node.dependency".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.mapping.integration".into()),
                    NodeId("node.mapping".into()),
                    NodeId("node.integration".into()),
                )
                .unwrap(),
                DependencyEdge::new(
                    EdgeId("edge.dependency.integration".into()),
                    NodeId("node.dependency".into()),
                    NodeId("node.integration".into()),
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
