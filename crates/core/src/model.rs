use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ArtifactId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EdgeId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GateId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RunId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkflowPhase {
    Discovery,
    SchemaTranslation,
    Mapping,
    Restructure,
    ModuleTransform,
    Integration,
    SecurityAudit,
    ParityGate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NodeKind {
    Task,
    Gate,
    Discovery,
    Transform,
    Integration,
    Verification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ArtifactKind {
    CanonicalJson,
    Report,
    Log,
    Snapshot,
    Manifest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EdgeKind {
    Dependency,
    Lineage,
    GateDependency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GateSeverity {
    Info,
    Warning,
    Error,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerificationTier {
    Tier0,
    Tier1,
    Tier2,
    Tier3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GateStatus {
    Pending,
    Passed,
    Warning,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NodeExecutionStatus {
    Pending,
    Ready,
    Running,
    Succeeded,
    Failed,
    Skipped,
    Cancelled,
}

impl NodeExecutionStatus {
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Pending, Self::Ready)
                | (Self::Pending, Self::Cancelled)
                | (Self::Ready, Self::Running)
                | (Self::Ready, Self::Skipped)
                | (Self::Ready, Self::Cancelled)
                | (Self::Running, Self::Succeeded)
                | (Self::Running, Self::Failed)
                | (Self::Running, Self::Cancelled)
        )
    }

    pub fn transition_to(self, next: Self) -> Result<Self, StatusTransitionError> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(StatusTransitionError::new(
                "node_execution_status",
                self.as_str(),
                next.as_str(),
            ))
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Ready => "READY",
            Self::Running => "RUNNING",
            Self::Succeeded => "SUCCEEDED",
            Self::Failed => "FAILED",
            Self::Skipped => "SKIPPED",
            Self::Cancelled => "CANCELLED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RunStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl RunStatus {
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Pending, Self::Running)
                | (Self::Pending, Self::Cancelled)
                | (Self::Running, Self::Succeeded)
                | (Self::Running, Self::Failed)
                | (Self::Running, Self::Cancelled)
        )
    }

    pub fn transition_to(self, next: Self) -> Result<Self, StatusTransitionError> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(StatusTransitionError::new(
                "run_status",
                self.as_str(),
                next.as_str(),
            ))
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Running => "RUNNING",
            Self::Succeeded => "SUCCEEDED",
            Self::Failed => "FAILED",
            Self::Cancelled => "CANCELLED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: NodeId,
    pub name: String,
    pub phase: WorkflowPhase,
    pub kind: NodeKind,
    pub status: NodeExecutionStatus,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRef {
    pub id: ArtifactId,
    pub kind: ArtifactKind,
    pub uri: String,
    pub content_hash: String,
    pub schema_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowEdge {
    pub id: EdgeId,
    pub from: NodeId,
    pub to: NodeId,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateDefinition {
    pub id: GateId,
    pub node_id: NodeId,
    pub name: String,
    pub severity: GateSeverity,
    pub status: GateStatus,
    pub evidence_artifact_ids: Vec<ArtifactId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineRun {
    pub id: RunId,
    pub pipeline_name: String,
    pub status: RunStatus,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub root_node_id: Option<NodeId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusTransitionError {
    pub status_type: &'static str,
    pub from: &'static str,
    pub to: &'static str,
}

impl StatusTransitionError {
    fn new(status_type: &'static str, from: &'static str, to: &'static str) -> Self {
        Self {
            status_type,
            from,
            to,
        }
    }
}

impl std::fmt::Display for StatusTransitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "invalid {} transition: {} -> {}",
            self.status_type, self.from, self.to
        )
    }
}

impl std::error::Error for StatusTransitionError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_node_round_trips_through_json() {
        let node = WorkflowNode {
            id: NodeId("node.discovery".into()),
            name: "Codebase discovery".into(),
            phase: WorkflowPhase::Discovery,
            kind: NodeKind::Discovery,
            status: NodeExecutionStatus::Ready,
            version: "v1".into(),
        };

        let json = serde_json::to_string(&node).unwrap();
        let decoded: WorkflowNode = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, node);
        assert!(json.contains("\"phase\":\"DISCOVERY\""));
    }

    #[test]
    fn pipeline_run_round_trips_through_json() {
        let run = PipelineRun {
            id: RunId("run-001".into()),
            pipeline_name: "sample-pipeline".into(),
            status: RunStatus::Running,
            started_at: Some("2026-04-03T12:00:00Z".into()),
            finished_at: None,
            root_node_id: Some(NodeId("node.discovery".into())),
        };

        let json = serde_json::to_string(&run).unwrap();
        let decoded: PipelineRun = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, run);
        assert!(json.contains("\"status\":\"RUNNING\""));
    }

    #[test]
    fn verification_tier_round_trips_through_json() {
        let tier = VerificationTier::Tier3;

        let json = serde_json::to_string(&tier).unwrap();
        let decoded: VerificationTier = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, tier);
        assert_eq!(json, "\"TIER3\"");
    }

    #[test]
    fn run_status_transitions_allow_forward_progress() {
        assert_eq!(
            RunStatus::Pending.transition_to(RunStatus::Running),
            Ok(RunStatus::Running)
        );
        assert_eq!(
            RunStatus::Running.transition_to(RunStatus::Succeeded),
            Ok(RunStatus::Succeeded)
        );
    }

    #[test]
    fn run_status_transitions_reject_invalid_backwards_moves() {
        let error = RunStatus::Succeeded
            .transition_to(RunStatus::Running)
            .unwrap_err();

        assert_eq!(
            error,
            StatusTransitionError {
                status_type: "run_status",
                from: "SUCCEEDED",
                to: "RUNNING",
            }
        );
    }

    #[test]
    fn node_execution_status_transitions_cover_terminal_outcomes() {
        assert_eq!(
            NodeExecutionStatus::Pending.transition_to(NodeExecutionStatus::Ready),
            Ok(NodeExecutionStatus::Ready)
        );
        assert_eq!(
            NodeExecutionStatus::Ready.transition_to(NodeExecutionStatus::Running),
            Ok(NodeExecutionStatus::Running)
        );
        assert_eq!(
            NodeExecutionStatus::Running.transition_to(NodeExecutionStatus::Succeeded),
            Ok(NodeExecutionStatus::Succeeded)
        );
    }

    #[test]
    fn node_execution_status_transitions_reject_invalid_shortcuts() {
        let error = NodeExecutionStatus::Pending
            .transition_to(NodeExecutionStatus::Succeeded)
            .unwrap_err();

        assert_eq!(
            error,
            StatusTransitionError {
                status_type: "node_execution_status",
                from: "PENDING",
                to: "SUCCEEDED",
            }
        );
    }
}
