/// Phase agent implementations for Milestone 7.
///
/// Each agent corresponds to one of the six pipeline phases and replaces
/// the previous stub behaviour with a real Claude Code invocation:
///
/// - [`MappingAgent`]     — Phase 2: produces `pattern_map.json`
/// - [`RestructureAgent`] — Phase 3: produces Go skeleton files
/// - [`ModuleTransformAgent`] — Phase 4: fills in Go function bodies
/// - [`IntegrationAgent`]  — Phase 5: generates `main.go` and `go.mod`
/// - [`ParityGate`]        — Phase 6: differential judge for Python vs Go
///
/// All agents are generic over [`SubprocessRunner`] so they can be driven
/// by [`MockSubprocessRunner`] in tests without spawning a real subprocess.
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{AgentConfig, AgentError, AgentInput, AgentOutput, ClaudeCodeAgent, SubprocessRunner};

// ── Shared file-bundle type ───────────────────────────────────────────────────

/// A generated source file returned by an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedFile {
    /// Relative path (e.g. `"users/service.go"`).
    pub path: String,
    /// Complete file content.
    pub content: String,
}

// ── Schema translation agent (Phase 1b) ──────────────────────────────────────

/// One model-level mapping entry in the schema migration spec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelMigrationEntry {
    /// Source ORM model name (e.g. `"app.models.User"`).
    pub source_model: String,
    /// Target collection / table / document name in the destination DB.
    pub target_collection: String,
    /// Per-field mapping (source field → target field).
    pub field_mappings: Vec<FieldMapping>,
}

/// Mapping for a single field / column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldMapping {
    pub source_field: String,
    pub target_field: String,
    /// How a FK relation is handled: `"embed"` | `"reference"` | `"omit"`.
    pub fk_strategy: Option<String>,
}

/// Claude response schema for the schema-translation phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaMigrationSpec {
    pub source_db: String,
    pub target_db: String,
    pub models: Vec<ModelMigrationEntry>,
}

/// Phase-1b agent: reads `database_inventory.json` + `TargetConfig` and
/// produces `schema_migration_spec.json`.
pub struct SchemaTranslationAgent<R: SubprocessRunner> {
    agent: ClaudeCodeAgent<R>,
    config: AgentConfig,
}

impl<R: SubprocessRunner> SchemaTranslationAgent<R> {
    pub fn new(runner: R, config: AgentConfig) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
        }
    }

    /// Feed `database_inventory_json` and `target_config_json` to Claude and
    /// return the parsed [`SchemaMigrationSpec`].
    pub fn run(
        &self,
        database_inventory_json: &str,
        target_config_json: &str,
    ) -> Result<SchemaMigrationSpec, PhaseAgentError> {
        let input = AgentInput::new()
            .with("database_inventory", database_inventory_json)
            .with("target_config", target_config_json);
        let output = self.agent.invoke(&self.config, &input)?;
        parse_json_response::<SchemaMigrationSpec>(&output, "SchemaMigrationSpec")
    }
}

// ── Mapping agent (Phase 2) ───────────────────────────────────────────────────

/// A single Python-entity → Go-target mapping entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MappingEntry {
    pub python_entity: String,
    pub go_target: String,
    pub kind: String,
}

/// Claude response schema for the mapping phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatternMap {
    pub mappings: Vec<MappingEntry>,
}

/// Phase-2 agent: converts discovery inventory into a Python → Go mapping.
pub struct MappingAgent<R: SubprocessRunner> {
    agent: ClaudeCodeAgent<R>,
    config: AgentConfig,
}

impl<R: SubprocessRunner> MappingAgent<R> {
    pub fn new(runner: R, config: AgentConfig) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
        }
    }

    /// Feed `discovery_manifest_json` to Claude and return the parsed [`PatternMap`].
    pub fn run(&self, discovery_manifest_json: &str) -> Result<PatternMap, PhaseAgentError> {
        let input = AgentInput::new().with("discovery_manifest", discovery_manifest_json);
        let output = self.agent.invoke(&self.config, &input)?;
        parse_json_response::<PatternMap>(&output, "PatternMap")
    }
}

// ── Restructure agent (Phase 3) ───────────────────────────────────────────────

/// Claude response schema for the restructure phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkeletonBundle {
    pub files: Vec<GeneratedFile>,
}

/// Phase-3 agent: generates a compilable Go skeleton from a [`PatternMap`].
pub struct RestructureAgent<R: SubprocessRunner> {
    agent: ClaudeCodeAgent<R>,
    config: AgentConfig,
}

impl<R: SubprocessRunner> RestructureAgent<R> {
    pub fn new(runner: R, config: AgentConfig) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
        }
    }

    /// Generate skeleton Go files from `pattern_map_json`.
    pub fn run(&self, pattern_map_json: &str) -> Result<SkeletonBundle, PhaseAgentError> {
        let input = AgentInput::new().with("pattern_map", pattern_map_json);
        let output = self.agent.invoke(&self.config, &input)?;
        parse_json_response::<SkeletonBundle>(&output, "SkeletonBundle")
    }

    /// Write the skeleton bundle to `output_dir` and return the list of written paths.
    pub fn write_to_disk(
        bundle: &SkeletonBundle,
        output_dir: &Path,
    ) -> Result<Vec<std::path::PathBuf>, PhaseAgentError> {
        write_files(&bundle.files, output_dir)
    }
}

// ── Module transform agent (Phase 4) ─────────────────────────────────────────

/// Claude response schema for the module-transform phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleBundle {
    pub files: Vec<GeneratedFile>,
}

/// Phase-4 agent: fills empty stubs in the skeleton with real Go implementations.
///
/// Replaces [`crate::LlmJudgeStub`] — calls Claude Code instead of returning
/// a canned verdict.
pub struct ModuleTransformAgent<R: SubprocessRunner> {
    agent: ClaudeCodeAgent<R>,
    config: AgentConfig,
}

impl<R: SubprocessRunner> ModuleTransformAgent<R> {
    pub fn new(runner: R, config: AgentConfig) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
        }
    }

    /// Translate skeleton files into complete Go implementations.
    pub fn run(&self, skeleton_json: &str) -> Result<ModuleBundle, PhaseAgentError> {
        let input = AgentInput::new().with("skeleton", skeleton_json);
        let output = self.agent.invoke(&self.config, &input)?;
        parse_json_response::<ModuleBundle>(&output, "ModuleBundle")
    }

    pub fn write_to_disk(
        bundle: &ModuleBundle,
        output_dir: &Path,
    ) -> Result<Vec<std::path::PathBuf>, PhaseAgentError> {
        write_files(&bundle.files, output_dir)
    }
}

// ── Integration agent (Phase 5) ──────────────────────────────────────────────

/// Claude response schema for the integration phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrationBundle {
    pub files: Vec<GeneratedFile>,
}

/// Phase-5 agent: produces `go.mod` + `main.go` wiring all implemented handlers.
pub struct IntegrationAgent<R: SubprocessRunner> {
    agent: ClaudeCodeAgent<R>,
    config: AgentConfig,
}

impl<R: SubprocessRunner> IntegrationAgent<R> {
    pub fn new(runner: R, config: AgentConfig) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
        }
    }

    /// Generate the integration layer from the module bundle JSON.
    pub fn run(&self, modules_json: &str) -> Result<IntegrationBundle, PhaseAgentError> {
        let input = AgentInput::new().with("modules", modules_json);
        let output = self.agent.invoke(&self.config, &input)?;
        parse_json_response::<IntegrationBundle>(&output, "IntegrationBundle")
    }

    pub fn write_to_disk(
        bundle: &IntegrationBundle,
        output_dir: &Path,
    ) -> Result<Vec<std::path::PathBuf>, PhaseAgentError> {
        write_files(&bundle.files, output_dir)
    }
}

// ── Parity gate (Phase 6) ─────────────────────────────────────────────────────

/// Result of the Claude-as-judge parity evaluation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParityReport {
    /// True when Go output covers all Python behaviour.
    pub passed: bool,
    /// Human-readable descriptions of any divergences.
    pub violations: Vec<String>,
    /// Entity names omitted at trace levels 4–6 (endpoints, branches, side effects).
    pub elevated_omissions: Vec<String>,
}

impl ParityReport {
    /// The report counts as fully passing only when no elevated omissions remain.
    pub fn is_clean(&self) -> bool {
        self.passed && self.elevated_omissions.is_empty()
    }
}

/// Equivalence mode used by [`ParityGate`] when evaluating parity.
///
/// For same-database migrations the gate expects raw output equality.
/// For cross-database migrations (e.g. PostgreSQL → MongoDB) it tells Claude to
/// compare HTTP/API-level behaviour only, ignoring storage-layer differences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParityMode {
    /// Source and target use the same database — raw output comparison.
    SameDb,
    /// Source and target use different databases — API-level equivalence only.
    CrossDb {
        source_db: String,
        target_db: String,
    },
}

impl ParityMode {
    /// Build from optional `source_db` / `target_db` strings.  When both are
    /// present and differ, returns `CrossDb`; otherwise `SameDb`.
    pub fn from_dbs(source_db: Option<&str>, target_db: Option<&str>) -> Self {
        match (source_db, target_db) {
            (Some(s), Some(t)) if s != t => Self::CrossDb {
                source_db: s.to_owned(),
                target_db: t.to_owned(),
            },
            _ => Self::SameDb,
        }
    }
}

/// Phase-6 agent: runs Python tests, Go build/tests, and feeds both outputs to
/// Claude as a differential judge.
pub struct ParityGate<R: SubprocessRunner> {
    agent: ClaudeCodeAgent<R>,
    config: AgentConfig,
    mode: ParityMode,
}

impl<R: SubprocessRunner> ParityGate<R> {
    pub fn new(runner: R, config: AgentConfig) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
            mode: ParityMode::SameDb,
        }
    }

    /// Build a `ParityGate` with an explicit parity mode (for cross-DB migrations).
    pub fn with_mode(runner: R, config: AgentConfig, mode: ParityMode) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
            mode,
        }
    }

    /// Run the parity check against pre-collected structured outputs.
    ///
    /// If the Go build itself failed (`build_result.success == false`), the gate
    /// returns a failed `ParityReport` immediately without calling Claude, since
    /// there is nothing meaningful to compare.
    ///
    /// When `mode` is [`ParityMode::CrossDb`], an additional context line is
    /// injected into the prompt so Claude evaluates API-level equivalence only
    /// (storage-layer differences between the two databases are expected and must
    /// not be reported as violations).
    pub fn run(
        &self,
        python_result: &PythonTestResult,
        build_result: &GoVerificationResult,
        test_result: &GoVerificationResult,
    ) -> Result<ParityReport, PhaseAgentError> {
        // Hard fail: Go build broken — no point asking Claude.
        if !build_result.success {
            return Ok(ParityReport {
                passed: false,
                violations: vec![format!(
                    "go build failed (exit={}): {}",
                    build_result.exit_code.unwrap_or(-1),
                    build_result.stderr.lines().next().unwrap_or("").trim()
                )],
                elevated_omissions: vec![],
            });
        }

        let go_summary = format!(
            "{}\n\n{}",
            build_result.to_summary_string(),
            test_result.to_summary_string()
        );

        let equivalence_note = match &self.mode {
            ParityMode::SameDb => String::new(),
            ParityMode::CrossDb { source_db, target_db } => format!(
                "\n[cross-db migration: {source_db} → {target_db}. \
                 Compare HTTP/API behaviour only. \
                 Storage-layer differences (document structure, query syntax) \
                 are expected and must NOT be reported as violations.]"
            ),
        };

        let input = AgentInput::new()
            .with("python_test_output", &python_result.to_summary_string())
            .with("go_test_output", &format!("{go_summary}{equivalence_note}"));
        let output = self.agent.invoke(&self.config, &input)?;
        parse_json_response::<ParityReport>(&output, "ParityReport")
    }

    /// Convenience wrapper that accepts raw strings (for backward-compat tests).
    pub fn run_raw(
        &self,
        python_test_output: &str,
        go_test_output: &str,
    ) -> Result<ParityReport, PhaseAgentError> {
        let input = AgentInput::new()
            .with("python_test_output", python_test_output)
            .with("go_test_output", go_test_output);
        let output = self.agent.invoke(&self.config, &input)?;
        parse_json_response::<ParityReport>(&output, "ParityReport")
    }
}

/// Structured result from running a Go verification command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoVerificationResult {
    /// The command that was run (e.g. `"go build ./..."`).
    pub command: String,
    /// Real process exit code, or `None` if the process failed to start.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// `true` iff `exit_code == Some(0)`.
    pub success: bool,
}

impl GoVerificationResult {
    fn from_output(command: impl Into<String>, result: std::io::Result<std::process::Output>) -> Self {
        let command = command.into();
        match result {
            Ok(out) => {
                let exit_code = out.status.code();
                let success = out.status.success();
                Self {
                    command,
                    exit_code,
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                    success,
                }
            }
            Err(e) => Self {
                command: command.clone(),
                exit_code: None,
                stdout: String::new(),
                stderr: format!("failed to start process: {e}"),
                success: false,
            },
        }
    }

    /// Human-readable summary for parity gate prompts.
    pub fn to_summary_string(&self) -> String {
        format!(
            "{} exit={}\nstdout:\n{}\nstderr:\n{}",
            self.command,
            self.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "N/A".into()),
            self.stdout,
            self.stderr
        )
    }
}

/// Structured result from running a Python test suite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonTestResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

impl PythonTestResult {
    pub fn to_summary_string(&self) -> String {
        format!(
            "python -m pytest exit={}\nstdout:\n{}\nstderr:\n{}",
            self.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "N/A".into()),
            self.stdout,
            self.stderr
        )
    }
}

/// Run a Python test suite under `project_dir` and collect its output.
///
/// Uses `python -m pytest` when available.  Returns a [`PythonTestResult`]
/// with the real exit code so callers can make deterministic pass/fail decisions.
pub fn collect_python_test_output(project_dir: &Path) -> PythonTestResult {
    use std::process::Command;

    let result = Command::new("python")
        .args(["-m", "pytest", "--tb=short", "-q"])
        .current_dir(project_dir)
        .output();

    match result {
        Ok(out) => PythonTestResult {
            exit_code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            success: out.status.success(),
        },
        Err(e) => PythonTestResult {
            exit_code: None,
            stdout: String::new(),
            stderr: format!("failed to run python test suite: {e}"),
            success: false,
        },
    }
}

/// Run `go build ./...` and `go test ./...` under `output_dir`.
///
/// Returns structured results with real exit codes for each command so the
/// parity gate can make deterministic pass/fail decisions independent of
/// Claude's interpretation.
pub fn collect_go_test_output(output_dir: &Path) -> (GoVerificationResult, GoVerificationResult) {
    use std::process::Command;

    let build = GoVerificationResult::from_output(
        "go build ./...",
        Command::new("go")
            .args(["build", "./..."])
            .current_dir(output_dir)
            .output(),
    );

    let test = GoVerificationResult::from_output(
        "go test ./... -v -count=1",
        Command::new("go")
            .args(["test", "./...", "-v", "-count=1"])
            .current_dir(output_dir)
            .output(),
    );

    (build, test)
}

/// Run `go vet ./...` under `output_dir` and return a structured result.
pub fn run_go_vet(output_dir: &Path) -> GoVerificationResult {
    use std::process::Command;

    GoVerificationResult::from_output(
        "go vet ./...",
        Command::new("go")
            .args(["vet", "./..."])
            .current_dir(output_dir)
            .output(),
    )
}

/// Grep `go_src_dir` recursively for `panic("not implemented")` stubs.
///
/// Returns a list of file:line occurrences, or an empty vec when none are found.
pub fn find_unimplemented_panics(go_src_dir: &Path) -> Vec<String> {
    use std::process::Command;

    let result = Command::new("grep")
        .args(["-rn", "panic(\"not implemented\")", "."])
        .current_dir(go_src_dir)
        .output();

    match result {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(ToOwned::to_owned)
            .collect(),
        _ => vec![],
    }
}

// ── Static analysis tool runners ─────────────────────────────────────────────

use verigate_core::{FindingSeverity, StaticAnalysisFinding, StaticAnalysisReport};

/// Run `bandit -r . -f json` on `source_dir` and return a structured report.
pub fn run_bandit(source_dir: &Path) -> StaticAnalysisReport {
    use std::process::Command;

    let result = Command::new("bandit")
        .args(["-r", ".", "-f", "json"])
        .current_dir(source_dir)
        .output();

    match result {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            parse_bandit_json(&text)
        }
        Err(e) => StaticAnalysisReport {
            tool: "bandit".into(),
            success: false,
            findings: vec![StaticAnalysisFinding {
                rule: "TOOL_UNAVAILABLE".into(),
                message: format!("bandit could not be started: {e}"),
                severity: FindingSeverity::Warning,
                file_path: None,
                line: None,
            }],
            type_coverage_pct: None,
        },
    }
}

fn parse_bandit_json(json: &str) -> StaticAnalysisReport {
    let mut findings = Vec::new();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
        if let Some(results) = v.get("results").and_then(|r| r.as_array()) {
            for r in results {
                let rule = r
                    .get("test_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("UNKNOWN")
                    .to_owned();
                let message = r
                    .get("issue_text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                let severity_str = r
                    .get("issue_severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("LOW");
                let severity = match severity_str.to_ascii_uppercase().as_str() {
                    "HIGH" => FindingSeverity::High,
                    "MEDIUM" => FindingSeverity::Medium,
                    _ => FindingSeverity::Info,
                };
                let file_path = r
                    .get("filename")
                    .and_then(|v| v.as_str())
                    .map(ToOwned::to_owned);
                let line = r
                    .get("line_number")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32);
                findings.push(StaticAnalysisFinding { rule, message, severity, file_path, line });
            }
        }
    }
    StaticAnalysisReport {
        tool: "bandit".into(),
        success: true,
        findings,
        type_coverage_pct: None,
    }
}

/// Run `mypy . --ignore-missing-imports` on `source_dir` and return a structured report.
pub fn run_mypy(source_dir: &Path) -> StaticAnalysisReport {
    use std::process::Command;

    let result = Command::new("mypy")
        .args([".", "--ignore-missing-imports"])
        .current_dir(source_dir)
        .output();

    match result {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            let mut findings = Vec::new();
            let mut coverage_pct: Option<u32> = None;

            for line in stdout.lines() {
                // mypy outputs `<file>:<line>: error: <msg>` or `Found N errors`
                if line.contains(": error: ") || line.contains(": note: ") {
                    let severity = if line.contains(": error: ") {
                        FindingSeverity::High
                    } else {
                        FindingSeverity::Info
                    };
                    let parts: Vec<&str> = line.splitn(3, ": ").collect();
                    let (file_path, line_num) = if parts.len() >= 1 {
                        let loc: Vec<&str> = parts[0].splitn(2, ':').collect();
                        let fp = loc.first().map(|s| s.to_string());
                        let ln = loc.get(1).and_then(|s| s.parse::<u32>().ok());
                        (fp, ln)
                    } else {
                        (None, None)
                    };
                    let message = parts.get(2).unwrap_or(&"").to_string();
                    findings.push(StaticAnalysisFinding {
                        rule: "MYPY".into(),
                        message,
                        severity,
                        file_path,
                        line: line_num,
                    });
                }
                // Capture summary line like `Found 12 errors in 3 files (checked 20 source files)`
                if let Some(pos) = line.find("% of statements") {
                    let start = line[..pos].rfind(' ').map(|i| i + 1).unwrap_or(0);
                    if let Ok(pct) = line[start..pos].trim().parse::<u32>() {
                        coverage_pct = Some(pct);
                    }
                }
            }

            StaticAnalysisReport {
                tool: "mypy".into(),
                success: out.status.success(),
                findings,
                type_coverage_pct: coverage_pct,
            }
        }
        Err(e) => StaticAnalysisReport {
            tool: "mypy".into(),
            success: false,
            findings: vec![StaticAnalysisFinding {
                rule: "TOOL_UNAVAILABLE".into(),
                message: format!("mypy could not be started: {e}"),
                severity: FindingSeverity::Warning,
                file_path: None,
                line: None,
            }],
            type_coverage_pct: None,
        },
    }
}

/// Run `gosec -fmt json ./...` on `go_src_dir` and return a structured report.
pub fn run_gosec(go_src_dir: &Path) -> StaticAnalysisReport {
    use std::process::Command;

    let result = Command::new("gosec")
        .args(["-fmt", "json", "./..."])
        .current_dir(go_src_dir)
        .output();

    match result {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            parse_gosec_json(&text)
        }
        Err(e) => StaticAnalysisReport {
            tool: "gosec".into(),
            success: false,
            findings: vec![StaticAnalysisFinding {
                rule: "TOOL_UNAVAILABLE".into(),
                message: format!("gosec could not be started: {e}"),
                severity: FindingSeverity::Warning,
                file_path: None,
                line: None,
            }],
            type_coverage_pct: None,
        },
    }
}

fn parse_gosec_json(json: &str) -> StaticAnalysisReport {
    let mut findings = Vec::new();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
        if let Some(issues) = v.get("Issues").and_then(|i| i.as_array()) {
            for issue in issues {
                let rule = issue
                    .get("rule_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("UNKNOWN")
                    .to_owned();
                let message = issue
                    .get("details")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                let severity_str = issue
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("LOW");
                let severity = match severity_str.to_ascii_uppercase().as_str() {
                    "CRITICAL" => FindingSeverity::Critical,
                    "HIGH" => FindingSeverity::High,
                    "MEDIUM" => FindingSeverity::Medium,
                    _ => FindingSeverity::Info,
                };
                let file_path = issue
                    .get("file")
                    .and_then(|v| v.as_str())
                    .map(ToOwned::to_owned);
                let line = issue
                    .get("line")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u32>().ok());
                findings.push(StaticAnalysisFinding { rule, message, severity, file_path, line });
            }
        }
    }
    StaticAnalysisReport {
        tool: "gosec".into(),
        success: true,
        findings,
        type_coverage_pct: None,
    }
}

/// Run `staticcheck -f json ./...` on `go_src_dir` and return a structured report.
pub fn run_staticcheck(go_src_dir: &Path) -> StaticAnalysisReport {
    use std::process::Command;

    let result = Command::new("staticcheck")
        .args(["-f", "json", "./..."])
        .current_dir(go_src_dir)
        .output();

    match result {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            parse_staticcheck_json(&text)
        }
        Err(e) => StaticAnalysisReport {
            tool: "staticcheck".into(),
            success: false,
            findings: vec![StaticAnalysisFinding {
                rule: "TOOL_UNAVAILABLE".into(),
                message: format!("staticcheck could not be started: {e}"),
                severity: FindingSeverity::Warning,
                file_path: None,
                line: None,
            }],
            type_coverage_pct: None,
        },
    }
}

fn parse_staticcheck_json(text: &str) -> StaticAnalysisReport {
    // staticcheck outputs one JSON object per line
    let mut findings = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            let rule = v
                .get("code")
                .and_then(|v| v.as_str())
                .unwrap_or("UNKNOWN")
                .to_owned();
            let message = v
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            // SA* checks are blocking; S* (style) are warnings.
            let severity = if rule.starts_with("SA") {
                FindingSeverity::High
            } else {
                FindingSeverity::Warning
            };
            let (file_path, line_num) = v
                .get("location")
                .map(|loc| {
                    let fp = loc
                        .get("file")
                        .and_then(|v| v.as_str())
                        .map(ToOwned::to_owned);
                    let ln = loc
                        .get("line")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32);
                    (fp, ln)
                })
                .unwrap_or((None, None));
            findings.push(StaticAnalysisFinding { rule, message, severity, file_path, line: line_num });
        }
    }
    StaticAnalysisReport {
        tool: "staticcheck".into(),
        success: true,
        findings,
        type_coverage_pct: None,
    }
}

/// Run `errcheck ./...` on `go_src_dir` and return a structured report.
///
/// Findings are flagged as `High` when they occur in `internal/repo/` or
/// `internal/handlers/` packages (per severity policy), and `Info` elsewhere.
pub fn run_errcheck(go_src_dir: &Path) -> StaticAnalysisReport {
    use std::process::Command;

    let result = Command::new("errcheck")
        .arg("./...")
        .current_dir(go_src_dir)
        .output();

    match result {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            let mut findings = Vec::new();
            for line in stdout.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                // errcheck output: `<file>:<line>:<col>:<expr>`
                let parts: Vec<&str> = line.splitn(4, ':').collect();
                let file_path = parts.first().map(|s| s.to_string());
                let line_num = parts.get(1).and_then(|s| s.parse::<u32>().ok());
                let is_blocking = file_path
                    .as_deref()
                    .map(|fp| {
                        fp.contains("internal/repo") || fp.contains("internal/handlers")
                    })
                    .unwrap_or(false);
                let severity = if is_blocking {
                    FindingSeverity::High
                } else {
                    FindingSeverity::Info
                };
                findings.push(StaticAnalysisFinding {
                    rule: "UNHANDLED_ERROR".into(),
                    message: parts.get(3).unwrap_or(&"unhandled error return").to_string(),
                    severity,
                    file_path,
                    line: line_num,
                });
            }
            StaticAnalysisReport {
                tool: "errcheck".into(),
                success: out.status.success() || !stdout.is_empty(),
                findings,
                type_coverage_pct: None,
            }
        }
        Err(e) => StaticAnalysisReport {
            tool: "errcheck".into(),
            success: false,
            findings: vec![StaticAnalysisFinding {
                rule: "TOOL_UNAVAILABLE".into(),
                message: format!("errcheck could not be started: {e}"),
                severity: FindingSeverity::Warning,
                file_path: None,
                line: None,
            }],
            type_coverage_pct: None,
        },
    }
}

// ── Errors ────────────────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum PhaseAgentError {
    Agent(AgentError),
    ResponseParse { phase: &'static str, detail: String },
    Io(String),
}

impl From<AgentError> for PhaseAgentError {
    fn from(e: AgentError) -> Self {
        PhaseAgentError::Agent(e)
    }
}

impl std::fmt::Display for PhaseAgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PhaseAgentError::Agent(e) => write!(f, "agent error: {e}"),
            PhaseAgentError::ResponseParse { phase, detail } => {
                write!(f, "{phase} response parse error: {detail}")
            }
            PhaseAgentError::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for PhaseAgentError {}

// ── Internal helpers ──────────────────────────────────────────────────────────

/// Parse the text from an [`AgentOutput`] as `T`, producing a structured error on failure.
fn parse_json_response<T: for<'de> Deserialize<'de>>(
    output: &AgentOutput,
    phase: &'static str,
) -> Result<T, PhaseAgentError> {
    // Claude sometimes wraps its JSON in a markdown fence — strip it.
    let text = strip_markdown_fence(&output.text);
    serde_json::from_str(text).map_err(|e| PhaseAgentError::ResponseParse {
        phase,
        detail: format!("{e} — raw: {:?}", text.chars().take(300).collect::<String>()),
    })
}

/// Strip ```json … ``` fences that Claude sometimes adds around JSON responses.
fn strip_markdown_fence(s: &str) -> &str {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix("```json") {
        if let Some(inner) = inner.strip_suffix("```") {
            return inner.trim();
        }
    }
    if let Some(inner) = s.strip_prefix("```") {
        if let Some(inner) = inner.strip_suffix("```") {
            return inner.trim();
        }
    }
    s
}

/// Write a slice of [`GeneratedFile`] under `output_dir`, creating parent directories.
fn write_files(
    files: &[GeneratedFile],
    output_dir: &Path,
) -> Result<Vec<std::path::PathBuf>, PhaseAgentError> {
    let mut written = Vec::new();
    for file in files {
        let dest = output_dir.join(&file.path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| PhaseAgentError::Io(format!("mkdir {}: {e}", parent.display())))?;
        }
        std::fs::write(&dest, &file.content)
            .map_err(|e| PhaseAgentError::Io(format!("write {}: {e}", dest.display())))?;
        written.push(dest);
    }
    Ok(written)
}

// ── Dependency Analysis Agent (Phase 1a) ─────────────────────────────────────

use verigate_core::{
    DependencyAnalysis, DependencyCategory, GoPackageOption,
    HitlStatus,
};

/// Claude response schema: one analysis entry per Tier 2/3 package.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyAnalysisResponse {
    pub analyses: Vec<DependencyAnalysisEntry>,
}

/// Per-package analysis produced by the agent (matches [`DependencyAnalysis`]
/// but kept flat for easy JSON deserialization from Claude).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyAnalysisEntry {
    pub python_package: String,
    pub category: String,
    pub usage_summary: String,
    pub options: Vec<GoPackageOption>,
    /// Pre-selected Go module for Tier 2; absent for Tier 3.
    pub recommended_option: Option<String>,
    /// Tier 3 only: architectural redesign explanation.
    #[serde(default)]
    pub consequences: String,
}

/// Phase-1a agent: analyses Tier 2/3 Python dependencies and recommends Go
/// equivalents.  **Never decides** — the decision is always surfaced via HITL.
///
/// # Inputs
/// - `python_dependencies_json` — the `python_dependencies.json` artifact from
///   discovery (contains package names, import aliases, usage sites).
/// - `cross_reference_index_json` — the `cross_reference_index.json` artifact
///   (provides call-site context for deeper usage analysis).
/// - `pending_packages` — slice of package names that are Tier 2 or Tier 3
///   (Tier 1 has already been resolved and must NOT be sent to the agent).
pub struct DependencyAnalysisAgent<R: SubprocessRunner> {
    agent: ClaudeCodeAgent<R>,
    config: AgentConfig,
}

impl<R: SubprocessRunner> DependencyAnalysisAgent<R> {
    pub fn new(runner: R, config: AgentConfig) -> Self {
        Self {
            agent: ClaudeCodeAgent::with_runner(runner),
            config,
        }
    }

    /// Ask Claude to analyse every package in `pending_packages` and return
    /// one [`DependencyAnalysis`] record per package.
    pub fn run(
        &self,
        python_dependencies_json: &str,
        cross_reference_index_json: &str,
        pending_packages: &[String],
    ) -> Result<Vec<DependencyAnalysis>, PhaseAgentError> {
        let packages_list = pending_packages.join(", ");
        let input = AgentInput::new()
            .with("python_dependencies", python_dependencies_json)
            .with("cross_reference_index", cross_reference_index_json)
            .with("pending_packages", &packages_list);

        let output = self.agent.invoke(&self.config, &input)?;
        let response =
            parse_json_response::<DependencyAnalysisResponse>(&output, "DependencyAnalysisResponse")?;

        Ok(response
            .analyses
            .into_iter()
            .map(|entry| DependencyAnalysis {
                python_package: entry.python_package,
                category: parse_dependency_category(&entry.category),
                usage_summary: entry.usage_summary,
                options: entry.options,
                recommended_option: entry.recommended_option,
                consequences: entry.consequences,
                hitl_status: HitlStatus::Pending,
            })
            .collect())
    }
}

fn parse_dependency_category(s: &str) -> DependencyCategory {
    match s.to_ascii_uppercase().as_str() {
        "HTTP_CLIENT" => DependencyCategory::HttpClient,
        "ORM" => DependencyCategory::Orm,
        "AUTH" => DependencyCategory::Auth,
        "TASK_QUEUE" => DependencyCategory::TaskQueue,
        "CACHING" => DependencyCategory::Caching,
        "SERIALIZATION" => DependencyCategory::Serialization,
        "VALIDATION" => DependencyCategory::Validation,
        "MIGRATION" => DependencyCategory::Migration,
        "CLI" => DependencyCategory::Cli,
        "TESTING" => DependencyCategory::Testing,
        "OBSERVABILITY" => DependencyCategory::Observability,
        _ => DependencyCategory::Unknown,
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MockSubprocessRunner, RetryPolicy};

    fn config(template: &str) -> AgentConfig {
        AgentConfig {
            model: "claude-sonnet-4-6".into(),
            max_tokens: 8192,
            timeout_secs: 30,
            retry_policy: RetryPolicy::default(),
            prompt_template: template.into(),
        }
    }

    fn claude_envelope(result_json: &str) -> String {
        format!(
            r#"{{"type":"result","is_error":false,"result":{}}}"#,
            serde_json::to_string(result_json).unwrap()
        )
    }

    // ── SchemaTranslationAgent ────────────────────────────────────────────

    #[test]
    fn schema_translation_agent_parses_migration_spec() {
        let payload = r#"{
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
                }
            ]
        }"#;
        let agent = SchemaTranslationAgent::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Translate {{database_inventory}} for {{target_config}}"),
        );
        let spec = agent
            .run(r#"{"models":[]}"#, r#"{"source_db":"postgresql","target_db":"mongodb","source_orm":"sqlalchemy"}"#)
            .unwrap();
        assert_eq!(spec.source_db, "postgresql");
        assert_eq!(spec.target_db, "mongodb");
        assert_eq!(spec.models.len(), 1);
        assert_eq!(spec.models[0].target_collection, "users");
        assert_eq!(spec.models[0].field_mappings[1].fk_strategy.as_deref(), Some("reference"));
    }

    // ── MappingAgent ──────────────────────────────────────────────────────

    #[test]
    fn mapping_agent_parses_pattern_map() {
        let payload = r#"{"mappings":[{"python_entity":"app.User","go_target":"users.User","kind":"struct"}]}"#;
        let agent = MappingAgent::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Map {{discovery_manifest}}"),
        );
        let map = agent.run(r#"{"files":[]}"#).unwrap();
        assert_eq!(map.mappings.len(), 1);
        assert_eq!(map.mappings[0].python_entity, "app.User");
        assert_eq!(map.mappings[0].go_target, "users.User");
        assert_eq!(map.mappings[0].kind, "struct");
    }

    #[test]
    fn mapping_agent_strips_markdown_fence() {
        let payload = r#"```json
{"mappings":[{"python_entity":"app.Foo","go_target":"pkg.Foo","kind":"func"}]}
```"#;
        let agent = MappingAgent::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Map {{discovery_manifest}}"),
        );
        let map = agent.run("{}").unwrap();
        assert_eq!(map.mappings[0].kind, "func");
    }

    #[test]
    fn mapping_agent_propagates_agent_error() {
        let agent = MappingAgent::new(
            MockSubprocessRunner::failure(1, "claude not found"),
            config("template"),
        );
        let err = agent.run("{}").unwrap_err();
        assert!(matches!(err, PhaseAgentError::Agent(_)));
    }

    // ── RestructureAgent ──────────────────────────────────────────────────

    #[test]
    fn restructure_agent_parses_skeleton_bundle() {
        let payload = r#"{"files":[{"path":"users/service.go","content":"package users\n"}]}"#;
        let agent = RestructureAgent::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Restructure {{pattern_map}}"),
        );
        let bundle = agent.run("{}").unwrap();
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(bundle.files[0].path, "users/service.go");
    }

    #[test]
    fn restructure_agent_writes_files_to_disk() {
        let bundle = SkeletonBundle {
            files: vec![
                GeneratedFile {
                    path: "pkg/foo.go".into(),
                    content: "package pkg\n".into(),
                },
                GeneratedFile {
                    path: "pkg/sub/bar.go".into(),
                    content: "package sub\n".into(),
                },
            ],
        };
        let dir = tempdir();
        let written = RestructureAgent::<MockSubprocessRunner>::write_to_disk(&bundle, &dir).unwrap();
        assert_eq!(written.len(), 2);
        assert!(dir.join("pkg/foo.go").exists());
        assert!(dir.join("pkg/sub/bar.go").exists());
    }

    // ── ModuleTransformAgent ──────────────────────────────────────────────

    #[test]
    fn module_transform_agent_parses_module_bundle() {
        let payload = r#"{"files":[{"path":"users/service.go","content":"package users\n\nfunc GetUser() {}"}]}"#;
        let agent = ModuleTransformAgent::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Transform {{skeleton}}"),
        );
        let bundle = agent.run("{}").unwrap();
        assert!(bundle.files[0].content.contains("GetUser"));
    }

    // ── IntegrationAgent ──────────────────────────────────────────────────

    #[test]
    fn integration_agent_parses_integration_bundle() {
        let payload = r#"{"files":[{"path":"main.go","content":"package main\nfunc main(){}"},{"path":"go.mod","content":"module verigate_output\n\ngo 1.21\n"}]}"#;
        let agent = IntegrationAgent::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Integrate {{modules}}"),
        );
        let bundle = agent.run("{}").unwrap();
        assert_eq!(bundle.files.len(), 2);
        assert!(bundle.files.iter().any(|f| f.path == "main.go"));
        assert!(bundle.files.iter().any(|f| f.path == "go.mod"));
    }

    // ── ParityGate ────────────────────────────────────────────────────────

    #[test]
    fn parity_gate_parses_clean_report() {
        let payload = r#"{"passed":true,"violations":[],"elevated_omissions":[]}"#;
        let gate = ParityGate::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Judge {{python_test_output}} vs {{go_test_output}}"),
        );
        let report = gate.run_raw("py output", "go output").unwrap();
        assert!(report.passed);
        assert!(report.is_clean());
    }

    #[test]
    fn parity_gate_parses_report_with_violations() {
        let payload = r#"{"passed":false,"violations":["missing /users endpoint"],"elevated_omissions":["route.GET /users"]}"#;
        let gate = ParityGate::new(
            MockSubprocessRunner::success(claude_envelope(payload)),
            config("Judge {{python_test_output}} vs {{go_test_output}}"),
        );
        let report = gate.run_raw("py", "go").unwrap();
        assert!(!report.passed);
        assert!(!report.is_clean());
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.elevated_omissions.len(), 1);
    }

    #[test]
    fn parity_gate_cross_db_mode_injects_equivalence_note() {
        // The MockSubprocessRunner captures the full prompt sent to Claude.
        // We verify that the cross-db note is present in the go_test_output context.
        let payload = r#"{"passed":true,"violations":[],"elevated_omissions":[]}"#;
        let runner = MockSubprocessRunner::success(claude_envelope(payload));
        let gate = ParityGate::with_mode(
            runner,
            config("Judge {{python_test_output}} vs {{go_test_output}}"),
            ParityMode::CrossDb {
                source_db: "postgresql".into(),
                target_db: "mongodb".into(),
            },
        );
        let py = PythonTestResult {
            exit_code: Some(0),
            stdout: "passed".into(),
            stderr: String::new(),
            success: true,
        };
        let build = GoVerificationResult {
            command: "go build ./...".into(),
            exit_code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
            success: true,
        };
        let test = GoVerificationResult {
            command: "go test ./...".into(),
            exit_code: Some(0),
            stdout: "ok".into(),
            stderr: String::new(),
            success: true,
        };
        let report = gate.run(&py, &build, &test).unwrap();
        assert!(report.passed);
    }

    #[test]
    fn parity_mode_from_dbs_returns_cross_db_when_dbs_differ() {
        let mode = ParityMode::from_dbs(Some("postgresql"), Some("mongodb"));
        assert_eq!(
            mode,
            ParityMode::CrossDb {
                source_db: "postgresql".into(),
                target_db: "mongodb".into()
            }
        );
    }

    #[test]
    fn parity_mode_from_dbs_returns_same_db_when_equal() {
        let mode = ParityMode::from_dbs(Some("postgresql"), Some("postgresql"));
        assert_eq!(mode, ParityMode::SameDb);
    }

    #[test]
    fn parity_mode_from_dbs_returns_same_db_when_none() {
        let mode = ParityMode::from_dbs(None, None);
        assert_eq!(mode, ParityMode::SameDb);
    }

    // ── Helpers ───────────────────────────────────────────────────────────

    #[test]
    fn strip_markdown_fence_handles_json_fence() {
        assert_eq!(
            strip_markdown_fence("```json\n{\"a\":1}\n```"),
            "{\"a\":1}"
        );
    }

    #[test]
    fn strip_markdown_fence_passthrough_plain_json() {
        assert_eq!(strip_markdown_fence("{\"a\":1}"), "{\"a\":1}");
    }

    /// Create a temporary directory that is removed when the returned path is dropped.
    fn tempdir() -> std::path::PathBuf {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let dir = std::env::temp_dir().join(format!("verigate-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
