use std::collections::BTreeMap;

use verigate_core::{ArtifactId, GateId, GateSeverity, GateStatus, NodeId};

/// Deterministic input passed to a gate during execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateContext {
    pub gate_id: GateId,
    pub node_id: NodeId,
    pub artifact_id: Option<ArtifactId>,
    pub payload_json: String,
}

/// Evidence emitted by a gate alongside its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateEvidence {
    pub code: String,
    pub message: String,
    pub artifact_id: Option<ArtifactId>,
}

/// Typed deterministic gate result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateExecutionResult {
    pub status: GateStatus,
    pub severity: GateSeverity,
    pub evidence: Vec<GateEvidence>,
}

impl GateExecutionResult {
    pub fn pass(evidence: Vec<GateEvidence>) -> Self {
        Self {
            status: GateStatus::Passed,
            severity: GateSeverity::Info,
            evidence,
        }
    }

    pub fn warning(severity: GateSeverity, evidence: Vec<GateEvidence>) -> Self {
        Self {
            status: GateStatus::Warning,
            severity,
            evidence,
        }
    }

    pub fn fail(severity: GateSeverity, evidence: Vec<GateEvidence>) -> Self {
        Self {
            status: GateStatus::Failed,
            severity,
            evidence,
        }
    }
}

/// Interface implemented by deterministic gate executors.
pub trait DeterministicGate: Send + Sync {
    fn id(&self) -> &GateId;
    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError>;
}

/// Registry and execution entrypoint for pluggable deterministic gates.
#[derive(Default)]
pub struct GateRunner {
    gates: BTreeMap<String, Box<dyn DeterministicGate>>,
}

impl GateRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, gate: impl DeterministicGate + 'static) {
        self.gates.insert(gate.id().0.clone(), Box::new(gate));
    }

    pub fn run(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let gate =
            self.gates
                .get(&context.gate_id.0)
                .ok_or_else(|| GateExecutionError::UnknownGate {
                    gate_id: context.gate_id.0.clone(),
                })?;

        gate.execute(context)
    }
}

/// Framework-level failures from gate lookup or deterministic gate execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateExecutionError {
    UnknownGate { gate_id: String },
    InvalidContext { gate_id: String, reason: String },
}

impl std::fmt::Display for GateExecutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownGate { gate_id } => write!(f, "unknown gate '{}'", gate_id),
            Self::InvalidContext { gate_id, reason } => {
                write!(f, "invalid context for gate '{}': {}", gate_id, reason)
            }
        }
    }
}

impl std::error::Error for GateExecutionError {}

/// Generic schema gate that checks for required JSON fields.
pub struct SchemaValidationGate {
    gate_id: GateId,
    required_fields: Vec<String>,
}

impl SchemaValidationGate {
    pub fn new(gate_id: GateId, required_fields: Vec<String>) -> Self {
        Self {
            gate_id,
            required_fields,
        }
    }
}

impl DeterministicGate for SchemaValidationGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let missing_fields: Vec<String> = self
            .required_fields
            .iter()
            .filter(|field| !context.payload_json.contains(&format!("\"{}\"", field)))
            .cloned()
            .collect();

        if missing_fields.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "SCHEMA_VALID".into(),
                message: "all required schema fields are present".into(),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "SCHEMA_MISSING_FIELD".into(),
                    message: format!("missing required fields: {}", missing_fields.join(", ")),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

/// Generic contract gate built from required and forbidden markers.
pub struct ContractGate {
    gate_id: GateId,
    severity: GateSeverity,
    success_code: String,
    failure_code: String,
    success_message: String,
    required_markers: Vec<String>,
    forbidden_markers: Vec<String>,
}

impl ContractGate {
    pub fn precondition(gate_id: GateId, required_markers: Vec<String>) -> Self {
        Self {
            gate_id,
            severity: GateSeverity::Error,
            success_code: "PRECONDITION_OK".into(),
            failure_code: "PRECONDITION_FAILED".into(),
            success_message: "precondition satisfied".into(),
            required_markers,
            forbidden_markers: Vec::new(),
        }
    }

    pub fn postcondition(gate_id: GateId, required_markers: Vec<String>) -> Self {
        Self {
            gate_id,
            severity: GateSeverity::Error,
            success_code: "POSTCONDITION_OK".into(),
            failure_code: "POSTCONDITION_FAILED".into(),
            success_message: "postcondition satisfied".into(),
            required_markers,
            forbidden_markers: Vec::new(),
        }
    }

    pub fn invariant(
        gate_id: GateId,
        required_markers: Vec<String>,
        forbidden_markers: Vec<String>,
    ) -> Self {
        Self {
            gate_id,
            severity: GateSeverity::Critical,
            success_code: "INVARIANT_OK".into(),
            failure_code: "INVARIANT_VIOLATED".into(),
            success_message: "invariant preserved".into(),
            required_markers,
            forbidden_markers,
        }
    }
}

impl DeterministicGate for ContractGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let missing: Vec<String> = self
            .required_markers
            .iter()
            .filter(|marker| !context.payload_json.contains(marker.as_str()))
            .cloned()
            .collect();
        let forbidden: Vec<String> = self
            .forbidden_markers
            .iter()
            .filter(|marker| context.payload_json.contains(marker.as_str()))
            .cloned()
            .collect();

        if missing.is_empty() && forbidden.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: self.success_code.clone(),
                message: self.success_message.clone(),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            let mut reasons = Vec::new();
            if !missing.is_empty() {
                reasons.push(format!("missing markers: {}", missing.join(", ")));
            }
            if !forbidden.is_empty() {
                reasons.push(format!(
                    "forbidden markers present: {}",
                    forbidden.join(", ")
                ));
            }

            Ok(GateExecutionResult::fail(
                self.severity,
                vec![GateEvidence {
                    code: self.failure_code.clone(),
                    message: reasons.join("; "),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

/// Explicit Phase 3 barrier gate that must pass before module transform starts.
pub struct RestructureGate {
    gate_id: GateId,
}

impl RestructureGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

impl DeterministicGate for RestructureGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let compile_ok = context
            .payload_json
            .contains("\"skeleton_compile_success\":true")
            || context
                .payload_json
                .contains("skeleton_compile_success=true");
        let interfaces_ok = context
            .payload_json
            .contains("\"interfaces_resolved\":true")
            || context.payload_json.contains("interfaces_resolved=true");

        if compile_ok && interfaces_ok {
            return Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "RESTRUCTURE_GATE_PASSED".into(),
                message: "skeleton compile and interface resolution both succeeded".into(),
                artifact_id: context.artifact_id.clone(),
            }]));
        }

        let mut missing = Vec::new();
        if !compile_ok {
            missing.push("skeleton_compile_success");
        }
        if !interfaces_ok {
            missing.push("interfaces_resolved");
        }

        Ok(GateExecutionResult::fail(
            GateSeverity::Critical,
            vec![GateEvidence {
                code: "RESTRUCTURE_GATE_BLOCKED".into(),
                message: format!(
                    "module transform blocked until these checks pass: {}",
                    missing.join(", ")
                ),
                artifact_id: context.artifact_id.clone(),
            }],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_runner_executes_registered_gate() {
        let mut runner = GateRunner::new();
        runner.register(SchemaGate);

        let result = runner
            .run(&GateContext {
                gate_id: GateId("gate.schema".into()),
                node_id: NodeId("node.discovery".into()),
                artifact_id: Some(ArtifactId("artifact.discovery".into())),
                payload_json: "{\"valid\":true}".into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.severity, GateSeverity::Info);
        assert_eq!(result.evidence.len(), 1);
    }

    #[test]
    fn gate_runner_returns_warning_result() {
        let mut runner = GateRunner::new();
        runner.register(WarningGate);

        let result = runner
            .run(&GateContext {
                gate_id: GateId("gate.warning".into()),
                node_id: NodeId("node.mapping".into()),
                artifact_id: None,
                payload_json: "{\"warning\":true}".into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Warning);
        assert_eq!(result.severity, GateSeverity::Warning);
    }

    #[test]
    fn gate_runner_returns_failure_result() {
        let mut runner = GateRunner::new();
        runner.register(FailingGate);

        let result = runner
            .run(&GateContext {
                gate_id: GateId("gate.fail".into()),
                node_id: NodeId("node.integration".into()),
                artifact_id: Some(ArtifactId("artifact.integration".into())),
                payload_json: "{\"valid\":false}".into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Error);
        assert_eq!(result.evidence[0].code, "SCHEMA_MISMATCH");
    }

    #[test]
    fn gate_runner_rejects_unknown_gate() {
        let runner = GateRunner::new();

        let error = runner
            .run(&GateContext {
                gate_id: GateId("gate.unknown".into()),
                node_id: NodeId("node.discovery".into()),
                artifact_id: None,
                payload_json: "{}".into(),
            })
            .unwrap_err();

        assert_eq!(
            error,
            GateExecutionError::UnknownGate {
                gate_id: "gate.unknown".into(),
            }
        );
    }

    #[test]
    fn schema_validation_gate_fails_when_required_field_is_missing() {
        let gate = SchemaValidationGate::new(
            GateId("gate.schema.required".into()),
            vec!["kind".into(), "schema_version".into()],
        );

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.schema.required".into()),
                node_id: NodeId("node.discovery".into()),
                artifact_id: Some(ArtifactId("artifact.discovery".into())),
                payload_json: "{\"kind\":\"manifest\"}".into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Error);
        assert!(result.evidence[0].message.contains("schema_version"));
    }

    #[test]
    fn precondition_gate_passes_when_marker_is_present() {
        let gate = ContractGate::precondition(
            GateId("gate.precondition".into()),
            vec!["skeleton_compile=true".into()],
        );

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.precondition".into()),
                node_id: NodeId("node.restructure".into()),
                artifact_id: None,
                payload_json: "skeleton_compile=true".into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.evidence[0].code, "PRECONDITION_OK");
    }

    #[test]
    fn postcondition_gate_fails_when_required_marker_is_missing() {
        let gate = ContractGate::postcondition(
            GateId("gate.postcondition".into()),
            vec!["interfaces_resolved=true".into()],
        );

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.postcondition".into()),
                node_id: NodeId("node.restructure".into()),
                artifact_id: None,
                payload_json: "interfaces_resolved=false".into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.evidence[0].code, "POSTCONDITION_FAILED");
    }

    #[test]
    fn invariant_gate_fails_when_forbidden_marker_is_present() {
        let gate = ContractGate::invariant(
            GateId("gate.invariant".into()),
            vec!["trace_complete=true".into()],
            vec!["unresolved_entity".into()],
        );

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.invariant".into()),
                node_id: NodeId("node.parity".into()),
                artifact_id: None,
                payload_json: "trace_complete=true unresolved_entity".into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Critical);
        assert_eq!(result.evidence[0].code, "INVARIANT_VIOLATED");
    }

    #[test]
    fn restructure_gate_passes_when_compile_and_interfaces_succeed() {
        let gate = RestructureGate::new(GateId("gate.restructure".into()));

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.restructure".into()),
                node_id: NodeId("node.restructure".into()),
                artifact_id: Some(ArtifactId("artifact.restructure".into())),
                payload_json: "{\"skeleton_compile_success\":true,\"interfaces_resolved\":true}"
                    .into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.evidence[0].code, "RESTRUCTURE_GATE_PASSED");
    }

    #[test]
    fn restructure_gate_blocks_module_transform_when_compile_fails() {
        let gate = RestructureGate::new(GateId("gate.restructure".into()));

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.restructure".into()),
                node_id: NodeId("node.restructure".into()),
                artifact_id: Some(ArtifactId("artifact.restructure".into())),
                payload_json: "{\"skeleton_compile_success\":false,\"interfaces_resolved\":true}"
                    .into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Critical);
        assert!(result.evidence[0]
            .message
            .contains("skeleton_compile_success"));
    }

    #[test]
    fn restructure_gate_blocks_module_transform_when_interfaces_unresolved() {
        let gate = RestructureGate::new(GateId("gate.restructure".into()));

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.restructure".into()),
                node_id: NodeId("node.restructure".into()),
                artifact_id: Some(ArtifactId("artifact.restructure".into())),
                payload_json: "{\"skeleton_compile_success\":true,\"interfaces_resolved\":false}"
                    .into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Critical);
        assert!(result.evidence[0].message.contains("interfaces_resolved"));
    }

    struct SchemaGate;

    impl DeterministicGate for SchemaGate {
        fn id(&self) -> &GateId {
            static GATE_ID: std::sync::OnceLock<GateId> = std::sync::OnceLock::new();
            GATE_ID.get_or_init(|| GateId("gate.schema".into()))
        }

        fn execute(
            &self,
            context: &GateContext,
        ) -> Result<GateExecutionResult, GateExecutionError> {
            if !context.payload_json.contains("\"valid\":true") {
                return Err(GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: "expected valid payload".into(),
                });
            }

            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "SCHEMA_OK".into(),
                message: "artifact schema validated".into(),
                artifact_id: context.artifact_id.clone(),
            }]))
        }
    }

    struct WarningGate;

    impl DeterministicGate for WarningGate {
        fn id(&self) -> &GateId {
            static GATE_ID: std::sync::OnceLock<GateId> = std::sync::OnceLock::new();
            GATE_ID.get_or_init(|| GateId("gate.warning".into()))
        }

        fn execute(
            &self,
            context: &GateContext,
        ) -> Result<GateExecutionResult, GateExecutionError> {
            Ok(GateExecutionResult::warning(
                GateSeverity::Warning,
                vec![GateEvidence {
                    code: "SOFT_WARNING".into(),
                    message: format!("warning gate executed for {}", context.node_id.0),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }

    struct FailingGate;

    impl DeterministicGate for FailingGate {
        fn id(&self) -> &GateId {
            static GATE_ID: std::sync::OnceLock<GateId> = std::sync::OnceLock::new();
            GATE_ID.get_or_init(|| GateId("gate.fail".into()))
        }

        fn execute(
            &self,
            context: &GateContext,
        ) -> Result<GateExecutionResult, GateExecutionError> {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "SCHEMA_MISMATCH".into(),
                    message: format!("artifact for {} failed validation", context.node_id.0),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}
