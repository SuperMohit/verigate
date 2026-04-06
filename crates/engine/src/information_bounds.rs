use std::collections::BTreeSet;

use verigate_core::{GateSeverity, GateStatus};

use crate::{GateEvidence, GateExecutionResult};

/// Node-type calibration used for deterministic information-bound checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InformationBoundNodeType {
    AstExtraction,
    PatternMapping,
    StructGeneration,
    FunctionTranslation,
    ConcurrencyRedesign,
    IntegrationAssembly,
}

impl InformationBoundNodeType {
    fn max_ratio_basis_points(self) -> usize {
        match self {
            Self::AstExtraction => 100,
            Self::PatternMapping => 100,
            Self::StructGeneration => 130,
            Self::FunctionTranslation => 150,
            Self::ConcurrencyRedesign => 180,
            Self::IntegrationAssembly => 105,
        }
    }

    fn severity(self) -> GateSeverity {
        match self {
            Self::AstExtraction | Self::PatternMapping | Self::StructGeneration => {
                GateSeverity::Error
            }
            Self::FunctionTranslation | Self::ConcurrencyRedesign | Self::IntegrationAssembly => {
                GateSeverity::Critical
            }
        }
    }
}

/// One deterministic transform rule that can legitimately introduce output entities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityTransformRule {
    pub source_entity: String,
    pub derived_entities: Vec<String>,
}

/// Deterministic input for information-bound checking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InformationBoundInput {
    pub node_type: InformationBoundNodeType,
    pub input_entities: Vec<String>,
    pub output_entities: Vec<String>,
    pub transform_rules: Vec<EntityTransformRule>,
}

/// Type of information-bound anomaly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InformationBoundFindingKind {
    NovelEntity,
    SuspiciousExpansion,
}

/// Structured finding emitted by the information-bound checker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InformationBoundFinding {
    pub kind: InformationBoundFindingKind,
    pub entity_name: Option<String>,
    pub observed_ratio_basis_points: usize,
    pub allowed_ratio_basis_points: usize,
}

/// Deterministic result bundle for information-bound analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InformationBoundAnalysis {
    pub status: GateStatus,
    pub severity: GateSeverity,
    pub expected_entities: Vec<String>,
    pub novel_entities: Vec<String>,
    pub observed_ratio_basis_points: usize,
    pub allowed_ratio_basis_points: usize,
}

/// Deterministic information-bound checker for novelty and suspicious expansion.
#[derive(Debug, Default)]
pub struct InformationBoundChecker;

impl InformationBoundChecker {
    pub fn evaluate(
        input: &InformationBoundInput,
    ) -> (
        GateExecutionResult,
        InformationBoundAnalysis,
        Vec<InformationBoundFinding>,
    ) {
        let input_entities: BTreeSet<String> = input.input_entities.iter().cloned().collect();
        let output_entities: BTreeSet<String> = input.output_entities.iter().cloned().collect();
        let mut expected_entities = input_entities.clone();

        for rule in &input.transform_rules {
            if input_entities.contains(&rule.source_entity) {
                expected_entities.extend(rule.derived_entities.iter().cloned());
            }
        }

        let novel_entities: Vec<String> = output_entities
            .difference(&expected_entities)
            .cloned()
            .collect();
        let allowed_ratio_basis_points = input.node_type.max_ratio_basis_points();
        let observed_ratio_basis_points = if input_entities.is_empty() {
            output_entities.len() * 100
        } else {
            (output_entities.len() * 100) / input_entities.len()
        };

        let mut findings: Vec<InformationBoundFinding> = novel_entities
            .iter()
            .cloned()
            .map(|entity_name| InformationBoundFinding {
                kind: InformationBoundFindingKind::NovelEntity,
                entity_name: Some(entity_name),
                observed_ratio_basis_points,
                allowed_ratio_basis_points,
            })
            .collect();

        let suspicious_expansion = observed_ratio_basis_points > allowed_ratio_basis_points;
        if suspicious_expansion {
            findings.push(InformationBoundFinding {
                kind: InformationBoundFindingKind::SuspiciousExpansion,
                entity_name: None,
                observed_ratio_basis_points,
                allowed_ratio_basis_points,
            });
        }

        let severity = input.node_type.severity();
        let analysis = InformationBoundAnalysis {
            status: if novel_entities.is_empty() && !suspicious_expansion {
                GateStatus::Passed
            } else if novel_entities.is_empty() {
                GateStatus::Warning
            } else {
                GateStatus::Failed
            },
            severity: if novel_entities.is_empty() && !suspicious_expansion {
                GateSeverity::Info
            } else {
                severity
            },
            expected_entities: expected_entities.into_iter().collect(),
            novel_entities: novel_entities.clone(),
            observed_ratio_basis_points,
            allowed_ratio_basis_points,
        };

        let result = if novel_entities.is_empty() && !suspicious_expansion {
            GateExecutionResult::pass(vec![GateEvidence {
                code: "INFORMATION_BOUND_OK".into(),
                message: format!(
                    "output entities stay within calibrated ratio {} and introduce no novel entities",
                    format_ratio(allowed_ratio_basis_points)
                ),
                artifact_id: None,
            }])
        } else if novel_entities.is_empty() {
            GateExecutionResult::warning(
                severity,
                vec![GateEvidence {
                    code: "SUSPICIOUS_EXPANSION".into(),
                    message: format!(
                        "observed ratio {} exceeds calibrated bound {}",
                        format_ratio(observed_ratio_basis_points),
                        format_ratio(allowed_ratio_basis_points)
                    ),
                    artifact_id: None,
                }],
            )
        } else {
            let mut evidence: Vec<GateEvidence> = novel_entities
                .iter()
                .map(|entity| GateEvidence {
                    code: "NOVEL_ENTITY".into(),
                    message: format!("novel output entity '{}'", entity),
                    artifact_id: None,
                })
                .collect();

            if suspicious_expansion {
                evidence.push(GateEvidence {
                    code: "SUSPICIOUS_EXPANSION".into(),
                    message: format!(
                        "observed ratio {} exceeds calibrated bound {}",
                        format_ratio(observed_ratio_basis_points),
                        format_ratio(allowed_ratio_basis_points)
                    ),
                    artifact_id: None,
                });
            }

            GateExecutionResult::fail(severity, evidence)
        };

        (result, analysis, findings)
    }
}

fn format_ratio(basis_points: usize) -> String {
    format!("{}.{:02}", basis_points / 100, basis_points % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn information_bound_checker_passes_when_outputs_match_expected_entities() {
        let (result, analysis, findings) =
            InformationBoundChecker::evaluate(&InformationBoundInput {
                node_type: InformationBoundNodeType::PatternMapping,
                input_entities: vec!["user.py".into()],
                output_entities: vec!["user.py".into()],
                transform_rules: vec![],
            });

        assert_eq!(result.status, GateStatus::Passed);
        assert_eq!(analysis.status, GateStatus::Passed);
        assert!(findings.is_empty());
    }

    #[test]
    fn information_bound_checker_flags_novel_entities() {
        let (result, analysis, findings) =
            InformationBoundChecker::evaluate(&InformationBoundInput {
                node_type: InformationBoundNodeType::FunctionTranslation,
                input_entities: vec!["create_user".into()],
                output_entities: vec!["create_user".into(), "grant_admin".into()],
                transform_rules: vec![],
            });

        assert_eq!(result.status, GateStatus::Failed);
        assert_eq!(result.severity, GateSeverity::Critical);
        assert_eq!(analysis.novel_entities, vec!["grant_admin"]);
        assert!(findings.iter().any(|finding| {
            finding.kind == InformationBoundFindingKind::NovelEntity
                && finding.entity_name.as_deref() == Some("grant_admin")
        }));
    }

    #[test]
    fn information_bound_checker_allows_known_transforms() {
        let (result, analysis, findings) =
            InformationBoundChecker::evaluate(&InformationBoundInput {
                node_type: InformationBoundNodeType::StructGeneration,
                input_entities: vec!["User".into()],
                output_entities: vec!["User".into(), "UserDTO".into()],
                transform_rules: vec![EntityTransformRule {
                    source_entity: "User".into(),
                    derived_entities: vec!["UserDTO".into()],
                }],
            });

        assert_eq!(result.status, GateStatus::Warning);
        assert!(analysis.novel_entities.is_empty());
        assert!(findings
            .iter()
            .any(|finding| { finding.kind == InformationBoundFindingKind::SuspiciousExpansion }));
    }

    #[test]
    fn information_bound_checker_warns_on_suspicious_expansion_without_novelty() {
        let (result, analysis, findings) =
            InformationBoundChecker::evaluate(&InformationBoundInput {
                node_type: InformationBoundNodeType::AstExtraction,
                input_entities: vec!["users.py".into()],
                output_entities: vec!["users.py".into(), "users.py::shadow".into()],
                transform_rules: vec![EntityTransformRule {
                    source_entity: "users.py".into(),
                    derived_entities: vec!["users.py::shadow".into()],
                }],
            });

        assert_eq!(result.status, GateStatus::Warning);
        assert_eq!(analysis.status, GateStatus::Warning);
        assert!(analysis.novel_entities.is_empty());
        assert!(findings
            .iter()
            .any(|finding| { finding.kind == InformationBoundFindingKind::SuspiciousExpansion }));
    }
}
