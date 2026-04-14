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

/// Gate: every ORM model discovered has a `target_collection` entry in the
/// schema migration spec, and every FK relationship has an embed/reference decision.
///
/// Payload JSON must be the serialised `SchemaMigrationSpec` merged with the
/// list of source model names from `DatabaseInventoryArtifact`.
///
/// Expects the payload to contain `"source_models"` (array of qualified names)
/// and `"models"` (the spec entries).
pub struct SchemaTranslationCompletenessGate {
    gate_id: GateId,
}

impl SchemaTranslationCompletenessGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

impl DeterministicGate for SchemaTranslationCompletenessGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let payload: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        let source_models: Vec<String> = payload
            .get("source_models")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                    .collect()
            })
            .unwrap_or_default();

        let spec_models: Vec<String> = payload
            .get("models")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|entry| {
                        entry
                            .get("source_model")
                            .and_then(|v| v.as_str())
                            .map(ToOwned::to_owned)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let spec_set: std::collections::BTreeSet<&str> =
            spec_models.iter().map(String::as_str).collect();

        // Check 1: every discovered model has a spec entry.
        let unmapped: Vec<String> = source_models
            .iter()
            .filter(|m| !spec_set.contains(m.as_str()))
            .cloned()
            .collect();

        // Check 2: every FK field has a non-null fk_strategy.
        let mut missing_fk_strategy: Vec<String> = Vec::new();
        if let Some(models) = payload.get("models").and_then(|v| v.as_array()) {
            for model in models {
                let model_name = model
                    .get("source_model")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown");
                if let Some(fields) = model.get("field_mappings").and_then(|v| v.as_array()) {
                    for field in fields {
                        let has_fk_ref = field
                            .get("fk_strategy")
                            .map(|v| !v.is_null())
                            .unwrap_or(false);
                        // A field is considered a FK mapping if its source name ends in
                        // `_id` or the target is in `foreign_key_targets` (heuristic).
                        let source_field = field
                            .get("source_field")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if source_field.ends_with("_id") && !has_fk_ref {
                            missing_fk_strategy
                                .push(format!("{}.{}", model_name, source_field));
                        }
                    }
                }
            }
        }

        if unmapped.is_empty() && missing_fk_strategy.is_empty() {
            return Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "SCHEMA_TRANSLATION_COMPLETE".into(),
                message: format!(
                    "all {} models mapped; all FK fields have embed/reference decisions",
                    spec_models.len()
                ),
                artifact_id: context.artifact_id.clone(),
            }]));
        }

        let mut reasons = Vec::new();
        if !unmapped.is_empty() {
            reasons.push(format!(
                "models without target_collection: {}",
                unmapped.join(", ")
            ));
        }
        if !missing_fk_strategy.is_empty() {
            reasons.push(format!(
                "FK fields without embed/reference decision: {}",
                missing_fk_strategy.join(", ")
            ));
        }

        Ok(GateExecutionResult::fail(
            GateSeverity::Error,
            vec![GateEvidence {
                code: "SCHEMA_TRANSLATION_INCOMPLETE".into(),
                message: reasons.join("; "),
                artifact_id: context.artifact_id.clone(),
            }],
        ))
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

/// Gate (Task 12): every entity name present in `discovery_entities` array must
/// appear as a key in `pattern_map` (the `PatternMap.entries` mapping).
///
/// Payload JSON: `{ "discovery_entities": ["..."], "pattern_map": { "entity_name": {...}, ... } }`
pub struct PatternMapCoverageGate {
    gate_id: GateId,
}

impl PatternMapCoverageGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

impl DeterministicGate for PatternMapCoverageGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let payload: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        let entities: Vec<String> = payload
            .get("discovery_entities")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                    .collect()
            })
            .unwrap_or_default();

        let map_keys: std::collections::BTreeSet<String> = payload
            .get("pattern_map")
            .and_then(|v| v.as_object())
            .map(|obj| obj.keys().cloned().collect())
            .unwrap_or_default();

        let missing: Vec<String> = entities
            .iter()
            .filter(|e| !map_keys.contains(*e))
            .cloned()
            .collect();

        if missing.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "PATTERN_MAP_COVERAGE_OK".into(),
                message: format!(
                    "all {} discovered entities have pattern_map entries",
                    entities.len()
                ),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "PATTERN_MAP_COVERAGE_MISSING".into(),
                    message: format!(
                        "{} entities lack pattern_map entries: {}",
                        missing.len(),
                        missing.join(", ")
                    ),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

/// Gate (Task 13): no two Python entities in `pattern_map` may share the same
/// `go_target` value — every mapping must produce a unique Go identifier.
///
/// Payload JSON: `{ "pattern_map": { "entity_name": { "go_target": "...", ... }, ... } }`
pub struct GoTargetUniquenessGate {
    gate_id: GateId,
}

impl GoTargetUniquenessGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

impl DeterministicGate for GoTargetUniquenessGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let payload: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        // Collect (go_target → Vec<source_entity>) from the pattern_map.
        let mut target_to_sources: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if let Some(obj) = payload.get("pattern_map").and_then(|v| v.as_object()) {
            for (entity, entry) in obj {
                if let Some(go_target) = entry.get("go_target").and_then(|v| v.as_str()) {
                    target_to_sources
                        .entry(go_target.to_owned())
                        .or_default()
                        .push(entity.clone());
                }
            }
        }

        let collisions: Vec<String> = target_to_sources
            .iter()
            .filter(|(_, sources)| sources.len() > 1)
            .map(|(target, sources)| format!("{} <- [{}]", target, sources.join(", ")))
            .collect();

        if collisions.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "GO_TARGET_UNIQUE".into(),
                message: "all go_target values are unique".into(),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "GO_TARGET_COLLISION".into(),
                    message: format!(
                        "{} go_target collision(s): {}",
                        collisions.len(),
                        collisions.join("; ")
                    ),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

/// Gate (Task 16): the number of HTTP routes detected in discovery must match
/// the number of routes registered in the generated Go source.
///
/// Payload JSON: `{ "python_route_count": 5, "go_route_count": 5 }`
///
/// A mismatch is reported as `Error`; a match passes.
pub struct RouteCountGate {
    gate_id: GateId,
}

impl RouteCountGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

impl DeterministicGate for RouteCountGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let payload: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        let python_count = payload
            .get("python_route_count")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| GateExecutionError::InvalidContext {
                gate_id: context.gate_id.0.clone(),
                reason: "missing or non-numeric 'python_route_count'".into(),
            })?;

        let go_count = payload
            .get("go_route_count")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| GateExecutionError::InvalidContext {
                gate_id: context.gate_id.0.clone(),
                reason: "missing or non-numeric 'go_route_count'".into(),
            })?;

        if python_count == go_count {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "ROUTE_COUNT_MATCH".into(),
                message: format!("route count matches: {} routes in both Python and Go", python_count),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "ROUTE_COUNT_MISMATCH".into(),
                    message: format!(
                        "route count mismatch: Python has {python_count} route(s), Go has {go_count}"
                    ),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

// ── Security & Static Analysis Gates ─────────────────────────────────────────

/// Task 13: Generic gate that fails when any finding in a `StaticAnalysisReport`
/// meets or exceeds `blocking_severity`.
///
/// Payload JSON must be a serialised `StaticAnalysisReport`.
pub struct StaticAnalysisGate {
    gate_id: GateId,
    blocking_severity: &'static str,
}

impl StaticAnalysisGate {
    pub fn new(gate_id: GateId, blocking_severity: &'static str) -> Self {
        Self { gate_id, blocking_severity }
    }
}

impl DeterministicGate for StaticAnalysisGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let report: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        let severity_rank = |s: &str| match s {
            "CRITICAL" => 4u8,
            "HIGH" => 3,
            "MEDIUM" => 2,
            "WARNING" => 1,
            _ => 0,
        };
        let threshold = severity_rank(self.blocking_severity);

        let mut blocking: Vec<String> = Vec::new();
        if let Some(findings) = report.get("findings").and_then(|f| f.as_array()) {
            for f in findings {
                let sev = f
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("INFO");
                if severity_rank(sev) >= threshold {
                    let rule = f.get("rule").and_then(|v| v.as_str()).unwrap_or("?");
                    let msg = f.get("message").and_then(|v| v.as_str()).unwrap_or("");
                    blocking.push(format!("[{sev}] {rule}: {msg}"));
                }
            }
        }

        if blocking.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "STATIC_ANALYSIS_CLEAN".into(),
                message: format!("no findings at {} or above", self.blocking_severity),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "STATIC_ANALYSIS_BLOCKING".into(),
                    message: format!(
                        "{} blocking finding(s): {}",
                        blocking.len(),
                        blocking.join("; ")
                    ),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

/// Task 14: Fails when any auth-required endpoint lacks a corresponding Go middleware match.
///
/// Payload JSON: `{ "required_auth_endpoints": ["endpoint_id", ...], "go_middleware_wired": ["endpoint_id", ...] }`
pub struct AuthCoverageGate {
    gate_id: GateId,
}

impl AuthCoverageGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

impl DeterministicGate for AuthCoverageGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let payload: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        let required: std::collections::BTreeSet<String> = payload
            .get("required_auth_endpoints")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(ToOwned::to_owned)).collect())
            .unwrap_or_default();

        let wired: std::collections::BTreeSet<String> = payload
            .get("go_middleware_wired")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(ToOwned::to_owned)).collect())
            .unwrap_or_default();

        let missing: Vec<&str> = required
            .iter()
            .filter(|ep| !wired.contains(*ep))
            .map(String::as_str)
            .collect();

        if missing.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "AUTH_COVERAGE_OK".into(),
                message: format!("all {} auth-required endpoints have Go middleware", required.len()),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "AUTH_COVERAGE_MISSING".into(),
                    message: format!(
                        "{} auth-required endpoint(s) have no Go middleware: {}",
                        missing.len(),
                        missing.join(", ")
                    ),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

/// Task 15: Greps generated Go source (via payload content list) for hardcoded
/// secret patterns (`SECRET_KEY`, `PASSWORD`, `API_KEY` as string literals).
///
/// Payload JSON: `{ "go_files": [{ "path": "...", "content": "..." }, ...] }`
pub struct SecretLeakGate {
    gate_id: GateId,
}

impl SecretLeakGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

const GO_SECRET_PATTERNS: [&str; 7] = [
    "SECRET_KEY", "PASSWORD", "API_KEY", "APIKEY", "PASSWD", "SECRET =", "SECRET=",
];

impl DeterministicGate for SecretLeakGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let payload: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        let mut leaks: Vec<String> = Vec::new();

        if let Some(files) = payload.get("go_files").and_then(|v| v.as_array()) {
            for file in files {
                let path = file.get("path").and_then(|v| v.as_str()).unwrap_or("?");
                let content = file.get("content").and_then(|v| v.as_str()).unwrap_or("");
                for (lineno, line) in content.lines().enumerate() {
                    // A string literal on the same line as a secret-like variable name.
                    let is_string_literal =
                        line.contains('"') || line.contains('`');
                    if is_string_literal
                        && GO_SECRET_PATTERNS.iter().any(|pat| line.contains(pat))
                    {
                        leaks.push(format!("{}:{}", path, lineno + 1));
                    }
                }
            }
        }

        if leaks.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "SECRET_LEAK_CLEAN".into(),
                message: "no hardcoded secret patterns found in generated Go source".into(),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Critical,
                vec![GateEvidence {
                    code: "SECRET_LEAK_DETECTED".into(),
                    message: format!(
                        "{} potential secret leak(s) in Go source: {}",
                        leaks.len(),
                        leaks.join(", ")
                    ),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
    }
}

/// Task 16: Fails if `errcheck` reported unhandled errors in `internal/repo/` or
/// `internal/handlers/` packages.
///
/// Payload JSON: the serialised `StaticAnalysisReport` from `run_errcheck`.
pub struct ErrorHandlingCoverageGate {
    gate_id: GateId,
}

impl ErrorHandlingCoverageGate {
    pub fn new(gate_id: GateId) -> Self {
        Self { gate_id }
    }
}

impl DeterministicGate for ErrorHandlingCoverageGate {
    fn id(&self) -> &GateId {
        &self.gate_id
    }

    fn execute(&self, context: &GateContext) -> Result<GateExecutionResult, GateExecutionError> {
        let report: serde_json::Value =
            serde_json::from_str(&context.payload_json).map_err(|e| {
                GateExecutionError::InvalidContext {
                    gate_id: context.gate_id.0.clone(),
                    reason: format!("payload is not valid JSON: {e}"),
                }
            })?;

        let mut blocking: Vec<String> = Vec::new();
        if let Some(findings) = report.get("findings").and_then(|f| f.as_array()) {
            for f in findings {
                let fp = f.get("file_path").and_then(|v| v.as_str()).unwrap_or("");
                if fp.contains("internal/repo") || fp.contains("internal/handlers") {
                    let msg = f.get("message").and_then(|v| v.as_str()).unwrap_or("unhandled error");
                    blocking.push(format!("{fp}: {msg}"));
                }
            }
        }

        if blocking.is_empty() {
            Ok(GateExecutionResult::pass(vec![GateEvidence {
                code: "ERROR_HANDLING_OK".into(),
                message: "no unhandled errors in internal/repo or internal/handlers".into(),
                artifact_id: context.artifact_id.clone(),
            }]))
        } else {
            Ok(GateExecutionResult::fail(
                GateSeverity::Error,
                vec![GateEvidence {
                    code: "UNHANDLED_ERRORS_IN_CRITICAL_PACKAGES".into(),
                    message: format!(
                        "{} unhandled error(s) in critical packages: {}",
                        blocking.len(),
                        blocking.join("; ")
                    ),
                    artifact_id: context.artifact_id.clone(),
                }],
            ))
        }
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
    fn schema_translation_gate_passes_when_all_models_mapped_with_fk_decisions() {
        let gate = SchemaTranslationCompletenessGate::new(GateId(
            "gate.schema_translation.completeness".into(),
        ));

        let payload = r#"{
            "source_models": ["app.models.User", "app.models.Post"],
            "source_db": "postgresql",
            "target_db": "mongodb",
            "models": [
                {
                    "source_model": "app.models.User",
                    "target_collection": "users",
                    "field_mappings": [
                        {"source_field": "id", "target_field": "_id", "fk_strategy": null},
                        {"source_field": "role_id", "target_field": "role", "fk_strategy": "reference"}
                    ]
                },
                {
                    "source_model": "app.models.Post",
                    "target_collection": "posts",
                    "field_mappings": [
                        {"source_field": "id", "target_field": "_id", "fk_strategy": null},
                        {"source_field": "author_id", "target_field": "author", "fk_strategy": "embed"}
                    ]
                }
            ]
        }"#;

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.schema_translation.completeness".into()),
                node_id: NodeId("node.schema_translation".into()),
                artifact_id: Some(ArtifactId("artifact.schema_migration_spec".into())),
                payload_json: payload.into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.evidence[0].code, "SCHEMA_TRANSLATION_COMPLETE");
    }

    #[test]
    fn schema_translation_gate_fails_when_model_missing_from_spec() {
        let gate = SchemaTranslationCompletenessGate::new(GateId(
            "gate.schema_translation.completeness".into(),
        ));

        let payload = r#"{
            "source_models": ["app.models.User", "app.models.Post"],
            "source_db": "postgresql",
            "target_db": "mongodb",
            "models": [
                {
                    "source_model": "app.models.User",
                    "target_collection": "users",
                    "field_mappings": []
                }
            ]
        }"#;

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.schema_translation.completeness".into()),
                node_id: NodeId("node.schema_translation".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert!(result.evidence[0]
            .message
            .contains("app.models.Post"));
    }

    #[test]
    fn schema_translation_gate_fails_when_fk_field_lacks_strategy() {
        let gate = SchemaTranslationCompletenessGate::new(GateId(
            "gate.schema_translation.completeness".into(),
        ));

        let payload = r#"{
            "source_models": ["app.models.User"],
            "source_db": "postgresql",
            "target_db": "mongodb",
            "models": [
                {
                    "source_model": "app.models.User",
                    "target_collection": "users",
                    "field_mappings": [
                        {"source_field": "role_id", "target_field": "role_id", "fk_strategy": null}
                    ]
                }
            ]
        }"#;

        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.schema_translation.completeness".into()),
                node_id: NodeId("node.schema_translation".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();

        assert_eq!(result.status, GateStatus::Failed);
        assert!(result.evidence[0].message.contains("role_id"));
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

    // ── PatternMapCoverageGate ────────────────────────────────────────────

    #[test]
    fn pattern_map_coverage_gate_passes_when_all_entities_present() {
        let gate = PatternMapCoverageGate::new(GateId("gate.pattern_map.coverage".into()));
        let payload = r#"{
            "discovery_entities": ["routes.get_users", "routes.create_user"],
            "pattern_map": {
                "routes.get_users": {"go_target": "GetUsers"},
                "routes.create_user": {"go_target": "CreateUser"}
            }
        }"#;
        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.pattern_map.coverage".into()),
                node_id: NodeId("node.mapping".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();
        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.evidence[0].code, "PATTERN_MAP_COVERAGE_OK");
    }

    #[test]
    fn pattern_map_coverage_gate_fails_when_entity_missing() {
        let gate = PatternMapCoverageGate::new(GateId("gate.pattern_map.coverage".into()));
        let payload = r#"{
            "discovery_entities": ["routes.get_users", "routes.delete_user"],
            "pattern_map": {
                "routes.get_users": {"go_target": "GetUsers"}
            }
        }"#;
        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.pattern_map.coverage".into()),
                node_id: NodeId("node.mapping".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();
        assert_eq!(result.status, GateStatus::Failed);
        assert!(result.evidence[0].message.contains("routes.delete_user"));
    }

    // ── GoTargetUniquenessGate ────────────────────────────────────────────

    #[test]
    fn go_target_uniqueness_gate_passes_when_all_targets_unique() {
        let gate = GoTargetUniquenessGate::new(GateId("gate.pattern_map.uniqueness".into()));
        let payload = r#"{
            "pattern_map": {
                "routes.get_users": {"go_target": "GetUsers"},
                "routes.create_user": {"go_target": "CreateUser"}
            }
        }"#;
        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.pattern_map.uniqueness".into()),
                node_id: NodeId("node.mapping".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();
        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.evidence[0].code, "GO_TARGET_UNIQUE");
    }

    #[test]
    fn go_target_uniqueness_gate_fails_on_collision() {
        let gate = GoTargetUniquenessGate::new(GateId("gate.pattern_map.uniqueness".into()));
        let payload = r#"{
            "pattern_map": {
                "routes.get_users": {"go_target": "HandleUsers"},
                "routes.list_users": {"go_target": "HandleUsers"}
            }
        }"#;
        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.pattern_map.uniqueness".into()),
                node_id: NodeId("node.mapping".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();
        assert_eq!(result.status, GateStatus::Failed);
        assert!(result.evidence[0].message.contains("HandleUsers"));
    }

    // ── RouteCountGate ────────────────────────────────────────────────────

    #[test]
    fn route_count_gate_passes_when_counts_match() {
        let gate = RouteCountGate::new(GateId("gate.route_count".into()));
        let payload = r#"{"python_route_count": 5, "go_route_count": 5}"#;
        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.route_count".into()),
                node_id: NodeId("node.integration".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();
        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.evidence[0].code, "ROUTE_COUNT_MATCH");
    }

    #[test]
    fn route_count_gate_fails_when_counts_differ() {
        let gate = RouteCountGate::new(GateId("gate.route_count".into()));
        let payload = r#"{"python_route_count": 5, "go_route_count": 4}"#;
        let result = gate
            .execute(&GateContext {
                gate_id: GateId("gate.route_count".into()),
                node_id: NodeId("node.integration".into()),
                artifact_id: None,
                payload_json: payload.into(),
            })
            .unwrap();
        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.evidence[0].code, "ROUTE_COUNT_MISMATCH");
        assert!(result.evidence[0].message.contains("5"));
        assert!(result.evidence[0].message.contains("4"));
    }

    #[test]
    fn route_count_gate_errors_on_missing_field() {
        let gate = RouteCountGate::new(GateId("gate.route_count".into()));
        let result = gate.execute(&GateContext {
            gate_id: GateId("gate.route_count".into()),
            node_id: NodeId("node.integration".into()),
            artifact_id: None,
            payload_json: r#"{"python_route_count": 3}"#.into(),
        });
        assert!(result.is_err());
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
