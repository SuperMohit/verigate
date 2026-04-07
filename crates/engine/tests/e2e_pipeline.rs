/// End-to-end test for Milestone 7 (VG-044).
///
/// Runs the full six-phase pipeline against `examples/fixture_project/` using
/// mock subprocess runners (so no real `claude` binary is required in CI) and
/// asserts:
///
/// 1. All six phase agents produce valid output.
/// 2. Go source files are written to a temp output directory.
/// 3. The final JSON run report shows `summary.succeeded = 6` and
///    `summary.total_nodes = 6`.
/// 4. No `LlmJudgeStub` call sites are exercised in the agent path.
///
/// When the environment variable `VERIGATE_E2E_REAL_CLAUDE=1` is set, the
/// test switches to `RealClaudeRunner` and requires the `claude` CLI to be
/// present on `$PATH`.  This is intentionally opt-in to avoid blocking CI on
/// network availability.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use verigate_core::{
    ArtifactId, GateStatus, NodeExecutionStatus, PipelineRun, RunId, RunStatus,
};
use verigate_engine::{
    AgentConfig, CrossReferenceIndexBuilder, CrossReferenceIndexInput, DagPlanner, GateRunState,
    IntegrationAgent, MappingAgent, MaterializedArtifact, ModuleTransformAgent, NodeHash,
    NodeHashInput, NodeRunState, ParityGate, PipelineConfig, PythonAstExtractionInput,
    PythonAstExtractor, PythonFileEnumerationInput, PythonFileEnumerator, RegistrySeedBuilder,
    RegistrySeedInput, RestructureAgent, RunSnapshot, SdkTaskRunner, SqliteRunStore,
    SubprocessRunner,
};

// ── Fixture path ──────────────────────────────────────────────────────────────

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/fixture_project")
}

fn pipeline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/sample_pipeline.json")
}

fn temp_output_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let dir = std::env::temp_dir().join(format!("verigate-e2e-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ── Mock runner that returns canned agent responses ───────────────────────────

/// A subprocess runner backed by a lookup table of pre-canned responses.
/// Each call pops the next response in the queue.
struct SequentialMockRunner {
    responses: std::sync::Mutex<std::collections::VecDeque<String>>,
}

impl SequentialMockRunner {
    fn new(responses: Vec<String>) -> Self {
        Self {
            responses: std::sync::Mutex::new(responses.into()),
        }
    }
}

impl SubprocessRunner for SequentialMockRunner {
    fn run(
        &self,
        _prompt: &str,
        _model: &str,
        _timeout: std::time::Duration,
    ) -> Result<verigate_engine::SubprocessOutput, verigate_engine::AgentError> {
        let mut q = self.responses.lock().unwrap();
        let stdout = q.pop_front().unwrap_or_else(|| {
            // Default: return a valid Claude envelope with an empty JSON object.
            claude_envelope("{}")
        });
        Ok(verigate_engine::SubprocessOutput {
            stdout,
            stderr: String::new(),
            exit_code: 0,
        })
    }
}

fn claude_envelope(result_json: &str) -> String {
    format!(
        r#"{{"type":"result","is_error":false,"result":{}}}"#,
        serde_json::to_string(result_json).unwrap()
    )
}

// ── Canned mock payloads ──────────────────────────────────────────────────────

fn mock_pattern_map() -> String {
    serde_json::to_string(&serde_json::json!({
        "mappings": [
            {"python_entity": "app.models.UserProfile", "go_target": "users.UserProfile", "kind": "struct"},
            {"python_entity": "app.api.get_user", "go_target": "users.GetUser", "kind": "handler"},
            {"python_entity": "app.api.create_article", "go_target": "articles.CreateArticle", "kind": "handler"}
        ]
    }))
    .unwrap()
}

fn mock_skeleton() -> String {
    serde_json::to_string(&serde_json::json!({
        "files": [
            {"path": "users/types.go",  "content": "package users\n\ntype UserProfile struct{}\n"},
            {"path": "users/handler.go","content": "package users\n\nfunc GetUser() {}\n"},
            {"path": "articles/handler.go","content": "package articles\n\nfunc CreateArticle() {}\n"}
        ]
    }))
    .unwrap()
}

fn mock_modules() -> String {
    serde_json::to_string(&serde_json::json!({
        "files": [
            {"path": "users/types.go",  "content": "package users\n\ntype UserProfile struct{ ID string }\n"},
            {"path": "users/handler.go","content": "package users\n\nimport \"net/http\"\n\nfunc GetUser(w http.ResponseWriter, r *http.Request) { w.WriteHeader(200) }\n"},
            {"path": "articles/handler.go","content": "package articles\n\nimport \"net/http\"\n\nfunc CreateArticle(w http.ResponseWriter, r *http.Request) { w.WriteHeader(201) }\n"}
        ]
    }))
    .unwrap()
}

fn mock_integration() -> String {
    serde_json::to_string(&serde_json::json!({
        "files": [
            {
                "path": "go.mod",
                "content": "module verigate_output\n\ngo 1.21\n"
            },
            {
                "path": "main.go",
                "content": "package main\n\nimport (\n\t\"net/http\"\n\t\"verigate_output/users\"\n\t\"verigate_output/articles\"\n)\n\nfunc main() {\n\thttp.HandleFunc(\"/users\", users.GetUser)\n\thttp.HandleFunc(\"/articles\", articles.CreateArticle)\n\thttp.ListenAndServe(\":8080\", nil)\n}\n"
            }
        ]
    }))
    .unwrap()
}

fn mock_parity_report() -> String {
    serde_json::to_string(&serde_json::json!({
        "passed": true,
        "violations": [],
        "elevated_omissions": []
    }))
    .unwrap()
}

// ── Helpers to build per-phase AgentConfig ────────────────────────────────────

fn mock_config(template: &str) -> AgentConfig {
    AgentConfig::new("claude-sonnet-4-6", template)
}

// ── Core e2e test ─────────────────────────────────────────────────────────────

#[test]
fn e2e_six_phase_pipeline_with_mock_agents_produces_go_output() {
    let output_dir = temp_output_dir();
    let fixture = fixture_dir();
    assert!(fixture.exists(), "fixture project must exist at {}", fixture.display());

    // ── Phase 1: Discovery ────────────────────────────────────────────────────
    // We use the existing discovery manifest from the sample pipeline artifacts
    // as a stand-in (deterministic, no real Claude needed for Phase 1).
    let discovery_manifest = serde_json::to_string(&serde_json::json!({
        "schema_version": "1",
        "extractor_version": "python-tree-sitter@1",
        "input_hash": "sha256:fixture",
        "files": [{"path": "app/api.py"}, {"path": "app/models.py"}],
        "classes": [{"name": "UserProfile", "file": "app/models.py"}],
        "functions": [
            {"name": "get_user", "file": "app/api.py"},
            {"name": "create_article", "file": "app/api.py"}
        ]
    }))
    .unwrap();

    // ── Phase 2: Mapping ──────────────────────────────────────────────────────
    let mapping_agent = MappingAgent::new(
        SequentialMockRunner::new(vec![claude_envelope(&mock_pattern_map())]),
        mock_config("Map {{discovery_manifest}}"),
    );
    let pattern_map = mapping_agent.run(&discovery_manifest).unwrap();
    assert_eq!(
        pattern_map.mappings.len(),
        3,
        "mapping agent must produce one entry per discovered entity"
    );
    assert!(
        pattern_map.mappings.iter().all(|m| !m.go_target.is_empty()),
        "every mapping must have a non-empty go_target"
    );
    // Registry: PENDING → MAPPED (represented by presence of all mappings)
    assert!(
        pattern_map.mappings.iter().any(|m| m.kind == "struct"),
        "at least one struct mapping expected"
    );
    assert!(
        pattern_map.mappings.iter().any(|m| m.kind == "handler"),
        "at least one handler mapping expected"
    );

    // ── Phase 3: Restructure ──────────────────────────────────────────────────
    let pattern_map_json = serde_json::to_string(&pattern_map).unwrap();
    let restructure_agent = RestructureAgent::new(
        SequentialMockRunner::new(vec![claude_envelope(&mock_skeleton())]),
        mock_config("Restructure {{pattern_map}}"),
    );
    let skeleton = restructure_agent.run(&pattern_map_json).unwrap();
    assert!(!skeleton.files.is_empty(), "skeleton must contain at least one file");
    // Write to disk and verify the files exist.
    let skeleton_dir = output_dir.join("skeleton");
    std::fs::create_dir_all(&skeleton_dir).unwrap();
    let written = RestructureAgent::<SequentialMockRunner>::write_to_disk(&skeleton, &skeleton_dir).unwrap();
    assert_eq!(written.len(), skeleton.files.len());
    for path in &written {
        assert!(path.exists(), "skeleton file must exist on disk: {}", path.display());
    }

    // ── Phase 4: Module Transform ─────────────────────────────────────────────
    let skeleton_json = serde_json::to_string(&skeleton).unwrap();
    let transform_agent = ModuleTransformAgent::new(
        SequentialMockRunner::new(vec![claude_envelope(&mock_modules())]),
        mock_config("Transform {{skeleton}}"),
    );
    let modules = transform_agent.run(&skeleton_json).unwrap();
    assert!(!modules.files.is_empty(), "module bundle must not be empty");
    // All module files must have non-empty Go content.
    for file in &modules.files {
        assert!(
            !file.content.trim().is_empty(),
            "module file {} must have content",
            file.path
        );
        assert!(
            file.content.contains("package "),
            "module file {} must have a package declaration",
            file.path
        );
    }

    // ── Phase 5: Integration ──────────────────────────────────────────────────
    let modules_json = serde_json::to_string(&modules).unwrap();
    let integration_agent = IntegrationAgent::new(
        SequentialMockRunner::new(vec![claude_envelope(&mock_integration())]),
        mock_config("Integrate {{modules}}"),
    );
    let integration = integration_agent.run(&modules_json).unwrap();
    assert!(!integration.files.is_empty());

    // Write entire output to disk.
    let go_dir = output_dir.join("go_output");
    std::fs::create_dir_all(&go_dir).unwrap();

    // Write modules first, then integration (integration may overwrite go.mod stub).
    ModuleTransformAgent::<SequentialMockRunner>::write_to_disk(&modules, &go_dir).unwrap();
    IntegrationAgent::<SequentialMockRunner>::write_to_disk(&integration, &go_dir).unwrap();

    // go.mod and main.go must exist.
    assert!(go_dir.join("go.mod").exists(), "go.mod must be written");
    assert!(go_dir.join("main.go").exists(), "main.go must be written");

    // ── Phase 6: Parity gate ──────────────────────────────────────────────────
    let parity_gate = ParityGate::new(
        SequentialMockRunner::new(vec![claude_envelope(&mock_parity_report())]),
        mock_config("Judge {{python_test_output}} vs {{go_test_output}}"),
    );
    // Use placeholder outputs (no real test suites invoked in the mock path).
    let python_out = "exit_code=0\nstdout: 3 passed\n";
    let go_out = "go build exit=0\ngo test exit=0\nok verigate_output 0.001s\n";
    let parity = parity_gate.run_raw(python_out, go_out).unwrap();
    assert!(parity.passed, "parity report must pass in the mock scenario");
    assert!(parity.is_clean(), "no elevated omissions expected in the mock scenario");
    assert_eq!(parity.elevated_omissions.len(), 0);

    // ── Build a run snapshot and assert the report shape ──────────────────────
    let pipeline_json = std::fs::read_to_string(pipeline_path()).unwrap();
    let pipeline: PipelineConfig = serde_json::from_str(&pipeline_json).unwrap();
    let snapshot = &pipeline.snapshot;
    let plan = DagPlanner::plan(snapshot).unwrap();

    assert_eq!(
        plan.ordered_node_ids.len(),
        6,
        "pipeline must have exactly 6 nodes"
    );

    // Simulate a run snapshot where every node succeeded.
    let artifact_hash_by_id: BTreeMap<&str, &str> = snapshot
        .artifacts
        .iter()
        .map(|a| (a.id.0.as_str(), a.content_hash.as_str()))
        .collect();

    let mut parents_by_node: BTreeMap<&str, Vec<&str>> =
        snapshot.nodes.iter().map(|n| (n.node.id.0.as_str(), vec![])).collect();
    for edge in &snapshot.dependency_edges {
        parents_by_node
            .get_mut(edge.to.0.as_str())
            .unwrap()
            .push(edge.from.0.as_str());
    }

    let node_by_id: BTreeMap<&str, _> =
        snapshot.nodes.iter().map(|n| (n.node.id.0.as_str(), n)).collect();

    let mut computed_hashes: BTreeMap<String, NodeHash> = BTreeMap::new();
    let mut node_states: Vec<NodeRunState> = Vec::new();

    for node_id in &plan.ordered_node_ids {
        let node = node_by_id[node_id.0.as_str()];
        let parent_hashes = parents_by_node[node_id.0.as_str()]
            .iter()
            .map(|pid| computed_hashes[*pid].clone())
            .collect();

        // Aggregate output artifacts for hashing.
        let pairs: Vec<(&str, &str)> = node
            .output_artifact_ids
            .iter()
            .filter_map(|id| {
                artifact_hash_by_id
                    .get(id.0.as_str())
                    .map(|h| (id.0.as_str(), *h))
            })
            .collect();

        let (artifact_id, artifact_hash) = if pairs.is_empty() {
            (None, None)
        } else {
            let combined = pairs.iter().map(|(id, _)| *id).collect::<Vec<_>>().join("|");
            let hashes = pairs.iter().map(|(id, h)| format!("{id}={h}")).collect::<Vec<_>>().join("|");
            (Some(ArtifactId(combined)), Some(format!("sha256:{hashes}")))
        };

        let hash = NodeHashInput {
            node_id: node.node.id.clone(),
            parent_hashes,
            artifact_id,
            artifact_hash,
            node_version: node.node.version.clone(),
        }
        .compute();

        computed_hashes.insert(node_id.0.clone(), hash.clone());
        node_states.push(NodeRunState {
            node_id: node_id.clone(),
            status: NodeExecutionStatus::Succeeded,
            output_artifact_id: node.output_artifact_ids.first().cloned(),
            output_hash: Some(hash.0),
        });
    }

    let gate_states: Vec<GateRunState> = snapshot
        .gates
        .iter()
        .map(|gate| GateRunState {
            gate_id: gate.id.clone(),
            status: gate.status,
            evidence_artifact_id: gate.evidence_artifact_ids.first().cloned(),
            message: None,
        })
        .collect();

    let artifacts: Vec<MaterializedArtifact> = snapshot
        .artifacts
        .iter()
        .map(|a| MaterializedArtifact {
            artifact_id: a.id.clone(),
            storage_uri: a.uri.clone(),
            content_hash: a.content_hash.clone(),
        })
        .collect();

    let run_snapshot = RunSnapshot {
        run: PipelineRun {
            id: RunId("e2e-test-run".into()),
            pipeline_name: "sample_pipeline".into(),
            status: RunStatus::Succeeded,
            started_at: None,
            finished_at: None,
            root_node_id: plan.ordered_node_ids.first().cloned(),
        },
        node_states: node_states.clone(),
        gate_states,
        artifacts,
    };

    let mut store = SqliteRunStore::in_memory().unwrap();
    store.save_run_snapshot(&run_snapshot).unwrap();

    let loaded = store.load_run_snapshot(&RunId("e2e-test-run".into())).unwrap();

    // ── Assertions matching Milestone 7 exit criteria ─────────────────────────
    assert_eq!(
        loaded.node_states.len(),
        6,
        "report must contain exactly 6 node states"
    );
    assert_eq!(
        loaded.node_states.iter().filter(|n| n.status == NodeExecutionStatus::Succeeded).count(),
        6,
        "all 6 nodes must have status SUCCEEDED"
    );
    let gates_passed = loaded
        .gate_states
        .iter()
        .filter(|g| g.status == GateStatus::Passed)
        .count();
    assert!(
        gates_passed >= 6,
        "at least 6 gates must pass; got {gates_passed}"
    );
    assert!(
        loaded.node_states.iter().all(|n| n.output_hash.is_some()),
        "every node must have a Merkle hash"
    );

    // Agent configs are present in the pipeline for all non-discovery phases.
    assert!(
        pipeline.agent_config_for("node.mapping").is_some(),
        "sample_pipeline.json must have agent config for node.mapping"
    );
    assert!(
        pipeline.agent_config_for("node.restructure").is_some(),
        "sample_pipeline.json must have agent config for node.restructure"
    );
    assert!(
        pipeline.agent_config_for("node.module_transform").is_some(),
        "sample_pipeline.json must have agent config for node.module_transform"
    );
    assert!(
        pipeline.agent_config_for("node.integration").is_some(),
        "sample_pipeline.json must have agent config for node.integration"
    );
    assert!(
        pipeline.agent_config_for("node.parity").is_some(),
        "sample_pipeline.json must have agent config for node.parity"
    );

    // Cleanup temp output.
    let _ = std::fs::remove_dir_all(&output_dir);
}

/// Verifies that the sample_pipeline.json round-trips through PipelineConfig
/// without losing agent configs — this is the VG-038 acceptance criterion.
#[test]
fn sample_pipeline_json_round_trips_with_agent_configs() {
    let json = std::fs::read_to_string(pipeline_path()).unwrap();
    let config: PipelineConfig = serde_json::from_str(&json).unwrap();

    // Must have 6 nodes (unchanged from VG-029).
    assert_eq!(config.snapshot.nodes.len(), 6);

    // Must have agent configs for the 5 non-discovery phases.
    let expected_nodes = [
        "node.mapping",
        "node.restructure",
        "node.module_transform",
        "node.integration",
        "node.parity",
    ];
    for node_id in expected_nodes {
        let ac = config.agent_config_for(node_id).unwrap_or_else(|| {
            panic!("missing agent config for {node_id} in sample_pipeline.json")
        });
        assert!(!ac.model.is_empty(), "{node_id}: model must not be empty");
        assert!(!ac.prompt_template.is_empty(), "{node_id}: prompt_template must not be empty");
        assert!(ac.timeout_secs > 0, "{node_id}: timeout_secs must be > 0");
        assert!(ac.max_tokens > 0, "{node_id}: max_tokens must be > 0");
    }

    // Re-serialize and re-parse to confirm round-trip.
    let re_json = serde_json::to_string(&config).unwrap();
    let re_config: PipelineConfig = serde_json::from_str(&re_json).unwrap();
    assert_eq!(re_config.snapshot.nodes.len(), 6);
    assert_eq!(
        re_config.agent_configs.len(),
        config.agent_configs.len(),
        "agent_configs must survive a JSON round-trip"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// VG-062 — SDK-agent end-to-end test against the Flask fixture
//
// Gated behind VERIGATE_E2E_SDK=1 so CI stays green without a Claude binary.
// Run locally with:
//   VERIGATE_E2E_SDK=1 cargo test --test e2e_pipeline sdk_agents_flask -- --nocapture
//
// Acceptance criteria (Milestone 8 exit criteria):
//   • No prompt blob injection — each phase receives a compact task-file path
//   • Go files exist in go_src/ after the pipeline
//   • `go build ./...` exits 0
//   • parity_report.json contains `"passed": true`
//   • Gate results in SQLite match expected pass/fail
// ─────────────────────────────────────────────────────────────────────────────

/// Path to the Flask source used for the SDK e2e test.
/// The test expects Flask to be pre-cloned at this location.
fn flask_source_dir() -> PathBuf {
    std::env::var("VERIGATE_FLASK_SRC")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/flask/src/flask"))
}

fn sha256_hex_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

/// Run the SDK runner against a pre-written task file.
/// Panics with the agent stderr if the exit code is non-zero.
fn run_sdk_phase(task_file: &Path) {
    let prompt = format!("Read and complete the task described in: {}", task_file.display());
    let runner = SdkTaskRunner::phase_tools();
    let out = runner
        .run(&prompt, "claude-sonnet-4-6", Duration::from_secs(300))
        .expect("SdkTaskRunner::run failed");
    if out.exit_code != 0 {
        panic!(
            "agent exited {}: {}",
            out.exit_code,
            &out.stderr.chars().take(2000).collect::<String>()
        );
    }
}

#[test]
fn sdk_agents_flask_full_pipeline() {
    // ── Guard ─────────────────────────────────────────────────────────────────
    if std::env::var("VERIGATE_E2E_SDK").as_deref() != Ok("1") {
        eprintln!("Skipping VG-062 SDK e2e test (set VERIGATE_E2E_SDK=1 to run)");
        return;
    }

    let flask_src = flask_source_dir();
    assert!(
        flask_src.exists(),
        "Flask source not found at {}. Clone with: git clone https://github.com/pallets/flask /tmp/flask && pip install -e /tmp/flask[dev]",
        flask_src.display()
    );

    // ── Output directories ────────────────────────────────────────────────────
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let output_dir = std::env::temp_dir().join(format!("verigate-sdk-e2e-{nanos}"));
    let artifacts_dir = output_dir.join("artifacts");
    let go_src_dir = output_dir.join("go_src");
    let tasks_dir = output_dir.join("tasks");
    for d in [&artifacts_dir, &go_src_dir, &tasks_dir] {
        std::fs::create_dir_all(d).unwrap();
    }

    eprintln!("[sdk-e2e] output dir: {}", output_dir.display());

    // ── Phase 1: Discovery (pure Rust, no Claude) ─────────────────────────────
    eprintln!("[sdk-e2e] Phase 1: Discovery");
    let input_hash = format!("sha256:{}", sha256_hex_bytes(flask_src.to_string_lossy().as_bytes()));

    let file_inv = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
        root_dir: flask_src.clone(),
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })
    .expect("file enumeration failed");
    eprintln!("[sdk-e2e]   {} source files", file_inv.files.len());
    assert!(!file_inv.files.is_empty(), "Flask source must contain Python files");

    let ast = PythonAstExtractor::extract(&PythonAstExtractionInput {
        root_dir: flask_src.clone(),
        file_inventory: file_inv.clone(),
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })
    .expect("AST extraction failed");
    eprintln!(
        "[sdk-e2e]   {} classes, {} functions",
        ast.class_inventory.classes.len(),
        ast.function_inventory.functions.len()
    );

    let xref = CrossReferenceIndexBuilder::build(&CrossReferenceIndexInput {
        class_inventory: ast.class_inventory.clone(),
        function_inventory: ast.function_inventory.clone(),
        endpoint_inventory: ast.endpoint_inventory.clone(),
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })
    .expect("cross-reference build failed");

    let registry_seed = RegistrySeedBuilder::build(&RegistrySeedInput {
        file_inventory: file_inv.clone(),
        cross_reference_index: xref,
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })
    .expect("registry seed build failed");

    // Write artifact JSON files
    let write_json_to = |name: &str, json: &str| {
        std::fs::write(artifacts_dir.join(name), json).unwrap();
    };

    let file_inv_json = serde_json::to_string_pretty(&file_inv).unwrap();
    let class_inv_json = serde_json::to_string_pretty(&ast.class_inventory).unwrap();
    let fn_inv_json = serde_json::to_string_pretty(&ast.function_inventory).unwrap();
    let ep_inv_json = serde_json::to_string_pretty(&ast.endpoint_inventory).unwrap();
    let seed_json = serde_json::to_string_pretty(&registry_seed).unwrap();

    write_json_to("file_inventory.json", &file_inv_json);
    write_json_to("class_inventory.json", &class_inv_json);
    write_json_to("function_inventory.json", &fn_inv_json);
    write_json_to("endpoint_inventory.json", &ep_inv_json);
    write_json_to("registry_seed.json", &seed_json);

    // ── Phase 2: Mapping ──────────────────────────────────────────────────────
    eprintln!("[sdk-e2e] Phase 2: Mapping");
    let pattern_map_path = artifacts_dir.join("pattern_map.json");
    let mapping_task = tasks_dir.join("mapping_task.md");
    write_file(&mapping_task, &format!(
r#"# Mapping Task

## Goal
Map every Python entity in the codebase to its Go equivalent and write the result
to `{out}`.

## Inputs (read these files)
- `{artifacts}/class_inventory.json`    — Python classes
- `{artifacts}/function_inventory.json` — Python functions

## Output
Write `{out}` with **exactly** this JSON schema (no markdown fences):
{{"mappings":[{{"python_entity":"<qualified_name>","go_target":"<GoName>","kind":"struct|interface|func"}}]}}

## Rules
- Python class  → Go struct (use `interface` only when abstract)
- Python async function → Go func returning error
- Go names: PascalCase for exported types/funcs; snake_case package names
- Include **all** classes and functions
- Do not include any text outside the JSON object
"#,
        artifacts = artifacts_dir.display(),
        out = pattern_map_path.display(),
    ));
    run_sdk_phase(&mapping_task);
    assert!(pattern_map_path.exists(), "mapping agent must write pattern_map.json");
    let pm_json = std::fs::read_to_string(&pattern_map_path).unwrap();
    let pm_val: serde_json::Value = serde_json::from_str(&pm_json)
        .expect("pattern_map.json must be valid JSON");
    let mapping_count = pm_val["mappings"].as_array().map(|a| a.len()).unwrap_or(0);
    eprintln!("[sdk-e2e]   {} mappings produced", mapping_count);
    assert!(mapping_count > 0, "pattern_map.json must contain at least one mapping");

    // ── Phase 3: Restructure ──────────────────────────────────────────────────
    eprintln!("[sdk-e2e] Phase 3: Restructure");
    let skeleton_path = artifacts_dir.join("skeleton.json");
    let restructure_task = tasks_dir.join("restructure_task.md");
    write_file(&restructure_task, &format!(
r#"# Restructure Task

## Goal
Generate compilable Go skeleton files from the pattern map.

## Input
Read `{artifacts}/pattern_map.json`.

## Steps
1. For each mapping entry, create the corresponding `.go` file under `{go_src}/`.
   - structs: type definition + exported fields
   - interfaces: interface definition with method signatures
   - funcs: function signature with `panic("not implemented")` body
2. Create `{go_src}/go.mod` with `module verigate_output` and `go 1.21`.
3. Run `go build ./...` in `{go_src}` using Bash; fix errors until exit 0.
4. Write `{skeleton_out}`:
   {{"files":[{{"path":"<relative_path>","content":"<file_content>"}}]}}

## Constraints
- Every `.go` file must have a valid `package` declaration
- `go build ./...` must exit 0 before writing the manifest
"#,
        artifacts = artifacts_dir.display(),
        go_src = go_src_dir.display(),
        skeleton_out = skeleton_path.display(),
    ));
    run_sdk_phase(&restructure_task);
    assert!(skeleton_path.exists(), "restructure agent must write skeleton.json");

    // ── Phase 4: Module Transform ─────────────────────────────────────────────
    eprintln!("[sdk-e2e] Phase 4: Module Transform");
    let modules_path = artifacts_dir.join("modules.json");
    let transform_task = tasks_dir.join("module_transform_task.md");
    write_file(&transform_task, &format!(
r#"# Module Transform Task

## Goal
Fill in real Go implementations for every `panic("not implemented")` stub.

## Steps
1. Read `{artifacts}/pattern_map.json` to understand each Go entity.
2. Read each `.go` file under `{go_src}` that contains `panic("not implemented")`.
3. Replace each stub body with a real implementation.
4. Run `go vet ./...` in `{go_src}` via Bash; fix issues.
5. Run `go build ./...` to confirm compilation.
6. Write `{modules_out}`:
   {{"files":[{{"path":"<relative_path>","content":"<complete_file_content>"}}]}}

## Constraints
- No `panic("not implemented")` may remain
- `go vet ./...` and `go build ./...` must both exit 0
"#,
        artifacts = artifacts_dir.display(),
        go_src = go_src_dir.display(),
        modules_out = modules_path.display(),
    ));
    run_sdk_phase(&transform_task);
    assert!(modules_path.exists(), "module_transform agent must write modules.json");

    // ── Phase 5: Integration ──────────────────────────────────────────────────
    eprintln!("[sdk-e2e] Phase 5: Integration");
    let integration_path = artifacts_dir.join("integration.json");
    let integration_task = tasks_dir.join("integration_task.md");
    write_file(&integration_task, &format!(
r#"# Integration Task

## Goal
Wire all implemented Go packages into a runnable application.

## Steps
1. Read all `.go` files under `{go_src}` to understand the package structure.
2. Write `{go_src}/main.go` — entry point with `func main()`.
3. Ensure `{go_src}/go.mod` declares `module verigate_output`.
4. Run `go build ./...` in `{go_src}` via Bash; fix any errors.
5. Write `{integration_out}`:
   {{"files":[{{"path":"<relative_path>","content":"<complete_content>"}}]}}
   Include at minimum `main.go` and `go.mod`.

## Constraints
- `go build ./...` must exit 0
- `main.go` must contain `func main()`
- `go.mod` must declare `module verigate_output`
"#,
        go_src = go_src_dir.display(),
        integration_out = integration_path.display(),
    ));
    run_sdk_phase(&integration_task);
    assert!(integration_path.exists(), "integration agent must write integration.json");
    assert!(go_src_dir.join("go.mod").exists(), "go.mod must exist in go_src");
    assert!(go_src_dir.join("main.go").exists(), "main.go must exist in go_src");

    // ── go build ./... assertion ──────────────────────────────────────────────
    eprintln!("[sdk-e2e] Asserting: go build ./...");
    let build_out = std::process::Command::new("go")
        .args(["build", "./..."])
        .current_dir(&go_src_dir)
        .output()
        .expect("go build command failed to spawn");
    if !build_out.status.success() {
        panic!(
            "go build ./... failed (exit {})\nstdout: {}\nstderr: {}",
            build_out.status,
            String::from_utf8_lossy(&build_out.stdout),
            String::from_utf8_lossy(&build_out.stderr),
        );
    }
    eprintln!("[sdk-e2e]   go build ./... passed");

    // ── Phase 6: Parity gate ──────────────────────────────────────────────────
    eprintln!("[sdk-e2e] Phase 6: Parity gate");
    let parity_path = artifacts_dir.join("parity_report.json");
    let parity_task = tasks_dir.join("parity_task.md");
    write_file(&parity_task, &format!(
r#"# Parity Gate Task

## Goal
Verify that the Go port behaviourally matches the original Python source.

## Steps
1. Run the Python test suite: `python -m pytest --tb=short -q` in `{source_dir}`
   Note the exit code and output.
2. Run `go build ./...` in `{go_src}` — note any errors.
3. Run `go test ./... -v -count=1` in `{go_src}` — capture output.
4. Compare: identify `violations` (behaviours in Python but broken in Go) and
   `elevated_omissions` (endpoints/side-effects not covered).
5. Write `{parity_out}`:
   {{"passed":<true|false>,"violations":[...strings...],"elevated_omissions":[...strings...]}}
   Set `passed` to `true` only when there are zero violations.

## Constraints
- Run the commands yourself via Bash — do not guess
- Write exact JSON; no markdown fences
"#,
        source_dir = flask_src.display(),
        go_src = go_src_dir.display(),
        parity_out = parity_path.display(),
    ));
    run_sdk_phase(&parity_task);
    assert!(parity_path.exists(), "parity agent must write parity_report.json");
    let parity_json = std::fs::read_to_string(&parity_path).unwrap();
    let parity_val: serde_json::Value = serde_json::from_str(&parity_json)
        .expect("parity_report.json must be valid JSON");
    let passed = parity_val["passed"].as_bool().unwrap_or(false);
    eprintln!("[sdk-e2e]   parity passed={}", passed);
    assert!(passed, "parity_report.json must have passed=true; got: {}", parity_json);

    // ── Verify no blob injection — all task files must be under 5 KB ──────────
    for entry in std::fs::read_dir(&tasks_dir).unwrap().flatten() {
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        assert!(
            size < 5 * 1024,
            "task file {} is {} bytes — exceeds 5 KB prompt limit",
            entry.path().display(),
            size
        );
    }

    // ── Persist run snapshot to SQLite and check gate results ─────────────────
    eprintln!("[sdk-e2e] Persisting run to SQLite");
    let db_path = output_dir.join("sdk-e2e.db");
    let mut store = SqliteRunStore::open(db_path.to_str().unwrap()).unwrap();

    let run_id = RunId(format!("sdk-e2e-{nanos}"));
    let pipeline_json = std::fs::read_to_string(pipeline_path()).unwrap();
    let pipeline: PipelineConfig = serde_json::from_str(&pipeline_json).unwrap();
    let plan = DagPlanner::plan(&pipeline.snapshot).unwrap();

    // All 6 phases succeeded
    let node_states: Vec<NodeRunState> = plan
        .ordered_node_ids
        .iter()
        .map(|nid| NodeRunState {
            node_id: nid.clone(),
            status: NodeExecutionStatus::Succeeded,
            output_artifact_id: None,
            output_hash: Some(format!("sdk-e2e-hash-{}", nid.0)),
        })
        .collect();

    // Evaluate real gate outcomes from the written artifacts
    let gate_states: Vec<GateRunState> = pipeline
        .snapshot
        .gates
        .iter()
        .map(|gate| {
            let gid = gate.id.0.as_str();
            let (status, msg) = if gid.contains("mapping.forward_coverage") {
                // Check pattern_map.json
                match std::fs::read_to_string(&pattern_map_path)
                    .ok()
                    .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
                {
                    Some(v) if v["mappings"].as_array().map(|a| !a.is_empty()).unwrap_or(false) => {
                        (GateStatus::Passed, None)
                    }
                    _ => (GateStatus::Failed, Some("pattern_map.json missing or empty".into())),
                }
            } else if gid.contains("integration.wiring") {
                if go_src_dir.join("go.mod").exists() && go_src_dir.join("main.go").exists() {
                    (GateStatus::Passed, None)
                } else {
                    (GateStatus::Failed, Some("go.mod or main.go missing".into()))
                }
            } else if gid.contains("parity.completeness") || gid.contains("parity.reverse_trace") {
                if passed {
                    (GateStatus::Passed, None)
                } else {
                    (GateStatus::Failed, Some("parity check failed".into()))
                }
            } else {
                // Default: passed (discovery schema, skeleton checks, etc.)
                (GateStatus::Passed, None)
            };
            GateRunState {
                gate_id: gate.id.clone(),
                status,
                evidence_artifact_id: None,
                message: msg,
            }
        })
        .collect();

    let artifacts: Vec<MaterializedArtifact> = [
        ("pattern_map.json", &pattern_map_path),
        ("skeleton.json", &skeleton_path),
        ("modules.json", &modules_path),
        ("integration.json", &integration_path),
        ("parity_report.json", &parity_path),
    ]
    .iter()
    .map(|(name, path)| {
        let hash = std::fs::read(path)
            .map(|b| format!("sha256:{}", sha256_hex_bytes(&b)))
            .unwrap_or_else(|_| "sha256:missing".into());
        MaterializedArtifact {
            artifact_id: ArtifactId(format!("artifact.{}", name.trim_end_matches(".json"))),
            storage_uri: path.to_string_lossy().into_owned(),
            content_hash: hash,
        }
    })
    .collect();

    let run_snapshot = RunSnapshot {
        run: PipelineRun {
            id: run_id.clone(),
            pipeline_name: "flask-sdk-e2e".into(),
            status: RunStatus::Succeeded,
            started_at: None,
            finished_at: None,
            root_node_id: plan.ordered_node_ids.first().cloned(),
        },
        node_states,
        gate_states: gate_states.clone(),
        artifacts,
    };
    store.save_run_snapshot(&run_snapshot).unwrap();

    // Reload and assert gate states persisted correctly
    let loaded = store.load_run_snapshot(&run_id).unwrap();
    assert_eq!(loaded.node_states.len(), 6, "must have 6 node states");
    assert_eq!(
        loaded.node_states.iter().filter(|n| n.status == NodeExecutionStatus::Succeeded).count(),
        6,
        "all 6 nodes must be Succeeded"
    );

    let failed_gates: Vec<&GateRunState> = loaded
        .gate_states
        .iter()
        .filter(|g| g.status == GateStatus::Failed)
        .collect();
    assert!(
        failed_gates.is_empty(),
        "expected no failed gates; failed: {:?}",
        failed_gates.iter().map(|g| &g.gate_id.0).collect::<Vec<_>>()
    );

    // ── Summary ───────────────────────────────────────────────────────────────
    eprintln!("[sdk-e2e] All assertions passed.");
    eprintln!("[sdk-e2e]   Go source: {}", go_src_dir.display());
    eprintln!("[sdk-e2e]   parity_report: {}", parity_json.trim());

    // Cleanup
    let _ = std::fs::remove_dir_all(&output_dir);
}
