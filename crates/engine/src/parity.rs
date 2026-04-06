/// Parity-oriented test scaffolding for VeriGate.
///
/// Provides two complementary harnesses:
///
/// * [`DifferentialHarness`] — runs the same computation twice (or two variants)
///   and compares their outputs.  Used to assert determinism and to detect
///   divergence between two executable branches.
///
/// * [`ReplayHarness`] — serializes the output of a computation into a
///   [`ReplaySnapshot`], then re-runs the computation and asserts the result
///   matches.  Used for regression checks and golden-file comparisons.
use serde::{de::DeserializeOwned, Serialize};
use std::fmt;

// ---------------------------------------------------------------------------
// Differential harness
// ---------------------------------------------------------------------------

/// A single labeled execution result captured for differential comparison.
#[derive(Debug, Clone)]
pub struct DifferentialSide<T> {
    pub label: String,
    pub output: T,
    pub serialized: String,
}

/// Records of each field that differed between the two sides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DifferentialViolation {
    pub path: String,
    pub left_value: String,
    pub right_value: String,
}

impl fmt::Display for DifferentialViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "parity violation at '{}': left={:?} right={:?}",
            self.path, self.left_value, self.right_value
        )
    }
}

/// The outcome of a differential comparison.
#[derive(Debug, Clone)]
pub struct DifferentialReport {
    pub left_label: String,
    pub right_label: String,
    pub violations: Vec<DifferentialViolation>,
}

impl DifferentialReport {
    /// `true` when both sides produced identical serialised output.
    pub fn is_parity(&self) -> bool {
        self.violations.is_empty()
    }

    /// Returns all violation messages joined by newline, or `None` if parity holds.
    pub fn summary(&self) -> Option<String> {
        if self.is_parity() {
            return None;
        }
        let lines: Vec<String> = self.violations.iter().map(|v| v.to_string()).collect();
        Some(lines.join("\n"))
    }
}

/// Runs two computations and compares their JSON-serialised outputs.
///
/// # Example
/// ```ignore
/// let report = DifferentialHarness::compare(
///     "run-a", || extract(&input),
///     "run-b", || extract(&input),
/// ).unwrap();
/// assert!(report.is_parity(), "{}", report.summary().unwrap());
/// ```
pub struct DifferentialHarness;

impl DifferentialHarness {
    /// Execute both thunks, serialize their outputs, and return a
    /// [`DifferentialReport`].  Both closures must succeed; any error is
    /// propagated immediately.
    pub fn compare<T, E, FL, FR>(
        left_label: impl Into<String>,
        left_fn: FL,
        right_label: impl Into<String>,
        right_fn: FR,
    ) -> Result<DifferentialReport, DifferentialError<E>>
    where
        T: Serialize + DeserializeOwned + PartialEq + fmt::Debug,
        FL: FnOnce() -> Result<T, E>,
        FR: FnOnce() -> Result<T, E>,
    {
        let left_label = left_label.into();
        let right_label = right_label.into();

        let left_output = left_fn().map_err(DifferentialError::LeftFailed)?;
        let right_output = right_fn().map_err(DifferentialError::RightFailed)?;

        let left_json = serde_json::to_string_pretty(&left_output)
            .map_err(|e| DifferentialError::Serialization(e.to_string()))?;
        let right_json = serde_json::to_string_pretty(&right_output)
            .map_err(|e| DifferentialError::Serialization(e.to_string()))?;

        let violations = if left_json == right_json {
            vec![]
        } else {
            diff_json_lines(&left_json, &right_json)
        };

        Ok(DifferentialReport {
            left_label,
            right_label,
            violations,
        })
    }

    /// Convenience wrapper that panics on violation.  Suitable for use inside
    /// `#[test]` functions that assert determinism.
    pub fn assert_parity<T, E, FL, FR>(
        left_label: impl Into<String>,
        left_fn: FL,
        right_label: impl Into<String>,
        right_fn: FR,
    ) where
        T: Serialize + DeserializeOwned + PartialEq + fmt::Debug,
        E: fmt::Debug,
        FL: FnOnce() -> Result<T, E>,
        FR: FnOnce() -> Result<T, E>,
    {
        let report = Self::compare(left_label, left_fn, right_label, right_fn)
            .expect("both executions must succeed for parity assertion");
        assert!(
            report.is_parity(),
            "parity assertion failed between '{}' and '{}':\n{}",
            report.left_label,
            report.right_label,
            report.summary().unwrap_or_default()
        );
    }
}

#[derive(Debug)]
pub enum DifferentialError<E> {
    LeftFailed(E),
    RightFailed(E),
    Serialization(String),
}

impl<E: fmt::Display> fmt::Display for DifferentialError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LeftFailed(e) => write!(f, "left execution failed: {}", e),
            Self::RightFailed(e) => write!(f, "right execution failed: {}", e),
            Self::Serialization(msg) => write!(f, "serialization error: {}", msg),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for DifferentialError<E> {}

// ---------------------------------------------------------------------------
// Replay harness
// ---------------------------------------------------------------------------

/// A serialized snapshot of a computation output used for replay comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplaySnapshot {
    /// Human-readable label for this snapshot (e.g. "extraction-v1").
    pub label: String,
    /// The fully-qualified type name of the captured value.
    pub type_name: String,
    /// Stable JSON serialization of the captured value.
    pub payload: String,
}

impl ReplaySnapshot {
    /// Capture an output value into a replay snapshot.
    pub fn capture<T: Serialize>(
        label: impl Into<String>,
        value: &T,
    ) -> Result<Self, ReplayError> {
        let payload = serde_json::to_string_pretty(value)
            .map_err(|e| ReplayError::Serialization(e.to_string()))?;
        Ok(Self {
            label: label.into(),
            type_name: std::any::type_name::<T>().to_owned(),
            payload,
        })
    }

    /// Deserialize the snapshot payload back into the original type.
    pub fn restore<T: DeserializeOwned>(&self) -> Result<T, ReplayError> {
        serde_json::from_str(&self.payload)
            .map_err(|e| ReplayError::Deserialization(e.to_string()))
    }
}

/// Outcome of replaying a snapshot against a fresh computation.
#[derive(Debug, Clone)]
pub struct ReplayReport {
    pub label: String,
    /// `None` when snapshot and replay match; a diff summary when they diverge.
    pub divergence: Option<String>,
}

impl ReplayReport {
    /// `true` when the replay exactly reproduces the snapshot.
    pub fn matched(&self) -> bool {
        self.divergence.is_none()
    }
}

/// Captures a computation's output as a [`ReplaySnapshot`] and can later
/// verify that re-running the same computation produces an identical result.
pub struct ReplayHarness;

impl ReplayHarness {
    /// Capture the output of `compute` into a [`ReplaySnapshot`].
    pub fn capture<T, E, F>(
        label: impl Into<String>,
        compute: F,
    ) -> Result<ReplaySnapshot, ReplayError>
    where
        T: Serialize,
        E: fmt::Debug,
        F: FnOnce() -> Result<T, E>,
    {
        let output = compute().map_err(|e| ReplayError::ComputeFailed(format!("{:?}", e)))?;
        ReplaySnapshot::capture(label, &output)
    }

    /// Re-run `compute`, serialize its output, and compare against
    /// `snapshot`.  Returns a [`ReplayReport`] describing any divergence.
    pub fn replay<T, E, F>(
        snapshot: &ReplaySnapshot,
        compute: F,
    ) -> Result<ReplayReport, ReplayError>
    where
        T: Serialize + DeserializeOwned,
        E: fmt::Debug,
        F: FnOnce() -> Result<T, E>,
    {
        let output = compute().map_err(|e| ReplayError::ComputeFailed(format!("{:?}", e)))?;
        let fresh_json = serde_json::to_string_pretty(&output)
            .map_err(|e| ReplayError::Serialization(e.to_string()))?;

        let divergence = if fresh_json == snapshot.payload {
            None
        } else {
            let violations = diff_json_lines(&snapshot.payload, &fresh_json);
            let lines: Vec<String> = violations.iter().map(|v| v.to_string()).collect();
            Some(lines.join("\n"))
        };

        Ok(ReplayReport {
            label: snapshot.label.clone(),
            divergence,
        })
    }

    /// Convenience wrapper that panics when replay diverges from the snapshot.
    pub fn assert_replay<T, E, F>(snapshot: &ReplaySnapshot, compute: F)
    where
        T: Serialize + DeserializeOwned,
        E: fmt::Debug,
        F: FnOnce() -> Result<T, E>,
    {
        let report = Self::replay(snapshot, compute)
            .expect("replay computation must succeed");
        assert!(
            report.matched(),
            "replay diverged from snapshot '{}':\n{}",
            report.label,
            report.divergence.unwrap_or_default()
        );
    }
}

#[derive(Debug)]
pub enum ReplayError {
    ComputeFailed(String),
    Serialization(String),
    Deserialization(String),
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ComputeFailed(msg) => write!(f, "computation failed: {}", msg),
            Self::Serialization(msg) => write!(f, "serialization failed: {}", msg),
            Self::Deserialization(msg) => write!(f, "deserialization failed: {}", msg),
        }
    }
}

impl std::error::Error for ReplayError {}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Line-based diff: collect lines that differ between `left` and `right`.
fn diff_json_lines(left: &str, right: &str) -> Vec<DifferentialViolation> {
    let left_lines: Vec<&str> = left.lines().collect();
    let right_lines: Vec<&str> = right.lines().collect();

    let max = left_lines.len().max(right_lines.len());
    let mut violations = Vec::new();

    for i in 0..max {
        let l = left_lines.get(i).copied().unwrap_or("<missing>");
        let r = right_lines.get(i).copied().unwrap_or("<missing>");
        if l != r {
            violations.push(DifferentialViolation {
                path: format!("line:{}", i + 1),
                left_value: l.trim().to_owned(),
                right_value: r.trim().to_owned(),
            });
        }
    }

    violations
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct SampleOutput {
        count: u32,
        items: Vec<String>,
    }

    fn make_output(n: u32) -> SampleOutput {
        SampleOutput {
            count: n,
            items: (0..n).map(|i| format!("item-{}", i)).collect(),
        }
    }

    // --- DifferentialHarness ---

    #[test]
    fn differential_harness_reports_parity_for_identical_outputs() {
        let report = DifferentialHarness::compare(
            "run-a",
            || -> Result<SampleOutput, String> { Ok(make_output(3)) },
            "run-b",
            || -> Result<SampleOutput, String> { Ok(make_output(3)) },
        )
        .unwrap();

        assert!(report.is_parity());
        assert!(report.summary().is_none());
    }

    #[test]
    fn differential_harness_detects_divergence_between_outputs() {
        let report = DifferentialHarness::compare(
            "run-a",
            || -> Result<SampleOutput, String> { Ok(make_output(2)) },
            "run-b",
            || -> Result<SampleOutput, String> { Ok(make_output(3)) },
        )
        .unwrap();

        assert!(!report.is_parity());
        assert!(report.summary().is_some());
        assert!(!report.violations.is_empty());
    }

    #[test]
    fn differential_harness_propagates_left_error() {
        let result = DifferentialHarness::compare(
            "run-a",
            || -> Result<SampleOutput, String> { Err("left exploded".into()) },
            "run-b",
            || -> Result<SampleOutput, String> { Ok(make_output(1)) },
        );
        assert!(matches!(result, Err(DifferentialError::LeftFailed(_))));
    }

    #[test]
    fn differential_harness_propagates_right_error() {
        let result = DifferentialHarness::compare(
            "run-a",
            || -> Result<SampleOutput, String> { Ok(make_output(1)) },
            "run-b",
            || -> Result<SampleOutput, String> { Err("right exploded".into()) },
        );
        assert!(matches!(result, Err(DifferentialError::RightFailed(_))));
    }

    // --- ReplayHarness ---

    #[test]
    fn replay_harness_matches_when_computation_is_identical() {
        let snapshot = ReplayHarness::capture("test-snap", || -> Result<SampleOutput, String> {
            Ok(make_output(4))
        })
        .unwrap();

        let report = ReplayHarness::replay(&snapshot, || -> Result<SampleOutput, String> {
            Ok(make_output(4))
        })
        .unwrap();

        assert!(report.matched());
        assert!(report.divergence.is_none());
    }

    #[test]
    fn replay_harness_detects_divergence_when_output_changes() {
        let snapshot = ReplayHarness::capture("test-snap", || -> Result<SampleOutput, String> {
            Ok(make_output(2))
        })
        .unwrap();

        let report = ReplayHarness::replay(&snapshot, || -> Result<SampleOutput, String> {
            Ok(make_output(5))
        })
        .unwrap();

        assert!(!report.matched());
        assert!(report.divergence.is_some());
    }

    #[test]
    fn replay_snapshot_round_trips_through_restore() {
        let original = make_output(3);
        let snapshot = ReplaySnapshot::capture("round-trip", &original).unwrap();
        let restored: SampleOutput = snapshot.restore().unwrap();
        assert_eq!(restored, original);
    }

    #[test]
    fn replay_harness_propagates_compute_error() {
        let snapshot = ReplayHarness::capture("test-snap", || -> Result<SampleOutput, String> {
            Ok(make_output(1))
        })
        .unwrap();

        let result = ReplayHarness::replay(&snapshot, || -> Result<SampleOutput, String> {
            Err("compute broke".into())
        });
        assert!(matches!(result, Err(ReplayError::ComputeFailed(_))));
    }

    // --- Integration: parity over the Merkle hashing function ---

    #[test]
    fn merkle_hash_is_deterministic_via_differential_harness() {
        use crate::hashing::{NodeHash, NodeHashInput};
        use verigate_core::{ArtifactId, NodeId};

        // NodeHash is a plain struct without Serialize; extract the inner String.
        let make_hash = || -> Result<String, String> {
            Ok(NodeHashInput {
                node_id: NodeId("node.discovery".into()),
                parent_hashes: vec![
                    NodeHash("sha256:aaa".into()),
                    NodeHash("sha256:bbb".into()),
                ],
                artifact_id: Some(ArtifactId("artifact.file-inventory".into())),
                artifact_hash: Some("sha256:ccc".into()),
                node_version: "v1".into(),
            }
            .compute()
            .0)
        };

        DifferentialHarness::assert_parity(
            "hash-run-1",
            || make_hash(),
            "hash-run-2",
            || make_hash(),
        );
    }

    #[test]
    fn discovery_extraction_is_deterministic_via_differential_harness() {
        use crate::discovery::{
            PythonAstExtractionInput, PythonAstExtractor, PythonFileEnumerationInput,
            PythonFileEnumerator,
        };
        use std::fs;
        use std::path::PathBuf;
        use std::time::{SystemTime, UNIX_EPOCH};

        // Write a small Python fixture to a temp directory.
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("parity-extraction-{}", unique));
        fs::create_dir_all(&root).unwrap();
        let src = root.join("svc.py");
        fs::write(
            &src,
            r#"
class UserService:
    def get(self, user_id: str):
        raise LookupError(user_id)

@router.get("/users")
async def list_users():
    await fetch_all()
    return []
"#,
        )
        .unwrap();

        let run = move || -> Result<String, String> {
            let root = PathBuf::from(std::env::temp_dir())
                .join(format!("parity-extraction-{}", unique));
            let inv = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
                root_dir: root.clone(),
                extractor_version: "python-enumerator@1".into(),
                input_hash: "sha256:parity-test".into(),
            })
            .map_err(|e| e.to_string())?;
            let out = PythonAstExtractor::extract(&PythonAstExtractionInput {
                root_dir: root,
                file_inventory: inv,
                extractor_version: "python-tree-sitter@1".into(),
                input_hash: "sha256:parity-test".into(),
            })
            .map_err(|e| e.to_string())?;
            // Serialize the entire output as the comparison key.
            serde_json::to_string(&out.function_inventory).map_err(|e| e.to_string())
        };

        DifferentialHarness::assert_parity("extract-run-1", run.clone(), "extract-run-2", run);

        // Cleanup
        let _ = fs::remove_dir_all(
            std::env::temp_dir().join(format!("parity-extraction-{}", unique)),
        );
    }
}
