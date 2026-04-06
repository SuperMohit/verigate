use serde::{Deserialize, Serialize};
use verigate_core::{GateSeverity, GateStatus, OmissionCategory, TraceLevel};

use crate::GateExecutionResult;

/// The action the engine takes after evaluating a gate result against the failure policy.
///
/// See ADR-006 for the policy table and the rationale behind each action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionAction {
    /// Proceed; record the result but do not block downstream nodes.
    Continue,
    /// Proceed; record the result and surface it in the run report.
    ContinueWithWarning,
    /// Re-queue the node for execution, up to the configured retry limit.
    RetryNode,
    /// Block downstream nodes; route to the HITL review queue.
    HoldForReview,
    /// Stop the run immediately; mark all pending nodes as Cancelled.
    FailRun,
}

/// Categories that receive elevated scrutiny per ADR-005 / ADR-006.
fn is_elevated(category: &OmissionCategory) -> bool {
    matches!(
        category,
        OmissionCategory::BackgroundJob
            | OmissionCategory::ErrorHandler
            | OmissionCategory::Middleware
            | OmissionCategory::SideEffect
    )
}

/// Returns true when *any* category in the slice is elevated.
fn has_elevated_category(categories: &[OmissionCategory]) -> bool {
    categories.iter().any(is_elevated)
}

/// Returns true when the trace level is 4, 5, or 6 (Endpoint / Branch / SideEffect).
fn is_elevated_trace_level(trace_level: Option<TraceLevel>) -> bool {
    matches!(
        trace_level,
        Some(TraceLevel::Endpoint) | Some(TraceLevel::Branch) | Some(TraceLevel::SideEffect)
    )
}

/// Evaluates a gate result against the static failure-policy table from ADR-006.
///
/// Rules are evaluated in priority order; the first match wins.
///
/// * `result`            — the gate execution result (status + severity)
/// * `trace_level`       — trace level of the entity the gate ran against, if known
/// * `omission_categories` — omission labels on the entity, if any
pub fn determine_action(
    result: &GateExecutionResult,
    trace_level: Option<TraceLevel>,
    omission_categories: &[OmissionCategory],
) -> ExecutionAction {
    use ExecutionAction::*;

    match (result.status, result.severity) {
        // PASSED always continues.
        (GateStatus::Passed, _) => Continue,

        // WARNING at Info or Warning severity: surface but keep going.
        (GateStatus::Warning, GateSeverity::Info) | (GateStatus::Warning, GateSeverity::Warning) => {
            ContinueWithWarning
        }

        // WARNING at Error or Critical: hold for human review.
        (GateStatus::Warning, GateSeverity::Error)
        | (GateStatus::Warning, GateSeverity::Critical) => HoldForReview,

        // FAILED at Info: treat as a soft warning, keep going.
        (GateStatus::Failed, GateSeverity::Info) => ContinueWithWarning,

        // FAILED at Warning: retry unless the entity carries elevated scrutiny.
        (GateStatus::Failed, GateSeverity::Warning) => {
            if has_elevated_category(omission_categories) || is_elevated_trace_level(trace_level) {
                HoldForReview
            } else {
                RetryNode
            }
        }

        // FAILED at Error: always hold for review.
        (GateStatus::Failed, GateSeverity::Error) => HoldForReview,

        // FAILED at Critical: stop the entire run.
        (GateStatus::Failed, GateSeverity::Critical) => FailRun,

        // Pending is not a terminal gate status; treat conservatively.
        (GateStatus::Pending, _) => HoldForReview,
    }
}

/// Convenience wrapper that applies the elevated-trace-level override after the base action.
///
/// Per ADR-006, `HoldForReview` overrides `RetryNode` for trace levels 4–6.  The
/// `determine_action` function already incorporates this rule, but this wrapper makes the
/// override explicit for call sites that have already computed a base action.
pub fn apply_trace_level_override(
    base_action: ExecutionAction,
    trace_level: Option<TraceLevel>,
) -> ExecutionAction {
    if base_action == ExecutionAction::RetryNode && is_elevated_trace_level(trace_level) {
        ExecutionAction::HoldForReview
    } else {
        base_action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::{GateSeverity, GateStatus};

    fn result(status: GateStatus, severity: GateSeverity) -> GateExecutionResult {
        GateExecutionResult {
            status,
            severity,
            evidence: vec![],
        }
    }

    // --- PASSED ---

    #[test]
    fn passed_always_continues() {
        for sev in [
            GateSeverity::Info,
            GateSeverity::Warning,
            GateSeverity::Error,
            GateSeverity::Critical,
        ] {
            assert_eq!(
                determine_action(&result(GateStatus::Passed, sev), None, &[]),
                ExecutionAction::Continue,
                "PASSED/{sev:?} should Continue"
            );
        }
    }

    // --- WARNING ---

    #[test]
    fn warning_info_continues_with_warning() {
        assert_eq!(
            determine_action(&result(GateStatus::Warning, GateSeverity::Info), None, &[]),
            ExecutionAction::ContinueWithWarning
        );
    }

    #[test]
    fn warning_warning_continues_with_warning() {
        assert_eq!(
            determine_action(
                &result(GateStatus::Warning, GateSeverity::Warning),
                None,
                &[]
            ),
            ExecutionAction::ContinueWithWarning
        );
    }

    #[test]
    fn warning_error_holds_for_review() {
        assert_eq!(
            determine_action(
                &result(GateStatus::Warning, GateSeverity::Error),
                None,
                &[]
            ),
            ExecutionAction::HoldForReview
        );
    }

    #[test]
    fn warning_critical_holds_for_review() {
        assert_eq!(
            determine_action(
                &result(GateStatus::Warning, GateSeverity::Critical),
                None,
                &[]
            ),
            ExecutionAction::HoldForReview
        );
    }

    // --- FAILED ---

    #[test]
    fn failed_info_continues_with_warning() {
        assert_eq!(
            determine_action(&result(GateStatus::Failed, GateSeverity::Info), None, &[]),
            ExecutionAction::ContinueWithWarning
        );
    }

    #[test]
    fn failed_warning_non_elevated_retries() {
        // No elevated omission category, no elevated trace level → RetryNode
        assert_eq!(
            determine_action(
                &result(GateStatus::Failed, GateSeverity::Warning),
                Some(TraceLevel::Function),
                &[OmissionCategory::Configuration],
            ),
            ExecutionAction::RetryNode
        );
    }

    #[test]
    fn failed_warning_no_context_retries() {
        assert_eq!(
            determine_action(
                &result(GateStatus::Failed, GateSeverity::Warning),
                None,
                &[],
            ),
            ExecutionAction::RetryNode
        );
    }

    #[test]
    fn failed_warning_elevated_omission_holds() {
        for cat in [
            OmissionCategory::BackgroundJob,
            OmissionCategory::ErrorHandler,
            OmissionCategory::Middleware,
            OmissionCategory::SideEffect,
        ] {
            assert_eq!(
                determine_action(
                    &result(GateStatus::Failed, GateSeverity::Warning),
                    None,
                    &[cat],
                ),
                ExecutionAction::HoldForReview,
                "{cat:?} should trigger HoldForReview"
            );
        }
    }

    #[test]
    fn failed_warning_elevated_trace_level_holds() {
        for level in [TraceLevel::Endpoint, TraceLevel::Branch, TraceLevel::SideEffect] {
            assert_eq!(
                determine_action(
                    &result(GateStatus::Failed, GateSeverity::Warning),
                    Some(level),
                    &[],
                ),
                ExecutionAction::HoldForReview,
                "trace level {level:?} should trigger HoldForReview"
            );
        }
    }

    #[test]
    fn failed_error_holds_for_review() {
        assert_eq!(
            determine_action(
                &result(GateStatus::Failed, GateSeverity::Error),
                None,
                &[]
            ),
            ExecutionAction::HoldForReview
        );
    }

    #[test]
    fn failed_critical_fails_run() {
        assert_eq!(
            determine_action(
                &result(GateStatus::Failed, GateSeverity::Critical),
                None,
                &[]
            ),
            ExecutionAction::FailRun
        );
    }

    // --- Trace-level override helper ---

    #[test]
    fn trace_level_override_converts_retry_to_hold() {
        assert_eq!(
            apply_trace_level_override(
                ExecutionAction::RetryNode,
                Some(TraceLevel::Endpoint),
            ),
            ExecutionAction::HoldForReview
        );
    }

    #[test]
    fn trace_level_override_leaves_other_actions_unchanged() {
        for action in [
            ExecutionAction::Continue,
            ExecutionAction::ContinueWithWarning,
            ExecutionAction::HoldForReview,
            ExecutionAction::FailRun,
        ] {
            assert_eq!(
                apply_trace_level_override(action, Some(TraceLevel::Endpoint)),
                action,
                "{action:?} should not be changed by the override"
            );
        }
    }

    #[test]
    fn trace_level_override_noop_for_non_elevated_level() {
        assert_eq!(
            apply_trace_level_override(
                ExecutionAction::RetryNode,
                Some(TraceLevel::Function),
            ),
            ExecutionAction::RetryNode
        );
    }

    // --- ImplicitBehavior is NOT in the elevated set ---

    #[test]
    fn implicit_behavior_alone_does_not_elevate() {
        assert_eq!(
            determine_action(
                &result(GateStatus::Failed, GateSeverity::Warning),
                None,
                &[OmissionCategory::ImplicitBehavior],
            ),
            ExecutionAction::RetryNode
        );
    }
}
