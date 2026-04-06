use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RegistryEntityId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MappingId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExclusionId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TraceLinkId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransitionRecordId(pub String);

/// Registry phases mirror the canonical workflow boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RegistryPhase {
    Discovery,
    Mapping,
    Restructure,
    ModuleTransform,
    Integration,
    ParityGate,
}

/// Coverage states tracked for every discovered entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RegistryStatus {
    Pending,
    Mapped,
    Structured,
    Implemented,
    Wired,
    Verified,
    Excluded,
}

/// Reverse-trace granularity levels required by the design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TraceLevel {
    Module,
    Type,
    Function,
    Endpoint,
    Branch,
    SideEffect,
}

/// Discovered entity categories tracked by the coverage registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RegistryEntityKind {
    Module,
    Type,
    Function,
    Endpoint,
    Branch,
    SideEffect,
}

/// Omission-prone categories that deserve elevated scrutiny.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OmissionCategory {
    BackgroundJob,
    ErrorHandler,
    Middleware,
    ImplicitBehavior,
    SideEffect,
    Configuration,
}

/// Core tracked row in the coverage registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryEntity {
    pub id: RegistryEntityId,
    pub source_name: String,
    pub kind: RegistryEntityKind,
    pub trace_level: TraceLevel,
    pub phase: RegistryPhase,
    pub status: RegistryStatus,
    pub source_location: Option<String>,
    pub omission_categories: Vec<OmissionCategory>,
}

/// Mapping from a source entity to a transformed or projected target entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryMapping {
    pub id: MappingId,
    pub entity_id: RegistryEntityId,
    pub phase: RegistryPhase,
    pub target_name: String,
    pub target_location: Option<String>,
}

/// Recorded exclusion for an entity that intentionally leaves the lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryExclusion {
    pub id: ExclusionId,
    pub entity_id: RegistryEntityId,
    pub phase: RegistryPhase,
    pub justification: String,
    pub approved_by: Option<String>,
}

/// Direction of a registry lineage link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TraceLinkDirection {
    Forward,
    Reverse,
}

/// Explicit lineage record between source and derived entities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryTraceLink {
    pub id: TraceLinkId,
    pub from_entity_id: RegistryEntityId,
    pub to_entity_id: RegistryEntityId,
    pub phase: RegistryPhase,
    pub direction: TraceLinkDirection,
}

/// Recorded status transition for one entity at one workflow phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryTransitionRecord {
    pub id: TransitionRecordId,
    pub entity_id: RegistryEntityId,
    pub phase: RegistryPhase,
    pub from_status: RegistryStatus,
    pub to_status: RegistryStatus,
    pub reason: Option<String>,
}

/// Snapshot of the coverage registry schema state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageRegistrySnapshot {
    pub entities: Vec<RegistryEntity>,
    pub mappings: Vec<RegistryMapping>,
    pub exclusions: Vec<RegistryExclusion>,
    pub trace_links: Vec<RegistryTraceLink>,
    pub transition_records: Vec<RegistryTransitionRecord>,
}

impl CoverageRegistrySnapshot {
    pub fn validate_traceability(&self) -> Result<(), RegistryTraceabilityError> {
        for link in &self.trace_links {
            let from_exists = self
                .entities
                .iter()
                .any(|entity| entity.id == link.from_entity_id);
            let to_exists = self
                .entities
                .iter()
                .any(|entity| entity.id == link.to_entity_id);

            if !from_exists {
                return Err(RegistryTraceabilityError::UnknownTraceEntity {
                    trace_link_id: link.id.0.clone(),
                    entity_id: link.from_entity_id.0.clone(),
                });
            }

            if !to_exists {
                return Err(RegistryTraceabilityError::UnknownTraceEntity {
                    trace_link_id: link.id.0.clone(),
                    entity_id: link.to_entity_id.0.clone(),
                });
            }
        }

        for record in &self.transition_records {
            let entity_exists = self
                .entities
                .iter()
                .any(|entity| entity.id == record.entity_id);
            if !entity_exists {
                return Err(RegistryTraceabilityError::UnknownTransitionEntity {
                    transition_record_id: record.id.0.clone(),
                    entity_id: record.entity_id.0.clone(),
                });
            }
        }

        for entity in &self.entities {
            if entity.status != RegistryStatus::Excluded
                && entity.status != RegistryStatus::Verified
            {
                return Err(RegistryTraceabilityError::UnresolvedEntity {
                    entity_id: entity.id.0.clone(),
                    status: entity.status,
                });
            }

            if entity.status == RegistryStatus::Verified {
                let has_forward = self.trace_links.iter().any(|link| {
                    link.from_entity_id == entity.id
                        && link.direction == TraceLinkDirection::Forward
                });
                let has_reverse = self.trace_links.iter().any(|link| {
                    link.to_entity_id == entity.id && link.direction == TraceLinkDirection::Reverse
                });

                if !has_forward {
                    return Err(RegistryTraceabilityError::MissingForwardTrace {
                        entity_id: entity.id.0.clone(),
                    });
                }

                if !has_reverse {
                    return Err(RegistryTraceabilityError::MissingReverseTrace {
                        entity_id: entity.id.0.clone(),
                    });
                }
            }
        }

        Ok(())
    }
}

impl RegistryStatus {
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Pending, Self::Mapped)
                | (Self::Mapped, Self::Structured)
                | (Self::Structured, Self::Implemented)
                | (Self::Implemented, Self::Wired)
                | (Self::Wired, Self::Verified)
                | (_, Self::Excluded)
        )
    }
}

impl RegistryEntity {
    pub fn transition_to(
        &mut self,
        next_phase: RegistryPhase,
        next_status: RegistryStatus,
    ) -> Result<(), RegistryLifecycleError> {
        if self.status == RegistryStatus::Excluded {
            return Err(RegistryLifecycleError::AlreadyExcluded {
                entity_id: self.id.0.clone(),
            });
        }

        if !self.status.can_transition_to(next_status) {
            return Err(RegistryLifecycleError::InvalidStatusTransition {
                entity_id: self.id.0.clone(),
                from: self.status,
                to: next_status,
            });
        }

        if next_status != RegistryStatus::Excluded && !phase_matches_status(next_phase, next_status)
        {
            return Err(RegistryLifecycleError::PhaseStatusMismatch {
                entity_id: self.id.0.clone(),
                phase: next_phase,
                status: next_status,
            });
        }

        self.phase = next_phase;
        self.status = next_status;
        Ok(())
    }

    pub fn apply_exclusion(
        &mut self,
        exclusion: &RegistryExclusion,
    ) -> Result<(), RegistryLifecycleError> {
        if exclusion.entity_id != self.id {
            return Err(RegistryLifecycleError::ExclusionEntityMismatch {
                entity_id: self.id.0.clone(),
                exclusion_entity_id: exclusion.entity_id.0.clone(),
            });
        }

        if exclusion.justification.trim().is_empty() {
            return Err(RegistryLifecycleError::MissingExclusionJustification {
                entity_id: self.id.0.clone(),
            });
        }

        if exclusion
            .approved_by
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty()
        {
            return Err(RegistryLifecycleError::MissingExclusionApproval {
                entity_id: self.id.0.clone(),
            });
        }

        self.phase = exclusion.phase;
        self.status = RegistryStatus::Excluded;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegistryLifecycleError {
    InvalidStatusTransition {
        entity_id: String,
        from: RegistryStatus,
        to: RegistryStatus,
    },
    PhaseStatusMismatch {
        entity_id: String,
        phase: RegistryPhase,
        status: RegistryStatus,
    },
    MissingExclusionJustification {
        entity_id: String,
    },
    MissingExclusionApproval {
        entity_id: String,
    },
    ExclusionEntityMismatch {
        entity_id: String,
        exclusion_entity_id: String,
    },
    AlreadyExcluded {
        entity_id: String,
    },
}

impl std::fmt::Display for RegistryLifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidStatusTransition {
                entity_id,
                from,
                to,
            } => write!(
                f,
                "invalid registry transition for '{}': {:?} -> {:?}",
                entity_id, from, to
            ),
            Self::PhaseStatusMismatch {
                entity_id,
                phase,
                status,
            } => write!(
                f,
                "phase/status mismatch for '{}': {:?} does not align with {:?}",
                entity_id, phase, status
            ),
            Self::MissingExclusionJustification { entity_id } => {
                write!(f, "missing exclusion justification for '{}'", entity_id)
            }
            Self::MissingExclusionApproval { entity_id } => {
                write!(f, "missing exclusion approval for '{}'", entity_id)
            }
            Self::ExclusionEntityMismatch {
                entity_id,
                exclusion_entity_id,
            } => write!(
                f,
                "exclusion entity mismatch: entity '{}' does not match exclusion '{}'",
                entity_id, exclusion_entity_id
            ),
            Self::AlreadyExcluded { entity_id } => {
                write!(f, "entity '{}' is already excluded", entity_id)
            }
        }
    }
}

impl std::error::Error for RegistryLifecycleError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegistryTraceabilityError {
    MissingForwardTrace {
        entity_id: String,
    },
    MissingReverseTrace {
        entity_id: String,
    },
    UnresolvedEntity {
        entity_id: String,
        status: RegistryStatus,
    },
    UnknownTraceEntity {
        trace_link_id: String,
        entity_id: String,
    },
    UnknownTransitionEntity {
        transition_record_id: String,
        entity_id: String,
    },
}

impl std::fmt::Display for RegistryTraceabilityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingForwardTrace { entity_id } => {
                write!(f, "missing forward trace for '{}'", entity_id)
            }
            Self::MissingReverseTrace { entity_id } => {
                write!(f, "missing reverse trace for '{}'", entity_id)
            }
            Self::UnresolvedEntity { entity_id, status } => {
                write!(
                    f,
                    "entity '{}' remains unresolved at status {:?}",
                    entity_id, status
                )
            }
            Self::UnknownTraceEntity {
                trace_link_id,
                entity_id,
            } => write!(
                f,
                "trace link '{}' references unknown entity '{}'",
                trace_link_id, entity_id
            ),
            Self::UnknownTransitionEntity {
                transition_record_id,
                entity_id,
            } => write!(
                f,
                "transition record '{}' references unknown entity '{}'",
                transition_record_id, entity_id
            ),
        }
    }
}

impl std::error::Error for RegistryTraceabilityError {}

fn phase_matches_status(phase: RegistryPhase, status: RegistryStatus) -> bool {
    matches!(
        (phase, status),
        (RegistryPhase::Discovery, RegistryStatus::Pending)
            | (RegistryPhase::Mapping, RegistryStatus::Mapped)
            | (RegistryPhase::Restructure, RegistryStatus::Structured)
            | (RegistryPhase::ModuleTransform, RegistryStatus::Implemented)
            | (RegistryPhase::Integration, RegistryStatus::Wired)
            | (RegistryPhase::ParityGate, RegistryStatus::Verified)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_status_supports_full_lifecycle_and_exclusion() {
        let statuses = [
            RegistryStatus::Pending,
            RegistryStatus::Mapped,
            RegistryStatus::Structured,
            RegistryStatus::Implemented,
            RegistryStatus::Wired,
            RegistryStatus::Verified,
            RegistryStatus::Excluded,
        ];

        let json = serde_json::to_string(&statuses).unwrap();
        let decoded: Vec<RegistryStatus> = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, statuses);
        assert!(json.contains("\"EXCLUDED\""));
        assert!(json.contains("\"VERIFIED\""));
    }

    #[test]
    fn coverage_registry_snapshot_round_trips_through_json() {
        let snapshot = CoverageRegistrySnapshot {
            entities: vec![
                RegistryEntity {
                    id: RegistryEntityId("entity.module.users".into()),
                    source_name: "users.py".into(),
                    kind: RegistryEntityKind::Module,
                    trace_level: TraceLevel::Module,
                    phase: RegistryPhase::Discovery,
                    status: RegistryStatus::Pending,
                    source_location: Some("src/users.py".into()),
                    omission_categories: vec![OmissionCategory::Configuration],
                },
                RegistryEntity {
                    id: RegistryEntityId("entity.endpoint.create_user".into()),
                    source_name: "create_user".into(),
                    kind: RegistryEntityKind::Endpoint,
                    trace_level: TraceLevel::Endpoint,
                    phase: RegistryPhase::Integration,
                    status: RegistryStatus::Wired,
                    source_location: Some("src/users.py:42".into()),
                    omission_categories: vec![OmissionCategory::Middleware],
                },
            ],
            mappings: vec![RegistryMapping {
                id: MappingId("mapping.users.module".into()),
                entity_id: RegistryEntityId("entity.module.users".into()),
                phase: RegistryPhase::Mapping,
                target_name: "users".into(),
                target_location: Some("internal/users".into()),
            }],
            exclusions: vec![RegistryExclusion {
                id: ExclusionId("exclusion.legacy.signal".into()),
                entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
                phase: RegistryPhase::ParityGate,
                justification: "legacy webhook disabled in target deployment".into(),
                approved_by: Some("reviewer-1".into()),
            }],
            trace_links: vec![
                RegistryTraceLink {
                    id: TraceLinkId("trace.module.users.forward".into()),
                    from_entity_id: RegistryEntityId("entity.module.users".into()),
                    to_entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
                    phase: RegistryPhase::Mapping,
                    direction: TraceLinkDirection::Forward,
                },
                RegistryTraceLink {
                    id: TraceLinkId("trace.endpoint.create_user.reverse".into()),
                    from_entity_id: RegistryEntityId("entity.module.users".into()),
                    to_entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
                    phase: RegistryPhase::Integration,
                    direction: TraceLinkDirection::Reverse,
                },
            ],
            transition_records: vec![RegistryTransitionRecord {
                id: TransitionRecordId("transition.users.pending_to_mapped".into()),
                entity_id: RegistryEntityId("entity.module.users".into()),
                phase: RegistryPhase::Mapping,
                from_status: RegistryStatus::Pending,
                to_status: RegistryStatus::Mapped,
                reason: Some("module mapped to Go package".into()),
            }],
        };

        let json = serde_json::to_string(&snapshot).unwrap();
        let decoded: CoverageRegistrySnapshot = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, snapshot);
        assert!(json.contains("\"trace_level\":\"ENDPOINT\""));
        assert!(json.contains("\"status\":\"WIRED\""));
    }

    #[test]
    fn trace_level_covers_all_six_required_levels() {
        let levels = [
            TraceLevel::Module,
            TraceLevel::Type,
            TraceLevel::Function,
            TraceLevel::Endpoint,
            TraceLevel::Branch,
            TraceLevel::SideEffect,
        ];

        let json = serde_json::to_string(&levels).unwrap();
        let decoded: Vec<TraceLevel> = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, levels);
        assert!(json.contains("\"SIDE_EFFECT\""));
    }

    #[test]
    fn traceability_validation_accepts_verified_and_excluded_entities_with_links() {
        let snapshot = traceable_snapshot();
        assert_eq!(snapshot.validate_traceability(), Ok(()));
    }

    #[test]
    fn traceability_validation_rejects_missing_forward_trace() {
        let mut snapshot = traceable_snapshot();
        snapshot
            .trace_links
            .retain(|link| link.direction != TraceLinkDirection::Forward);

        let error = snapshot.validate_traceability().unwrap_err();

        assert_eq!(
            error,
            RegistryTraceabilityError::MissingForwardTrace {
                entity_id: "entity.module.users".into(),
            }
        );
    }

    #[test]
    fn traceability_validation_rejects_unresolved_non_excluded_entity() {
        let mut snapshot = traceable_snapshot();
        snapshot.entities[0].status = RegistryStatus::Mapped;
        snapshot.entities[0].phase = RegistryPhase::Mapping;

        let error = snapshot.validate_traceability().unwrap_err();

        assert_eq!(
            error,
            RegistryTraceabilityError::UnresolvedEntity {
                entity_id: "entity.module.users".into(),
                status: RegistryStatus::Mapped,
            }
        );
    }

    #[test]
    fn traceability_validation_rejects_unknown_trace_entity() {
        let mut snapshot = traceable_snapshot();
        snapshot.trace_links.push(RegistryTraceLink {
            id: TraceLinkId("trace.unknown".into()),
            from_entity_id: RegistryEntityId("entity.missing".into()),
            to_entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
            phase: RegistryPhase::Mapping,
            direction: TraceLinkDirection::Forward,
        });

        let error = snapshot.validate_traceability().unwrap_err();

        assert_eq!(
            error,
            RegistryTraceabilityError::UnknownTraceEntity {
                trace_link_id: "trace.unknown".into(),
                entity_id: "entity.missing".into(),
            }
        );
    }

    #[test]
    fn registry_entity_allows_forward_progression() {
        let mut entity = sample_entity();

        entity
            .transition_to(RegistryPhase::Mapping, RegistryStatus::Mapped)
            .unwrap();
        entity
            .transition_to(RegistryPhase::Restructure, RegistryStatus::Structured)
            .unwrap();
        entity
            .transition_to(RegistryPhase::ModuleTransform, RegistryStatus::Implemented)
            .unwrap();
        entity
            .transition_to(RegistryPhase::Integration, RegistryStatus::Wired)
            .unwrap();
        entity
            .transition_to(RegistryPhase::ParityGate, RegistryStatus::Verified)
            .unwrap();

        assert_eq!(entity.status, RegistryStatus::Verified);
        assert_eq!(entity.phase, RegistryPhase::ParityGate);
    }

    #[test]
    fn registry_entity_rejects_backward_transition() {
        let mut entity = sample_entity();
        entity
            .transition_to(RegistryPhase::Mapping, RegistryStatus::Mapped)
            .unwrap();

        let error = entity
            .transition_to(RegistryPhase::Discovery, RegistryStatus::Pending)
            .unwrap_err();

        assert_eq!(
            error,
            RegistryLifecycleError::InvalidStatusTransition {
                entity_id: "entity.module.users".into(),
                from: RegistryStatus::Mapped,
                to: RegistryStatus::Pending,
            }
        );
    }

    #[test]
    fn registry_entity_requires_matching_phase_and_status() {
        let mut entity = sample_entity();

        let error = entity
            .transition_to(RegistryPhase::Integration, RegistryStatus::Mapped)
            .unwrap_err();

        assert_eq!(
            error,
            RegistryLifecycleError::PhaseStatusMismatch {
                entity_id: "entity.module.users".into(),
                phase: RegistryPhase::Integration,
                status: RegistryStatus::Mapped,
            }
        );
    }

    #[test]
    fn exclusion_requires_approval_and_justification() {
        let mut entity = sample_entity();
        let exclusion = RegistryExclusion {
            id: ExclusionId("exclusion.users".into()),
            entity_id: RegistryEntityId("entity.module.users".into()),
            phase: RegistryPhase::Mapping,
            justification: " ".into(),
            approved_by: None,
        };

        let error = entity.apply_exclusion(&exclusion).unwrap_err();

        assert_eq!(
            error,
            RegistryLifecycleError::MissingExclusionJustification {
                entity_id: "entity.module.users".into(),
            }
        );
    }

    #[test]
    fn approved_exclusion_moves_entity_to_excluded() {
        let mut entity = sample_entity();
        let exclusion = RegistryExclusion {
            id: ExclusionId("exclusion.users".into()),
            entity_id: RegistryEntityId("entity.module.users".into()),
            phase: RegistryPhase::Mapping,
            justification: "legacy endpoint intentionally removed".into(),
            approved_by: Some("reviewer-1".into()),
        };

        entity.apply_exclusion(&exclusion).unwrap();

        assert_eq!(entity.status, RegistryStatus::Excluded);
        assert_eq!(entity.phase, RegistryPhase::Mapping);
    }

    fn sample_entity() -> RegistryEntity {
        RegistryEntity {
            id: RegistryEntityId("entity.module.users".into()),
            source_name: "users.py".into(),
            kind: RegistryEntityKind::Module,
            trace_level: TraceLevel::Module,
            phase: RegistryPhase::Discovery,
            status: RegistryStatus::Pending,
            source_location: Some("src/users.py".into()),
            omission_categories: vec![],
        }
    }

    fn traceable_snapshot() -> CoverageRegistrySnapshot {
        CoverageRegistrySnapshot {
            entities: vec![
                RegistryEntity {
                    id: RegistryEntityId("entity.module.users".into()),
                    source_name: "users.py".into(),
                    kind: RegistryEntityKind::Module,
                    trace_level: TraceLevel::Module,
                    phase: RegistryPhase::ParityGate,
                    status: RegistryStatus::Verified,
                    source_location: Some("src/users.py".into()),
                    omission_categories: vec![],
                },
                RegistryEntity {
                    id: RegistryEntityId("entity.endpoint.create_user".into()),
                    source_name: "create_user".into(),
                    kind: RegistryEntityKind::Endpoint,
                    trace_level: TraceLevel::Endpoint,
                    phase: RegistryPhase::ParityGate,
                    status: RegistryStatus::Verified,
                    source_location: Some("src/users.py:42".into()),
                    omission_categories: vec![OmissionCategory::Middleware],
                },
                RegistryEntity {
                    id: RegistryEntityId("entity.endpoint.legacy_webhook".into()),
                    source_name: "legacy_webhook".into(),
                    kind: RegistryEntityKind::Endpoint,
                    trace_level: TraceLevel::Endpoint,
                    phase: RegistryPhase::Mapping,
                    status: RegistryStatus::Excluded,
                    source_location: Some("src/users.py:73".into()),
                    omission_categories: vec![OmissionCategory::BackgroundJob],
                },
            ],
            mappings: vec![RegistryMapping {
                id: MappingId("mapping.users".into()),
                entity_id: RegistryEntityId("entity.module.users".into()),
                phase: RegistryPhase::Mapping,
                target_name: "users".into(),
                target_location: Some("internal/users".into()),
            }],
            exclusions: vec![RegistryExclusion {
                id: ExclusionId("exclusion.legacy_webhook".into()),
                entity_id: RegistryEntityId("entity.endpoint.legacy_webhook".into()),
                phase: RegistryPhase::Mapping,
                justification: "legacy webhook removed from product scope".into(),
                approved_by: Some("reviewer-1".into()),
            }],
            trace_links: vec![
                RegistryTraceLink {
                    id: TraceLinkId("trace.users.forward".into()),
                    from_entity_id: RegistryEntityId("entity.module.users".into()),
                    to_entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
                    phase: RegistryPhase::Mapping,
                    direction: TraceLinkDirection::Forward,
                },
                RegistryTraceLink {
                    id: TraceLinkId("trace.users.reverse".into()),
                    from_entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
                    to_entity_id: RegistryEntityId("entity.module.users".into()),
                    phase: RegistryPhase::ParityGate,
                    direction: TraceLinkDirection::Reverse,
                },
                RegistryTraceLink {
                    id: TraceLinkId("trace.create_user.forward".into()),
                    from_entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
                    to_entity_id: RegistryEntityId("entity.module.users".into()),
                    phase: RegistryPhase::Integration,
                    direction: TraceLinkDirection::Forward,
                },
                RegistryTraceLink {
                    id: TraceLinkId("trace.create_user.reverse".into()),
                    from_entity_id: RegistryEntityId("entity.module.users".into()),
                    to_entity_id: RegistryEntityId("entity.endpoint.create_user".into()),
                    phase: RegistryPhase::ParityGate,
                    direction: TraceLinkDirection::Reverse,
                },
            ],
            transition_records: vec![
                RegistryTransitionRecord {
                    id: TransitionRecordId("transition.users.pending_to_mapped".into()),
                    entity_id: RegistryEntityId("entity.module.users".into()),
                    phase: RegistryPhase::Mapping,
                    from_status: RegistryStatus::Pending,
                    to_status: RegistryStatus::Mapped,
                    reason: Some("module mapped to Go package".into()),
                },
                RegistryTransitionRecord {
                    id: TransitionRecordId("transition.users.wired_to_verified".into()),
                    entity_id: RegistryEntityId("entity.module.users".into()),
                    phase: RegistryPhase::ParityGate,
                    from_status: RegistryStatus::Wired,
                    to_status: RegistryStatus::Verified,
                    reason: Some("parity tests passed".into()),
                },
            ],
        }
    }
}
