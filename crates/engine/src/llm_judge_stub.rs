use crate::fuzzy::{
    FuzzyJudge, FuzzyJudgeError, JudgeCriterionResult, JudgeInput, JudgeOutput,
};

// ── Stub verdict configuration ────────────────────────────────────────────────

/// Controls what the stub judge returns.
///
/// This lets tests and sample pipelines exercise both the happy path (approved)
/// and the failure path (rejected) without any real LLM call.
#[derive(Debug, Clone, PartialEq)]
pub enum StubVerdict {
    /// The stub always returns an approved verdict.
    AlwaysApprove,
    /// The stub always returns a rejected verdict with the given summary.
    AlwaysReject { reason: String },
    /// The stub fails with an internal error bearing the given message.
    AlwaysError { message: String },
}

// ── LlmJudgeStub ─────────────────────────────────────────────────────────────

/// A configurable placeholder implementation of [`FuzzyJudge`].
///
/// Characteristics:
/// - Does not call any external service.
/// - Returns deterministic results based on the configured [`StubVerdict`].
/// - Marks its outputs clearly as stub responses so they are distinguishable in
///   run reports.
/// - Confidence is always 1.0 (stubs are certain about their fixed answer).
///
/// Replace this with a real provider-backed implementation when LLM integration
/// is required.  The core engine only depends on the [`FuzzyJudge`] trait, so
/// swapping in the real implementation requires no engine changes.
pub struct LlmJudgeStub {
    id: String,
    verdict: StubVerdict,
}

impl LlmJudgeStub {
    pub fn new(id: impl Into<String>, verdict: StubVerdict) -> Self {
        Self {
            id: id.into(),
            verdict,
        }
    }

    /// Convenience constructor for an always-approve stub.
    pub fn approve(id: impl Into<String>) -> Self {
        Self::new(id, StubVerdict::AlwaysApprove)
    }

    /// Convenience constructor for an always-reject stub.
    pub fn reject(id: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::new(id, StubVerdict::AlwaysReject { reason: reason.into() })
    }

    /// Convenience constructor for a stub that always errors.
    pub fn error(id: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(id, StubVerdict::AlwaysError { message: message.into() })
    }
}

impl FuzzyJudge for LlmJudgeStub {
    fn id(&self) -> &str {
        &self.id
    }

    fn judge(&self, input: &JudgeInput) -> Result<JudgeOutput, FuzzyJudgeError> {
        match &self.verdict {
            StubVerdict::AlwaysApprove => {
                let criterion_results = input
                    .criteria
                    .iter()
                    .map(|c| JudgeCriterionResult {
                        criterion: c.clone(),
                        passed: true,
                        explanation: "[stub] criterion approved".into(),
                    })
                    .collect();

                Ok(JudgeOutput {
                    approved: true,
                    criterion_results,
                    summary: format!("[stub:{}] approved — no real LLM was called", self.id),
                    confidence: 1.0,
                })
            }

            StubVerdict::AlwaysReject { reason } => {
                let criterion_results = input
                    .criteria
                    .iter()
                    .map(|c| JudgeCriterionResult {
                        criterion: c.clone(),
                        passed: false,
                        explanation: format!("[stub] criterion rejected: {reason}"),
                    })
                    .collect();

                Ok(JudgeOutput {
                    approved: false,
                    criterion_results,
                    summary: format!("[stub:{}] rejected — {reason}", self.id),
                    confidence: 1.0,
                })
            }

            StubVerdict::AlwaysError { message } => {
                Err(FuzzyJudgeError::JudgeFailed(format!(
                    "[stub:{}] {message}",
                    self.id
                )))
            }
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::fuzzy::{ConsensusNode, ConsensusStrategy};

    fn input_with_criteria(criteria: Vec<&str>) -> JudgeInput {
        JudgeInput {
            label: "test".into(),
            content: "fn foo() {}".into(),
            criteria: criteria.into_iter().map(String::from).collect(),
            metadata: BTreeMap::new(),
        }
    }

    fn empty_input() -> JudgeInput {
        input_with_criteria(vec![])
    }

    // --- AlwaysApprove ---

    #[test]
    fn approve_stub_returns_approved() {
        let stub = LlmJudgeStub::approve("stub-a");
        let out = stub.judge(&empty_input()).unwrap();
        assert!(out.approved);
        assert_eq!(out.confidence, 1.0);
        assert!(out.summary.contains("[stub:stub-a]"));
        assert!(out.summary.contains("no real LLM was called"));
    }

    #[test]
    fn approve_stub_marks_criteria_passed() {
        let stub = LlmJudgeStub::approve("s");
        let out = stub.judge(&input_with_criteria(vec!["crit-1", "crit-2"])).unwrap();
        assert_eq!(out.criterion_results.len(), 2);
        assert!(out.criterion_results.iter().all(|c| c.passed));
    }

    #[test]
    fn approve_stub_no_criteria_empty_results() {
        let stub = LlmJudgeStub::approve("s");
        let out = stub.judge(&empty_input()).unwrap();
        assert!(out.criterion_results.is_empty());
    }

    // --- AlwaysReject ---

    #[test]
    fn reject_stub_returns_not_approved() {
        let stub = LlmJudgeStub::reject("stub-r", "out of scope");
        let out = stub.judge(&empty_input()).unwrap();
        assert!(!out.approved);
        assert!(out.summary.contains("out of scope"));
    }

    #[test]
    fn reject_stub_marks_criteria_failed() {
        let stub = LlmJudgeStub::reject("s", "reason");
        let out = stub.judge(&input_with_criteria(vec!["must pass"])).unwrap();
        assert!(!out.criterion_results[0].passed);
        assert!(out.criterion_results[0].explanation.contains("reason"));
    }

    // --- AlwaysError ---

    #[test]
    fn error_stub_returns_error() {
        let stub = LlmJudgeStub::error("stub-e", "simulated timeout");
        let err = stub.judge(&empty_input());
        assert!(matches!(err, Err(FuzzyJudgeError::JudgeFailed(_))));
        if let Err(FuzzyJudgeError::JudgeFailed(msg)) = err {
            assert!(msg.contains("simulated timeout"));
            assert!(msg.contains("stub-e"));
        }
    }

    // --- id ---

    #[test]
    fn stub_id_is_stable() {
        let stub = LlmJudgeStub::approve("my-judge");
        assert_eq!(stub.id(), "my-judge");
    }

    // --- integration: stub inside a consensus node ---

    #[test]
    fn unanimous_consensus_with_two_approve_stubs() {
        let node = ConsensusNode::new(
            vec![
                Box::new(LlmJudgeStub::approve("j1")),
                Box::new(LlmJudgeStub::approve("j2")),
            ],
            ConsensusStrategy::Unanimous,
        );
        let result = node.evaluate(&empty_input()).unwrap();
        assert!(result.approved);
        assert_eq!(result.approved_count, 2);
    }

    #[test]
    fn majority_consensus_approve_beats_reject() {
        let node = ConsensusNode::new(
            vec![
                Box::new(LlmJudgeStub::approve("j1")),
                Box::new(LlmJudgeStub::approve("j2")),
                Box::new(LlmJudgeStub::reject("j3", "no")),
            ],
            ConsensusStrategy::Majority,
        );
        let result = node.evaluate(&empty_input()).unwrap();
        assert!(result.approved);
    }

    #[test]
    fn error_stub_in_panel_is_skipped_if_others_succeed() {
        let node = ConsensusNode::new(
            vec![
                Box::new(LlmJudgeStub::approve("j1")),
                Box::new(LlmJudgeStub::error("j2", "oops")),
            ],
            ConsensusStrategy::Any,
        );
        let result = node.evaluate(&empty_input()).unwrap();
        assert!(result.approved);
        assert_eq!(result.total_count, 1);
    }

    // --- StubVerdict::new constructor ---

    #[test]
    fn new_constructor_with_always_approve() {
        let stub = LlmJudgeStub::new("x", StubVerdict::AlwaysApprove);
        let out = stub.judge(&empty_input()).unwrap();
        assert!(out.approved);
    }
}
