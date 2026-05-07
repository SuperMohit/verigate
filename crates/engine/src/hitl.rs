use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use verigate_core::{DependencyAnalysis, GateId, NodeId, OmissionCategory, RegistryEntityId, TraceLevel};

use crate::ExecutionAction;

// ── Identity types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReviewItemId(pub String);

// ── Why a node was put into the review queue ──────────────────────────────────

/// All reasons a work item can be routed to the HITL review queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewReason {
    /// A gate failed and the failure policy determined `HoldForReview`.
    GateFailure {
        gate_id: GateId,
        node_id: NodeId,
        determined_action: ExecutionAction,
    },
    /// A dominator node requires explicit human sign-off before downstream
    /// execution can continue.
    DominatorDecision { node_id: NodeId },
    /// An entity remains unresolved (not VERIFIED or EXCLUDED) at a trace level
    /// that requires human review (levels 4–6).
    UnresolvedTraceViolation {
        entity_id: RegistryEntityId,
        trace_level: TraceLevel,
    },
    /// A dangerous omission category was detected and has not been cleared by a
    /// prior gate pass.
    DangerousOmissionCategory {
        entity_id: RegistryEntityId,
        categories: Vec<OmissionCategory>,
    },
    /// A proposed entity exclusion needs human justification before it is
    /// recorded in the registry.
    ExclusionRequest {
        entity_id: RegistryEntityId,
        proposed_justification: String,
    },
    /// A Python dependency (Tier 2 or Tier 3) needs a Go equivalent chosen
    /// before the mapping phase can proceed.
    ///
    /// - Tier 2: `analysis.recommended_option` is pre-filled; human can
    ///   accept with one keystroke.
    /// - Tier 3: `analysis.recommended_option` is `None`; human must read the
    ///   analysis and actively pick.
    DependencyDecision {
        analysis: Box<DependencyAnalysis>,
    },
}

// ── What a reviewer can do ────────────────────────────────────────────────────

/// The decision a human reviewer records for a queued item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewDecision {
    /// The reviewer accepts the current state; execution may proceed.
    Approved,
    /// The reviewer rejects the current state; the run should stop.
    Rejected,
    /// The reviewer requests that the node be re-queued for execution.
    Retry,
    /// The reviewer explicitly excludes the entity with a recorded justification.
    Exclude { justification: String },
}

// ── Review item lifecycle ─────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewItemStatus {
    Pending,
    Resolved,
}

/// A single item in the HITL review queue.
#[derive(Debug, Clone)]
pub struct ReviewItem {
    pub id: ReviewItemId,
    pub reason: ReviewReason,
    pub status: ReviewItemStatus,
    pub decision: Option<ReviewDecision>,
    /// Free-form rationale recorded by the reviewer alongside their decision.
    pub rationale: Option<String>,
}

impl ReviewItem {
    fn new(id: ReviewItemId, reason: ReviewReason) -> Self {
        Self {
            id,
            reason,
            status: ReviewItemStatus::Pending,
            decision: None,
            rationale: None,
        }
    }
}

// ── Review queue ──────────────────────────────────────────────────────────────

/// In-memory HITL review queue.
///
/// Items are appended when the failure policy routes a result to `HoldForReview`
/// or when the engine encounters a dominator, unresolved trace violation,
/// dangerous omission category, or an exclusion request.
///
/// A reviewer resolves each item by calling `resolve`.  The queue tracks all
/// items (both pending and resolved) so the full audit trail is preserved.
pub struct HitlReviewQueue {
    items: HashMap<ReviewItemId, ReviewItem>,
    next_seq: u64,
}

impl HitlReviewQueue {
    pub fn new() -> Self {
        Self {
            items: HashMap::new(),
            next_seq: 1,
        }
    }

    /// Add a new pending item to the queue and return its generated ID.
    pub fn enqueue(&mut self, reason: ReviewReason) -> ReviewItemId {
        let id = ReviewItemId(format!("review-{:06}", self.next_seq));
        self.next_seq += 1;
        let item = ReviewItem::new(id.clone(), reason);
        self.items.insert(id.clone(), item);
        id
    }

    /// Record a reviewer decision for the given item.
    ///
    /// Returns `Err` if the item does not exist or is already resolved.
    pub fn resolve(
        &mut self,
        id: &ReviewItemId,
        decision: ReviewDecision,
        rationale: Option<String>,
    ) -> Result<(), HitlError> {
        let item = self
            .items
            .get_mut(id)
            .ok_or_else(|| HitlError::ItemNotFound(id.clone()))?;

        if item.status == ReviewItemStatus::Resolved {
            return Err(HitlError::AlreadyResolved(id.clone()));
        }

        item.status = ReviewItemStatus::Resolved;
        item.decision = Some(decision);
        item.rationale = rationale;
        Ok(())
    }

    /// Return all pending items (unresolved).
    pub fn pending(&self) -> Vec<&ReviewItem> {
        self.items
            .values()
            .filter(|i| i.status == ReviewItemStatus::Pending)
            .collect()
    }

    /// Return all resolved items.
    pub fn resolved(&self) -> Vec<&ReviewItem> {
        self.items
            .values()
            .filter(|i| i.status == ReviewItemStatus::Resolved)
            .collect()
    }

    /// Look up a specific item.
    pub fn get(&self, id: &ReviewItemId) -> Option<&ReviewItem> {
        self.items.get(id)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl Default for HitlReviewQueue {
    fn default() -> Self {
        Self::new()
    }
}

// ── Errors ────────────────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum HitlError {
    ItemNotFound(ReviewItemId),
    AlreadyResolved(ReviewItemId),
}

impl std::fmt::Display for HitlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HitlError::ItemNotFound(id) => write!(f, "review item not found: {}", id.0),
            HitlError::AlreadyResolved(id) => {
                write!(f, "review item already resolved: {}", id.0)
            }
        }
    }
}

impl std::error::Error for HitlError {}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::{GateId, NodeId, OmissionCategory, TraceLevel};

    fn gate_failure_reason() -> ReviewReason {
        ReviewReason::GateFailure {
            gate_id: GateId("gate-completeness".into()),
            node_id: NodeId("node-transform".into()),
            determined_action: ExecutionAction::HoldForReview,
        }
    }

    fn entity_id() -> RegistryEntityId {
        RegistryEntityId("entity-auth-middleware".into())
    }

    // --- enqueue ---

    #[test]
    fn enqueue_creates_pending_item() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(gate_failure_reason());
        let item = q.get(&id).unwrap();
        assert_eq!(item.status, ReviewItemStatus::Pending);
        assert!(item.decision.is_none());
    }

    #[test]
    fn enqueue_assigns_sequential_ids() {
        let mut q = HitlReviewQueue::new();
        let id1 = q.enqueue(gate_failure_reason());
        let id2 = q.enqueue(gate_failure_reason());
        assert_eq!(id1.0, "review-000001");
        assert_eq!(id2.0, "review-000002");
    }

    #[test]
    fn enqueue_multiple_items_all_pending() {
        let mut q = HitlReviewQueue::new();
        q.enqueue(gate_failure_reason());
        q.enqueue(gate_failure_reason());
        q.enqueue(gate_failure_reason());
        assert_eq!(q.pending().len(), 3);
        assert_eq!(q.resolved().len(), 0);
    }

    // --- resolve: Approved ---

    #[test]
    fn resolve_approved_marks_resolved() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(gate_failure_reason());
        q.resolve(&id, ReviewDecision::Approved, Some("looks fine".into()))
            .unwrap();
        let item = q.get(&id).unwrap();
        assert_eq!(item.status, ReviewItemStatus::Resolved);
        assert_eq!(item.decision, Some(ReviewDecision::Approved));
        assert_eq!(item.rationale.as_deref(), Some("looks fine"));
    }

    #[test]
    fn resolved_item_moves_to_resolved_list() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(gate_failure_reason());
        q.resolve(&id, ReviewDecision::Approved, None).unwrap();
        assert_eq!(q.pending().len(), 0);
        assert_eq!(q.resolved().len(), 1);
    }

    // --- resolve: Rejected ---

    #[test]
    fn resolve_rejected_records_decision() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(gate_failure_reason());
        q.resolve(&id, ReviewDecision::Rejected, Some("unacceptable diff".into()))
            .unwrap();
        let item = q.get(&id).unwrap();
        assert_eq!(item.decision, Some(ReviewDecision::Rejected));
    }

    // --- resolve: Retry ---

    #[test]
    fn resolve_retry_records_decision() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(gate_failure_reason());
        q.resolve(&id, ReviewDecision::Retry, None).unwrap();
        let item = q.get(&id).unwrap();
        assert_eq!(item.decision, Some(ReviewDecision::Retry));
    }

    // --- resolve: Exclude ---

    #[test]
    fn resolve_exclude_records_justification() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(ReviewReason::ExclusionRequest {
            entity_id: entity_id(),
            proposed_justification: "not needed in target".into(),
        });
        q.resolve(
            &id,
            ReviewDecision::Exclude {
                justification: "confirmed out of scope".into(),
            },
            Some("PM signed off".into()),
        )
        .unwrap();
        let item = q.get(&id).unwrap();
        if let Some(ReviewDecision::Exclude { justification }) = &item.decision {
            assert_eq!(justification, "confirmed out of scope");
        } else {
            panic!("expected Exclude decision");
        }
    }

    // --- error cases ---

    #[test]
    fn resolve_unknown_id_returns_error() {
        let mut q = HitlReviewQueue::new();
        let unknown = ReviewItemId("review-999999".into());
        let result = q.resolve(&unknown, ReviewDecision::Approved, None);
        assert!(matches!(result, Err(HitlError::ItemNotFound(_))));
    }

    #[test]
    fn resolve_already_resolved_returns_error() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(gate_failure_reason());
        q.resolve(&id, ReviewDecision::Approved, None).unwrap();
        let result = q.resolve(&id, ReviewDecision::Retry, None);
        assert!(matches!(result, Err(HitlError::AlreadyResolved(_))));
    }

    // --- reason variants ---

    #[test]
    fn dominator_decision_reason_roundtrips() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(ReviewReason::DominatorDecision {
            node_id: NodeId("node-root".into()),
        });
        q.resolve(&id, ReviewDecision::Approved, None).unwrap();
        assert_eq!(q.resolved().len(), 1);
    }

    #[test]
    fn unresolved_trace_violation_reason_roundtrips() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(ReviewReason::UnresolvedTraceViolation {
            entity_id: entity_id(),
            trace_level: TraceLevel::Endpoint,
        });
        q.resolve(&id, ReviewDecision::Approved, None).unwrap();
        assert_eq!(q.resolved().len(), 1);
    }

    #[test]
    fn dangerous_omission_category_reason_roundtrips() {
        let mut q = HitlReviewQueue::new();
        let id = q.enqueue(ReviewReason::DangerousOmissionCategory {
            entity_id: entity_id(),
            categories: vec![OmissionCategory::BackgroundJob, OmissionCategory::SideEffect],
        });
        q.resolve(&id, ReviewDecision::Approved, None).unwrap();
        assert_eq!(q.resolved().len(), 1);
    }

    // --- mixed pending/resolved ---

    #[test]
    fn partial_resolution_splits_correctly() {
        let mut q = HitlReviewQueue::new();
        let id1 = q.enqueue(gate_failure_reason());
        let _id2 = q.enqueue(gate_failure_reason());
        q.resolve(&id1, ReviewDecision::Approved, None).unwrap();
        assert_eq!(q.pending().len(), 1);
        assert_eq!(q.resolved().len(), 1);
        assert_eq!(q.len(), 2);
    }
}
