use std::collections::BTreeMap;


// ── Judge input / output types ────────────────────────────────────────────────

/// Structured input passed to a judge node.
///
/// All fields are plain data so the boundary can be used without any LLM
/// dependency.  Providers serialize this into whatever prompt format they
/// need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeInput {
    /// Human-readable label describing what is being judged.
    pub label: String,
    /// The artifact or text being evaluated, serialized as a string.
    pub content: String,
    /// Optional rubric or criteria the judge should apply.
    pub criteria: Vec<String>,
    /// Arbitrary structured metadata (e.g. source path, entity kind).
    pub metadata: BTreeMap<String, String>,
}

/// A single scored criterion returned by a judge node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeCriterionResult {
    pub criterion: String,
    /// True when the criterion was satisfied.
    pub passed: bool,
    pub explanation: String,
}

/// Structured output produced by a judge node.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgeOutput {
    /// Overall verdict: true when all criteria passed (or no criteria were
    /// specified).
    pub approved: bool,
    /// Per-criterion breakdown.  May be empty when no criteria were given.
    pub criterion_results: Vec<JudgeCriterionResult>,
    /// Human-readable summary of the verdict.
    pub summary: String,
    /// Confidence score in [0.0, 1.0] — use 1.0 for deterministic stubs.
    pub confidence: f32,
}

// ── Judge trait ───────────────────────────────────────────────────────────────

/// The trait that every judge or consensus node must implement.
///
/// Implementations may call an LLM, run a deterministic heuristic, or delegate
/// to a human reviewer.  The core engine only depends on this trait; no LLM
/// SDK is imported here.
pub trait FuzzyJudge: Send + Sync {
    /// A stable, unique identifier for this judge implementation.
    fn id(&self) -> &str;

    /// Evaluate the input and return a structured verdict.
    fn judge(&self, input: &JudgeInput) -> Result<JudgeOutput, FuzzyJudgeError>;
}

// ── Consensus node ────────────────────────────────────────────────────────────

/// Strategy for combining multiple judge verdicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsensusStrategy {
    /// All judges must approve.
    Unanimous,
    /// A simple majority (more than half) must approve.
    Majority,
    /// At least one judge must approve.
    Any,
}

/// Runs a panel of judges and combines their verdicts according to a strategy.
pub struct ConsensusNode {
    judges: Vec<Box<dyn FuzzyJudge>>,
    strategy: ConsensusStrategy,
}

impl ConsensusNode {
    pub fn new(judges: Vec<Box<dyn FuzzyJudge>>, strategy: ConsensusStrategy) -> Self {
        Self { judges, strategy }
    }

    /// Evaluate the input against all judges and apply the consensus strategy.
    pub fn evaluate(&self, input: &JudgeInput) -> Result<ConsensusResult, FuzzyJudgeError> {
        if self.judges.is_empty() {
            return Err(FuzzyJudgeError::NoPanelMembers);
        }

        let mut verdicts: Vec<IndividualVerdict> = Vec::new();
        let mut first_err: Option<FuzzyJudgeError> = None;

        for judge in &self.judges {
            match judge.judge(input) {
                Ok(output) => verdicts.push(IndividualVerdict {
                    judge_id: judge.id().to_string(),
                    output,
                }),
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }

        if verdicts.is_empty() {
            return Err(first_err.unwrap_or(FuzzyJudgeError::NoPanelMembers));
        }

        let total = verdicts.len();
        let approved_count = verdicts.iter().filter(|v| v.output.approved).count();

        let approved = match self.strategy {
            ConsensusStrategy::Unanimous => approved_count == total,
            ConsensusStrategy::Majority => approved_count * 2 > total,
            ConsensusStrategy::Any => approved_count > 0,
        };

        Ok(ConsensusResult {
            approved,
            strategy: self.strategy,
            verdicts,
            approved_count,
            total_count: total,
        })
    }
}

/// The verdict of a single panel member.
#[derive(Debug, Clone)]
pub struct IndividualVerdict {
    pub judge_id: String,
    pub output: JudgeOutput,
}

/// Combined result produced by a `ConsensusNode`.
#[derive(Debug, Clone)]
pub struct ConsensusResult {
    pub approved: bool,
    pub strategy: ConsensusStrategy,
    pub verdicts: Vec<IndividualVerdict>,
    pub approved_count: usize,
    pub total_count: usize,
}

// ── Errors ────────────────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum FuzzyJudgeError {
    /// The judge implementation returned an internal error.
    JudgeFailed(String),
    /// A consensus node was constructed with no panel members.
    NoPanelMembers,
}

impl std::fmt::Display for FuzzyJudgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FuzzyJudgeError::JudgeFailed(msg) => write!(f, "judge failed: {msg}"),
            FuzzyJudgeError::NoPanelMembers => write!(f, "consensus node has no panel members"),
        }
    }
}

impl std::error::Error for FuzzyJudgeError {}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_input() -> JudgeInput {
        JudgeInput {
            label: "sample check".into(),
            content: "fn hello() {}".into(),
            criteria: vec!["has a function".into()],
            metadata: BTreeMap::new(),
        }
    }

    /// A judge that always approves.
    struct AlwaysApprove;
    impl FuzzyJudge for AlwaysApprove {
        fn id(&self) -> &str {
            "always-approve"
        }
        fn judge(&self, input: &JudgeInput) -> Result<JudgeOutput, FuzzyJudgeError> {
            Ok(JudgeOutput {
                approved: true,
                criterion_results: input
                    .criteria
                    .iter()
                    .map(|c| JudgeCriterionResult {
                        criterion: c.clone(),
                        passed: true,
                        explanation: "approved".into(),
                    })
                    .collect(),
                summary: "all good".into(),
                confidence: 1.0,
            })
        }
    }

    /// A judge that always rejects.
    struct AlwaysReject;
    impl FuzzyJudge for AlwaysReject {
        fn id(&self) -> &str {
            "always-reject"
        }
        fn judge(&self, input: &JudgeInput) -> Result<JudgeOutput, FuzzyJudgeError> {
            Ok(JudgeOutput {
                approved: false,
                criterion_results: input
                    .criteria
                    .iter()
                    .map(|c| JudgeCriterionResult {
                        criterion: c.clone(),
                        passed: false,
                        explanation: "rejected".into(),
                    })
                    .collect(),
                summary: "not acceptable".into(),
                confidence: 1.0,
            })
        }
    }

    /// A judge that always errors.
    struct AlwaysError;
    impl FuzzyJudge for AlwaysError {
        fn id(&self) -> &str {
            "always-error"
        }
        fn judge(&self, _input: &JudgeInput) -> Result<JudgeOutput, FuzzyJudgeError> {
            Err(FuzzyJudgeError::JudgeFailed("simulated error".into()))
        }
    }

    // --- single-judge happy paths ---

    #[test]
    fn approve_judge_returns_approved() {
        let j = AlwaysApprove;
        let out = j.judge(&simple_input()).unwrap();
        assert!(out.approved);
        assert_eq!(out.confidence, 1.0);
    }

    #[test]
    fn reject_judge_returns_not_approved() {
        let j = AlwaysReject;
        let out = j.judge(&simple_input()).unwrap();
        assert!(!out.approved);
    }

    #[test]
    fn error_judge_propagates_error() {
        let j = AlwaysError;
        assert!(matches!(j.judge(&simple_input()), Err(FuzzyJudgeError::JudgeFailed(_))));
    }

    // --- consensus: Unanimous ---

    #[test]
    fn unanimous_all_approve() {
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysApprove), Box::new(AlwaysApprove)],
            ConsensusStrategy::Unanimous,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        assert!(result.approved);
        assert_eq!(result.approved_count, 2);
        assert_eq!(result.total_count, 2);
    }

    #[test]
    fn unanimous_one_rejects() {
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysApprove), Box::new(AlwaysReject)],
            ConsensusStrategy::Unanimous,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        assert!(!result.approved);
    }

    // --- consensus: Majority ---

    #[test]
    fn majority_two_approve_one_rejects() {
        let node = ConsensusNode::new(
            vec![
                Box::new(AlwaysApprove),
                Box::new(AlwaysApprove),
                Box::new(AlwaysReject),
            ],
            ConsensusStrategy::Majority,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        assert!(result.approved);
        assert_eq!(result.approved_count, 2);
    }

    #[test]
    fn majority_tie_fails() {
        // 1 approve, 1 reject → not strictly more than half
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysApprove), Box::new(AlwaysReject)],
            ConsensusStrategy::Majority,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        assert!(!result.approved);
    }

    #[test]
    fn majority_all_reject() {
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysReject), Box::new(AlwaysReject)],
            ConsensusStrategy::Majority,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        assert!(!result.approved);
    }

    // --- consensus: Any ---

    #[test]
    fn any_one_approve_suffices() {
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysReject), Box::new(AlwaysApprove)],
            ConsensusStrategy::Any,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        assert!(result.approved);
    }

    #[test]
    fn any_all_reject_fails() {
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysReject), Box::new(AlwaysReject)],
            ConsensusStrategy::Any,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        assert!(!result.approved);
    }

    // --- error handling ---

    #[test]
    fn consensus_skips_erroring_judge_if_others_succeed() {
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysApprove), Box::new(AlwaysError)],
            ConsensusStrategy::Any,
        );
        let result = node.evaluate(&simple_input()).unwrap();
        // AlwaysApprove voted yes → Any strategy approves
        assert!(result.approved);
        assert_eq!(result.total_count, 1); // only 1 succeeded
    }

    #[test]
    fn consensus_all_error_propagates_first_error() {
        let node = ConsensusNode::new(
            vec![Box::new(AlwaysError), Box::new(AlwaysError)],
            ConsensusStrategy::Unanimous,
        );
        let err = node.evaluate(&simple_input());
        assert!(matches!(err, Err(FuzzyJudgeError::JudgeFailed(_))));
    }

    #[test]
    fn consensus_empty_panel_errors() {
        let node = ConsensusNode::new(vec![], ConsensusStrategy::Unanimous);
        let err = node.evaluate(&simple_input());
        assert!(matches!(err, Err(FuzzyJudgeError::NoPanelMembers)));
    }

    // --- criterion results ---

    #[test]
    fn approve_judge_populates_criterion_results() {
        let mut input = simple_input();
        input.criteria = vec!["criterion-a".into(), "criterion-b".into()];
        let out = AlwaysApprove.judge(&input).unwrap();
        assert_eq!(out.criterion_results.len(), 2);
        assert!(out.criterion_results.iter().all(|c| c.passed));
    }

    #[test]
    fn reject_judge_marks_criteria_failed() {
        let mut input = simple_input();
        input.criteria = vec!["must pass".into()];
        let out = AlwaysReject.judge(&input).unwrap();
        assert!(!out.criterion_results[0].passed);
    }
}
