use std::collections::BTreeSet;

use verigate_core::{GateSeverity, TraceLevel};

use crate::{GateEvidence, GateExecutionResult};

/// Deterministic input for a set-based completeness check at one trace level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletenessCheckInput {
    pub trace_level: TraceLevel,
    pub expected_entities: Vec<String>,
    pub actual_entities: Vec<String>,
}

/// Type of completeness failure detected by the checker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletenessFindingKind {
    Omitted,
    Hallucinated,
}

/// Structured finding emitted by the completeness checker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletenessFinding {
    pub kind: CompletenessFindingKind,
    pub trace_level: TraceLevel,
    pub entity_name: String,
}

/// Deterministic set-based completeness checker spanning all six trace levels.
#[derive(Debug, Default)]
pub struct CompletenessChecker;

impl CompletenessChecker {
    pub fn new() -> Self {
        Self
    }

    pub fn evaluate(
        input: &CompletenessCheckInput,
    ) -> (GateExecutionResult, Vec<CompletenessFinding>) {
        let expected: BTreeSet<String> = input.expected_entities.iter().cloned().collect();
        let actual: BTreeSet<String> = input.actual_entities.iter().cloned().collect();

        let omitted: Vec<CompletenessFinding> = expected
            .difference(&actual)
            .cloned()
            .map(|entity_name| CompletenessFinding {
                kind: CompletenessFindingKind::Omitted,
                trace_level: input.trace_level,
                entity_name,
            })
            .collect();

        let hallucinated: Vec<CompletenessFinding> = actual
            .difference(&expected)
            .cloned()
            .map(|entity_name| CompletenessFinding {
                kind: CompletenessFindingKind::Hallucinated,
                trace_level: input.trace_level,
                entity_name,
            })
            .collect();

        let mut findings = omitted;
        findings.extend(hallucinated);

        if findings.is_empty() {
            return (
                GateExecutionResult::pass(vec![GateEvidence {
                    code: "COMPLETENESS_OK".into(),
                    message: format!(
                        "{:?} coverage is complete with no omissions or hallucinations",
                        input.trace_level
                    ),
                    artifact_id: None,
                }]),
                findings,
            );
        }

        let severity = severity_for_trace_level(input.trace_level);
        let evidence = findings
            .iter()
            .map(|finding| GateEvidence {
                code: match finding.kind {
                    CompletenessFindingKind::Omitted => "ENTITY_OMITTED".into(),
                    CompletenessFindingKind::Hallucinated => "ENTITY_HALLUCINATED".into(),
                },
                message: format!("{:?} entity '{}'", finding.kind, finding.entity_name),
                artifact_id: None,
            })
            .collect();

        (GateExecutionResult::fail(severity, evidence), findings)
    }
}

fn severity_for_trace_level(level: TraceLevel) -> GateSeverity {
    match level {
        TraceLevel::Module | TraceLevel::Type | TraceLevel::Function => GateSeverity::Error,
        TraceLevel::Endpoint | TraceLevel::Branch | TraceLevel::SideEffect => {
            GateSeverity::Critical
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::GateStatus;

    #[test]
    fn completeness_checker_passes_when_expected_and_actual_match() {
        let (result, findings) = CompletenessChecker::evaluate(&CompletenessCheckInput {
            trace_level: TraceLevel::Function,
            expected_entities: vec!["create_user".into(), "delete_user".into()],
            actual_entities: vec!["delete_user".into(), "create_user".into()],
        });

        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(result.severity, GateSeverity::Info);
        assert!(findings.is_empty());
    }

    #[test]
    fn completeness_checker_detects_omitted_entities() {
        let (result, findings) = CompletenessChecker::evaluate(&CompletenessCheckInput {
            trace_level: TraceLevel::Type,
            expected_entities: vec!["User".into(), "Admin".into()],
            actual_entities: vec!["User".into()],
        });

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Error);
        assert_eq!(
            findings,
            vec![CompletenessFinding {
                kind: CompletenessFindingKind::Omitted,
                trace_level: TraceLevel::Type,
                entity_name: "Admin".into(),
            }]
        );
    }

    #[test]
    fn completeness_checker_detects_hallucinated_entities() {
        let (result, findings) = CompletenessChecker::evaluate(&CompletenessCheckInput {
            trace_level: TraceLevel::Function,
            expected_entities: vec!["create_user".into()],
            actual_entities: vec!["create_user".into(), "ghost_user".into()],
        });

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Error);
        assert_eq!(
            findings,
            vec![CompletenessFinding {
                kind: CompletenessFindingKind::Hallucinated,
                trace_level: TraceLevel::Function,
                entity_name: "ghost_user".into(),
            }]
        );
    }

    #[test]
    fn completeness_checker_uses_critical_severity_for_endpoint_level() {
        let (result, findings) = CompletenessChecker::evaluate(&CompletenessCheckInput {
            trace_level: TraceLevel::Endpoint,
            expected_entities: vec!["POST /users".into()],
            actual_entities: vec![],
        });

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Critical);
        assert_eq!(findings[0].kind, CompletenessFindingKind::Omitted);
    }

    #[test]
    fn completeness_checker_uses_critical_severity_for_side_effect_level() {
        let (result, findings) = CompletenessChecker::evaluate(&CompletenessCheckInput {
            trace_level: TraceLevel::SideEffect,
            expected_entities: vec!["send_welcome_email".into()],
            actual_entities: vec!["send_welcome_email".into(), "emit_bonus_metric".into()],
        });

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Critical);
        assert_eq!(findings[0].kind, CompletenessFindingKind::Hallucinated);
    }
}
