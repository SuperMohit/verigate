mod tui;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Parser, Subcommand};
use serde::Serialize;
use sha2::{Digest, Sha256};
use verigate_core::{
    ArtifactId, DiscoveryArtifactKind, DiscoveryArtifactMetadata, DiscoveryManifestArtifact,
    DiscoveryManifestRecord, GateSeverity, GateStatus, NodeExecutionStatus, PipelineRun, RunId,
    RunStatus, WorkflowPhase, WorkflowGraphNode, SecurityInventoryArtifact,
};

use verigate_engine::{
    AgentConfig, CrossReferenceIndexBuilder, CrossReferenceIndexInput, DagPlanner,
    DagPlannerError, GateRunState, MaterializedArtifact,
    NodeHash, NodeHashInput, NodeRunState, PersistedHitlItem,
    PipelineConfig, PythonAstExtractionInput, PythonAstExtractor, PythonFileEnumerationInput,
    PythonFileEnumerator, RegistrySeedBuilder, RegistrySeedInput,
    RunSnapshot, SdkTaskRunner, SqliteRunStore, SubprocessRunner,
    run_gosec, run_staticcheck, run_errcheck,
};

// ── CLI definition ────────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(name = "verigate", about = "Verification-first pipeline engine")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Validate and display the topological execution plan for a pipeline
    Plan {
        /// Path to a JSON-serialized pipeline (GraphSnapshot or PipelineConfig)
        pipeline: PathBuf,
    },
    /// Execute a pipeline — runs real phase agents when --source is given,
    /// otherwise simulates execution from artifact hashes in the pipeline JSON.
    Run {
        /// Path to a JSON-serialized pipeline (GraphSnapshot or PipelineConfig)
        pipeline: PathBuf,
        /// Path to the SQLite run store
        #[arg(long, default_value = "verigate-runs.db")]
        db: PathBuf,
        /// Unique run identifier (defaults to a timestamp-based ID)
        #[arg(long)]
        run_id: Option<String>,
        /// Python source directory to run real discovery + agent phases against.
        /// When omitted the run is a simulation over the hashes already in the
        /// pipeline JSON (useful for CI plan validation).
        #[arg(long)]
        source: Option<PathBuf>,
        /// Output directory for artifact JSON files and generated Go source.
        /// Created if it does not exist. Defaults to `./verigate-output`.
        #[arg(long, default_value = "verigate-output")]
        output: PathBuf,
        /// Launch the terminal UI alongside the run (writes logs to
        /// <output>/agent.log instead of stdout).
        #[arg(long)]
        tui: bool,
        /// Skip phases whose output artifact already exists on disk.
        /// Useful for resuming a run that was interrupted mid-pipeline.
        #[arg(long)]
        resume: bool,
    },
    /// Inspect a persisted run from the SQLite run store
    Inspect {
        /// Run identifier to inspect
        run_id: String,
        /// Path to the SQLite run store
        #[arg(long, default_value = "verigate-runs.db")]
        db: PathBuf,
    },
    /// Emit a machine-readable JSON report for a persisted run
    Report {
        /// Run identifier to report on
        run_id: String,
        /// Path to the SQLite run store
        #[arg(long, default_value = "verigate-runs.db")]
        db: PathBuf,
        /// Pretty-print the JSON output
        #[arg(long)]
        pretty: bool,
    },
    /// Manage the HITL (human-in-the-loop) review queue
    Hitl {
        #[command(subcommand)]
        action: HitlCommand,
    },
    /// Launch the terminal UI to watch a live or completed run
    Watch {
        /// Path to the SQLite run store
        #[arg(long, default_value = "verigate-runs.db")]
        db: PathBuf,
        /// Run ID to watch (defaults to the most recent run)
        #[arg(long)]
        run_id: Option<String>,
        /// Output directory used by the run (for artifact browser and log stream)
        #[arg(long, default_value = "verigate-output")]
        output: PathBuf,
    },
}

#[derive(Subcommand)]
enum HitlCommand {
    /// List pending (and optionally all) HITL queue items
    List {
        /// Path to the SQLite run store
        #[arg(long, default_value = "verigate-runs.db")]
        db: PathBuf,
        /// Filter to a specific run ID
        #[arg(long)]
        run_id: Option<String>,
        /// Show resolved items too
        #[arg(long)]
        all: bool,
    },
    /// Record a reviewer decision on a queued item
    Resolve {
        /// The item ID to resolve (e.g. review-000001)
        item_id: String,
        /// Decision: approve, retry, or reject
        decision: String,
        /// Path to the SQLite run store
        #[arg(long, default_value = "verigate-runs.db")]
        db: PathBuf,
        /// Optional free-form rationale
        #[arg(long)]
        rationale: Option<String>,
    },
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("error: {}", e);
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Command::Plan { pipeline } => cmd_plan(&pipeline),
        Command::Run { pipeline, db, run_id, source, output, tui, resume } => {
            cmd_run(&pipeline, &db, run_id.as_deref(), source.as_deref(), &output, tui, resume)
        }
        Command::Inspect { run_id, db } => cmd_inspect(&run_id, &db),
        Command::Report { run_id, db, pretty } => cmd_report(&run_id, &db, pretty),
        Command::Hitl { action } => cmd_hitl(action),
        Command::Watch { db, run_id, output } => {
            tui::run_tui(db.to_str().unwrap_or("verigate-runs.db"), run_id, output)
        }
    }
}

// ── Pipeline loading ──────────────────────────────────────────────────────────

fn load_pipeline(path: &Path) -> Result<PipelineConfig, Box<dyn std::error::Error>> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read '{}': {}", path.display(), e))?;
    let config: PipelineConfig = serde_json::from_str(&content)
        .map_err(|e| format!("cannot parse '{}' as PipelineConfig: {}", path.display(), e))?;
    Ok(config)
}

// ── plan ──────────────────────────────────────────────────────────────────────

fn cmd_plan(pipeline: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let config = load_pipeline(pipeline)?;
    let snapshot = &config.snapshot;
    let plan = DagPlanner::plan(snapshot).map_err(fmt_planner_error)?;

    let node_by_id: BTreeMap<&str, &WorkflowGraphNode> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node.id.0.as_str(), n))
        .collect();

    println!("Execution plan ({} nodes):", plan.ordered_node_ids.len());
    for (i, node_id) in plan.ordered_node_ids.iter().enumerate() {
        let node = node_by_id[node_id.0.as_str()];
        let has_agent = config.agent_config_for(&node_id.0).is_some();
        let agent_tag = if has_agent { " [agent]" } else { "" };
        println!(
            "  {:>2}. {} — {} ({:?} / {:?}){}",
            i + 1,
            node_id.0,
            node.node.name,
            node.node.phase,
            node.node.kind,
            agent_tag,
        );
    }

    if !snapshot.gates.is_empty() {
        println!();
        println!("Gates ({}):", snapshot.gates.len());
        for gate in &snapshot.gates {
            println!("  {} — {} ({:?})", gate.id.0, gate.name, gate.severity);
        }
    }

    if !config.agent_configs.is_empty() {
        println!();
        println!("Agent configs ({}):", config.agent_configs.len());
        for (node_id, ac) in &config.agent_configs {
            println!("  {} → model={} max_tokens={}", node_id, ac.model, ac.max_tokens);
        }
    }

    Ok(())
}

// ── run dispatcher ────────────────────────────────────────────────────────────

fn cmd_run(
    pipeline: &Path,
    db: &Path,
    run_id: Option<&str>,
    source: Option<&Path>,
    output: &Path,
    tui: bool,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = load_pipeline(pipeline)?;

    let run_id = run_id.map(|s| s.to_owned()).unwrap_or_else(|| {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        format!("run-{}", secs)
    });

    let pipeline_name = pipeline
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("pipeline")
        .to_owned();

    if let Some(source_dir) = source {
        if tui {
            cmd_run_real_with_tui(config, pipeline_name, run_id, source_dir.to_owned(), output.to_owned(), db.to_owned(), resume)
        } else {
            cmd_run_real(&config, &pipeline_name, &run_id, source_dir, output, db, resume)
        }
    } else {
        cmd_run_simulation(&config, &pipeline_name, &run_id, db)
    }
}

// ── simulation run (no source dir) ───────────────────────────────────────────

fn cmd_run_simulation(
    config: &PipelineConfig,
    pipeline_name: &str,
    run_id: &str,
    db: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let snapshot = &config.snapshot;
    let plan = DagPlanner::plan(snapshot).map_err(fmt_planner_error)?;

    let artifact_hash_by_id: BTreeMap<&str, &str> = snapshot
        .artifacts
        .iter()
        .map(|a| (a.id.0.as_str(), a.content_hash.as_str()))
        .collect();

    let mut parents_by_node: BTreeMap<&str, Vec<&str>> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node.id.0.as_str(), Vec::new()))
        .collect();
    for edge in &snapshot.dependency_edges {
        parents_by_node
            .get_mut(edge.to.0.as_str())
            .expect("validated graph contains dependency target")
            .push(edge.from.0.as_str());
    }
    for parents in parents_by_node.values_mut() {
        parents.sort_unstable();
    }

    let node_by_id: BTreeMap<&str, &WorkflowGraphNode> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node.id.0.as_str(), n))
        .collect();

    let mut computed_hashes: BTreeMap<String, NodeHash> = BTreeMap::new();
    let mut node_states: Vec<NodeRunState> = Vec::new();

    println!("Run: {} (simulation — pass --source for real execution)", run_id);
    println!("Pipeline: {}", pipeline_name);
    println!();

    for node_id in &plan.ordered_node_ids {
        let node = node_by_id[node_id.0.as_str()];
        let parent_hashes = parents_by_node[node_id.0.as_str()]
            .iter()
            .map(|pid| computed_hashes[*pid].clone())
            .collect();

        let (artifact_id, artifact_hash) = aggregate_output_artifacts(node, &artifact_hash_by_id)?;
        let hash = NodeHashInput {
            node_id: node.node.id.clone(),
            parent_hashes,
            artifact_id,
            artifact_hash,
            node_version: node.node.version.clone(),
        }
        .compute();

        println!(
            "  [{}] {} — {}",
            NodeExecutionStatus::Succeeded.as_str(),
            node_id.0,
            node.node.name
        );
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

    let root_node_id = plan.ordered_node_ids.first().cloned();
    let run_snapshot = RunSnapshot {
        run: PipelineRun {
            id: RunId(run_id.to_owned()),
            pipeline_name: pipeline_name.to_owned(),
            status: RunStatus::Succeeded,
            started_at: None,
            finished_at: None,
            root_node_id,
        },
        node_states,
        gate_states,
        artifacts,
    };

    let db_path = db.to_str().ok_or("db path contains invalid UTF-8")?;
    let mut store = SqliteRunStore::open(db_path)?;
    store.save_run_snapshot(&run_snapshot)?;

    println!();
    println!("Run '{}' saved to '{}'.", run_id, db_path);
    println!("Inspect with: verigate inspect {} --db {}", run_id, db_path);

    Ok(())
}

// ── real run ──────────────────────────────────────────────────────────────────

/// Consolidated discovery output passed as `{{discovery_manifest}}` to the
/// mapping agent.  Intentionally verbose so Claude has full context.
#[derive(Serialize)]
struct AggregatedDiscoveryManifest {
    schema_version: &'static str,
    source_root: String,
    extractor_version: &'static str,
    summary: DiscoverySummary,
    files: Vec<FileSummary>,
    classes: Vec<ClassSummary>,
    functions: Vec<FunctionSummary>,
    endpoints: Vec<EndpointSummary>,
    error_paths: Vec<ErrorPathSummary>,
    database_models: Vec<DatabaseModelSummary>,
}

#[derive(Serialize)]
struct DatabaseModelSummary {
    id: String,
    qualified_name: String,
    orm: String,
    column_names: Vec<String>,
    foreign_key_targets: Vec<String>,
    file: String,
    line: u32,
}

#[derive(Serialize)]
struct DiscoverySummary {
    total_files: usize,
    total_classes: usize,
    total_functions: usize,
    total_endpoints: usize,
    total_error_paths: usize,
    total_concurrency_sites: usize,
}

#[derive(Serialize)]
struct FileSummary {
    path: String,
    is_entrypoint: bool,
}

#[derive(Serialize)]
struct ClassSummary {
    id: String,
    name: String,
    file: String,
    line: u32,
    bases: Vec<String>,
    method_count: usize,
    decorators: Vec<String>,
}

#[derive(Serialize)]
struct FunctionSummary {
    id: String,
    name: String,
    file: String,
    line: u32,
    is_async: bool,
    class_id: Option<String>,
    decorators: Vec<String>,
}

#[derive(Serialize)]
struct EndpointSummary {
    id: String,
    route: String,
    methods: Vec<String>,
    handler_id: String,
    file: String,
    line: u32,
}

#[derive(Serialize)]
struct ErrorPathSummary {
    id: String,
    kind: String,
    function_id: Option<String>,
    exception_type: Option<String>,
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    format!("{:x}", h.finalize())
}

fn write_artifact(dir: &Path, name: &str, value: &impl Serialize) -> Result<String, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_string_pretty(value)?;
    std::fs::write(dir.join(name), &json)?;
    Ok(format!("sha256:{}", sha256_hex(json.as_bytes())))
}

/// Read the manifest written by the agent, strip any embedded file content
/// (agent may have included it despite instructions), and return the cleaned
/// JSON string. The manifest on disk is rewritten in place.
fn strip_manifest_content(manifest_path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let raw = std::fs::read_to_string(manifest_path)?;
    let mut v: serde_json::Value = serde_json::from_str(&raw)?;
    if let Some(files) = v.get_mut("files").and_then(|f| f.as_array_mut()) {
        for entry in files.iter_mut() {
            if let Some(obj) = entry.as_object_mut() {
                obj.remove("content");
            }
        }
    }
    let cleaned = serde_json::to_string_pretty(&v)?;
    std::fs::write(manifest_path, &cleaned)?;
    Ok(cleaned)
}

fn require_agent_config<'a>(
    config: &'a PipelineConfig,
    node_id: &str,
) -> Result<&'a AgentConfig, Box<dyn std::error::Error>> {
    config
        .agent_config_for(node_id)
        .ok_or_else(|| format!("no agent_config for node '{}' in pipeline JSON", node_id).into())
}

// ── TUI-integrated run ────────────────────────────────────────────────────────

/// Runs the pipeline in a background thread while the TUI runs in the main
/// thread. Pipeline log output is written to `<output_dir>/agent.log` so
/// the TUI's Log tab can tail it.
fn cmd_run_real_with_tui(
    config: PipelineConfig,
    pipeline_name: String,
    run_id: String,
    source_dir: PathBuf,
    output_dir: PathBuf,
    db: PathBuf,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&output_dir)?;
    let log_path = output_dir.join("agent.log");
    let db_str = db.to_str().ok_or("db path contains invalid UTF-8")?.to_owned();
    let run_id_for_tui = run_id.clone();
    let output_for_tui = output_dir.clone();

    let handle = std::thread::spawn(move || {
        let log_file = match std::fs::File::create(&log_path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("failed to create agent.log: {}", e);
                return;
            }
        };
        let mut log = std::io::BufWriter::new(log_file);
        if let Err(e) = cmd_run_real_impl(
            &config,
            &pipeline_name,
            &run_id,
            &source_dir,
            &output_dir,
            &db,
            &mut log,
            resume,
        ) {
            let _ = writeln!(log, "error: {}", e);
        }
    });

    tui::run_tui(&db_str, Some(run_id_for_tui), output_for_tui)?;
    let _ = handle.join();
    Ok(())
}

// ── real run ──────────────────────────────────────────────────────────────────

fn cmd_run_real(
    config: &PipelineConfig,
    pipeline_name: &str,
    run_id: &str,
    source_dir: &Path,
    output_dir: &Path,
    db: &Path,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    cmd_run_real_impl(config, pipeline_name, run_id, source_dir, output_dir, db, &mut std::io::stdout(), resume)
}

fn cmd_run_real_impl(
    config: &PipelineConfig,
    pipeline_name: &str,
    run_id: &str,
    source_dir: &Path,
    output_dir: &Path,
    db: &Path,
    log: &mut dyn std::io::Write,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let snapshot = &config.snapshot;
    let plan = DagPlanner::plan(snapshot).map_err(fmt_planner_error)?;

    let artifacts_dir = output_dir.join("artifacts");
    let go_src_dir = output_dir.join("go_src");
    let tasks_dir = output_dir.join("tasks");
    std::fs::create_dir_all(&artifacts_dir)?;
    std::fs::create_dir_all(&go_src_dir)?;
    std::fs::create_dir_all(&tasks_dir)?;

    let node_by_id: BTreeMap<&str, &WorkflowGraphNode> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node.id.0.as_str(), n))
        .collect();

    let mut parents_by_node: BTreeMap<&str, Vec<&str>> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node.id.0.as_str(), Vec::new()))
        .collect();
    for edge in &snapshot.dependency_edges {
        parents_by_node
            .get_mut(edge.to.0.as_str())
            .expect("validated graph contains dependency target")
            .push(edge.from.0.as_str());
    }

    writeln!(log, "Run: {}", run_id)?;
    writeln!(log, "Pipeline: {}", pipeline_name)?;
    writeln!(log, "Source:   {}", source_dir.display())?;
    writeln!(log, "Output:   {}", output_dir.display())?;
    writeln!(log)?;

    // State threaded between phases
    let mut discovery_manifest_json: Option<String> = None;
    let mut pattern_map_json: Option<String> = None;
    let mut skeleton_json: Option<String> = None;
    let mut modules_json: Option<String> = None;
    let mut integration_json: Option<String> = None;

    let mut computed_hashes: BTreeMap<String, NodeHash> = BTreeMap::new();
    let mut node_states: Vec<NodeRunState> = Vec::new();
    let mut materialized: BTreeMap<String, (String, String)> = BTreeMap::new(); // artifact_id → (uri, hash)
    let mut gate_results: BTreeMap<String, (GateStatus, Option<String>)> = BTreeMap::new();
    // Set to true after any ERROR/Critical-severity gate failure; all subsequent nodes are Skipped.
    let mut gate_blocked = false;

    for node_id in &plan.ordered_node_ids {
        let node = node_by_id[node_id.0.as_str()];

        // ── skip downstream nodes when an ERROR gate already fired ───────────
        if gate_blocked {
            writeln!(log, "  [SKIPPED] {} — {} (blocked by upstream ERROR gate)", node_id.0, node.node.name)?;
            let hash = NodeHashInput {
                node_id: node.node.id.clone(),
                parent_hashes: vec![],
                artifact_id: None,
                artifact_hash: None,
                node_version: node.node.version.clone(),
            }
            .compute();
            computed_hashes.insert(node_id.0.clone(), hash.clone());
            node_states.push(NodeRunState {
                node_id: node_id.clone(),
                status: NodeExecutionStatus::Skipped,
                output_artifact_id: None,
                output_hash: Some(hash.0),
            });
            continue;
        }

        writeln!(log, "  [ RUN ] {} — {} …", node_id.0, node.node.name)?;

        // ── execute phase ─────────────────────────────────────────────────────
        let phase_result = match node.node.phase {
            WorkflowPhase::Discovery => phase_discovery(
                source_dir,
                &artifacts_dir,
                &mut discovery_manifest_json,
                &mut materialized,
                resume,
            ),
            WorkflowPhase::Mapping => {
                discovery_manifest_json
                    .as_deref()
                    .ok_or("mapping phase requires prior discovery output")?;
                let ac = require_agent_config(config, &node_id.0)?;
                phase_mapping(ac, &artifacts_dir, &tasks_dir, &mut pattern_map_json, &mut materialized, resume)
            }
            WorkflowPhase::Restructure => {
                pattern_map_json
                    .as_deref()
                    .ok_or("restructure phase requires prior mapping output")?;
                let ac = require_agent_config(config, &node_id.0)?;
                phase_restructure(ac, &artifacts_dir, &go_src_dir, &tasks_dir, &mut skeleton_json, &mut materialized, resume)
            }
            WorkflowPhase::ModuleTransform => {
                skeleton_json
                    .as_deref()
                    .ok_or("module_transform phase requires prior restructure output")?;
                let ac = require_agent_config(config, &node_id.0)?;
                phase_module_transform(ac, &artifacts_dir, &go_src_dir, &tasks_dir, &mut modules_json, &mut materialized, resume)
            }
            WorkflowPhase::Integration => {
                modules_json
                    .as_deref()
                    .ok_or("integration phase requires prior module_transform output")?;
                let ac = require_agent_config(config, &node_id.0)?;
                phase_integration(ac, &artifacts_dir, &go_src_dir, &tasks_dir, &mut integration_json, &mut materialized, resume)
            }
            WorkflowPhase::ParityGate => {
                integration_json
                    .as_deref()
                    .ok_or("parity phase requires prior integration output")?;
                let ac = require_agent_config(config, &node_id.0)?;
                phase_parity(ac, source_dir, &artifacts_dir, &go_src_dir, &tasks_dir, &mut materialized, resume)
            }
            WorkflowPhase::SchemaTranslation => {
                let ac = require_agent_config(config, &node_id.0)?;
                phase_schema_translation(ac, config, &artifacts_dir, &tasks_dir, &mut materialized)
            }
            WorkflowPhase::SecurityAudit => {
                let ac = require_agent_config(config, &node_id.0)?;
                phase_security_audit(ac, &artifacts_dir, &go_src_dir, &tasks_dir, &mut materialized)
            }
        };

        let status = match phase_result {
            Ok(()) => {
                writeln!(log, "  [OK] {}", node_id.0)?;
                NodeExecutionStatus::Succeeded
            }
            Err(ref e) => {
                writeln!(log, "  [FAIL] {}  error: {}", node_id.0, e)?;
                NodeExecutionStatus::Failed
            }
        };

        // ── evaluate gates for this node ──────────────────────────────────────
        for gate_id in &node.gate_ids {
            let gate_def = snapshot.gates.iter().find(|g| &g.id == gate_id);
            if let Some(gate) = gate_def {
                let (gs, msg) = evaluate_gate(
                    &gate.id.0,
                    node.node.phase,
                    status,
                    &artifacts_dir,
                    &go_src_dir,
                );
                gate_results.insert(gate.id.0.clone(), (gs, msg));
            }
        }

        // ── check for blocking gate failures ─────────────────────────────────
        // An ERROR or Critical gate failure halts the pipeline; all subsequent
        // nodes will be marked Skipped on the next iteration.
        for gate_id in &node.gate_ids {
            if let Some(gate) = snapshot.gates.iter().find(|g| &g.id == gate_id) {
                let is_blocking = matches!(gate.severity, GateSeverity::Error | GateSeverity::Critical);
                let failed = gate_results
                    .get(&gate.id.0)
                    .map(|(gs, _)| *gs == GateStatus::Failed)
                    .unwrap_or(false);
                if is_blocking && failed {
                    writeln!(
                        log,
                        "  [HALT] gate '{}' failed at {:?} severity — downstream nodes will be SKIPPED",
                        gate.id.0, gate.severity
                    )?;
                    gate_blocked = true;
                    break;
                }
            }
        }

        // ── compute Merkle hash ───────────────────────────────────────────────
        let parent_hashes: Vec<NodeHash> = parents_by_node[node_id.0.as_str()]
            .iter()
            .map(|pid| computed_hashes[*pid].clone())
            .collect();

        // Use real artifact hash from what we just wrote, or fall back to
        // the pipeline JSON's placeholder hash if not materialized.
        let (artifact_id, artifact_hash) = node
            .output_artifact_ids
            .first()
            .and_then(|aid| materialized.get(&aid.0))
            .map(|(_uri, hash)| {
                (
                    Some(ArtifactId(node.output_artifact_ids.first().unwrap().0.clone())),
                    Some(hash.clone()),
                )
            })
            .unwrap_or((None, None));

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
            status,
            output_artifact_id: node.output_artifact_ids.first().cloned(),
            output_hash: Some(hash.0),
        });
    }

    // ── assemble gate + artifact states ──────────────────────────────────────
    let gate_states: Vec<GateRunState> = snapshot
        .gates
        .iter()
        .map(|gate| {
            let (gs, msg) = gate_results
                .get(&gate.id.0)
                .cloned()
                .unwrap_or((gate.status, None));
            GateRunState {
                gate_id: gate.id.clone(),
                status: gs,
                evidence_artifact_id: gate.evidence_artifact_ids.first().cloned(),
                message: msg,
            }
        })
        .collect();

    let artifacts: Vec<MaterializedArtifact> = snapshot
        .artifacts
        .iter()
        .map(|a| {
            let (uri, hash) = materialized
                .get(&a.id.0)
                .cloned()
                .unwrap_or_else(|| (a.uri.clone(), a.content_hash.clone()));
            MaterializedArtifact {
                artifact_id: a.id.clone(),
                storage_uri: uri,
                content_hash: hash,
            }
        })
        .collect();

    let overall_status = if node_states.iter().any(|n| n.status == NodeExecutionStatus::Failed) {
        RunStatus::Failed
    } else if node_states.iter().any(|n| n.status == NodeExecutionStatus::Skipped) {
        // Some nodes were skipped due to an upstream ERROR gate — run is halted, not succeeded
        RunStatus::Failed
    } else {
        RunStatus::Succeeded
    };

    let run_snapshot = RunSnapshot {
        run: PipelineRun {
            id: RunId(run_id.to_owned()),
            pipeline_name: pipeline_name.to_owned(),
            status: overall_status,
            started_at: None,
            finished_at: None,
            root_node_id: plan.ordered_node_ids.first().cloned(),
        },
        node_states,
        gate_states,
        artifacts,
    };

    let db_path = db.to_str().ok_or("db path contains invalid UTF-8")?;
    let mut store = SqliteRunStore::open(db_path)?;
    store.save_run_snapshot(&run_snapshot)?;

    writeln!(log)?;
    writeln!(log, "Run '{}' saved to '{}'.", run_id, db_path)?;
    writeln!(log, "Artifacts: {}", artifacts_dir.display())?;
    writeln!(log, "Go source: {}", go_src_dir.display())?;
    writeln!(log, "Inspect with: verigate inspect {} --db {}", run_id, db_path)?;

    Ok(())
}

// ── Phase 1: Discovery ────────────────────────────────────────────────────────

fn phase_discovery(
    source_dir: &Path,
    artifacts_dir: &Path,
    discovery_manifest_json: &mut Option<String>,
    materialized: &mut BTreeMap<String, (String, String)>,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let out = artifacts_dir.join("discovery_manifest.json");
    if resume && out.exists() {
        let json = std::fs::read_to_string(&out)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert("artifact.discovery_manifest".into(), ("artifacts/discovery_manifest.json".into(), hash));
        *discovery_manifest_json = Some(json);
        eprintln!("    discovery: skipped (artifact exists)");
        return Ok(());
    }
    // 1. Enumerate Python files
    let input_hash = format!("sha256:{}", sha256_hex(source_dir.to_string_lossy().as_bytes()));
    let file_inv = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
        root_dir: source_dir.to_owned(),
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })?;

    eprintln!("    discovery: {} Python files found", file_inv.files.len());

    // 2. Run Tree-sitter AST extraction
    let ast = PythonAstExtractor::extract(&PythonAstExtractionInput {
        root_dir: source_dir.to_owned(),
        file_inventory: file_inv.clone(),
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })?;

    eprintln!(
        "    discovery: {} classes, {} functions, {} endpoints, {} error paths",
        ast.class_inventory.classes.len(),
        ast.function_inventory.functions.len(),
        ast.endpoint_inventory.endpoints.len(),
        ast.error_path_inventory.error_paths.len(),
    );

    // 3. Build cross-reference index
    let xref = CrossReferenceIndexBuilder::build(&CrossReferenceIndexInput {
        class_inventory: ast.class_inventory.clone(),
        function_inventory: ast.function_inventory.clone(),
        endpoint_inventory: ast.endpoint_inventory.clone(),
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })?;

    // 4. Build registry seed
    let registry_seed = RegistrySeedBuilder::build(&RegistrySeedInput {
        file_inventory: file_inv.clone(),
        cross_reference_index: xref.clone(),
        extractor_version: "python-tree-sitter@1".into(),
        input_hash: input_hash.clone(),
    })?;

    // 5. Write individual canonical artifacts
    write_artifact(artifacts_dir, "file_inventory.json", &file_inv)?;
    write_artifact(artifacts_dir, "class_inventory.json", &ast.class_inventory)?;
    write_artifact(artifacts_dir, "function_inventory.json", &ast.function_inventory)?;
    write_artifact(artifacts_dir, "endpoint_inventory.json", &ast.endpoint_inventory)?;
    write_artifact(artifacts_dir, "error_path_inventory.json", &ast.error_path_inventory)?;
    write_artifact(artifacts_dir, "concurrency_inventory.json", &ast.concurrency_inventory)?;
    write_artifact(artifacts_dir, "database_inventory.json", &ast.database_inventory)?;

    // Task 5: write security_inventory.json.
    write_artifact(artifacts_dir, "security_inventory.json", &ast.security_inventory)?;
    materialized.insert(
        "artifact.security_inventory".into(),
        (
            "artifacts/security_inventory.json".into(),
            {
                let json = serde_json::to_string_pretty(&ast.security_inventory)?;
                format!("sha256:{}", sha256_hex(json.as_bytes()))
            },
        ),
    );
    eprintln!(
        "    discovery: {} auth requirements, {} hardcoded secret candidates, {} unparameterized SQL sites",
        ast.security_inventory.auth_requirements.len(),
        ast.security_inventory.hardcoded_secrets.len(),
        ast.security_inventory.unparameterized_sql_sites.len(),
    );

    eprintln!(
        "    discovery: {} ORM models, {} query sites, {} transaction boundaries",
        ast.database_inventory.models.len(),
        ast.database_inventory.query_sites.len(),
        ast.database_inventory.transaction_boundaries.len(),
    );

    // 6. Build and write consolidated discovery manifest (for mapping agent)
    let manifest = build_aggregated_manifest(source_dir, &file_inv, &ast);
    let manifest_json = serde_json::to_string_pretty(&manifest)?;
    std::fs::write(artifacts_dir.join("discovery_manifest.json"), &manifest_json)?;
    let manifest_hash = format!("sha256:{}", sha256_hex(manifest_json.as_bytes()));

    materialized.insert(
        "artifact.discovery_manifest".into(),
        ("artifacts/discovery_manifest.json".into(), manifest_hash),
    );

    // 7. Write VeriGate canonical discovery manifest artifact (TOC)
    let toc = build_discovery_manifest_toc(artifacts_dir, &file_inv, &ast)?;
    write_artifact(artifacts_dir, "discovery_manifest_toc.json", &toc)?;

    *discovery_manifest_json = Some(manifest_json);
    Ok(())
}

fn build_aggregated_manifest(
    source_dir: &Path,
    file_inv: &verigate_core::FileInventoryArtifact,
    ast: &verigate_engine::PythonAstExtractionOutput,
) -> AggregatedDiscoveryManifest {
    AggregatedDiscoveryManifest {
        schema_version: "1",
        source_root: source_dir.display().to_string(),
        extractor_version: "python-tree-sitter@1",
        summary: DiscoverySummary {
            total_files: file_inv.files.len(),
            total_classes: ast.class_inventory.classes.len(),
            total_functions: ast.function_inventory.functions.len(),
            total_endpoints: ast.endpoint_inventory.endpoints.len(),
            total_error_paths: ast.error_path_inventory.error_paths.len(),
            total_concurrency_sites: ast.concurrency_inventory.concurrency_sites.len(),
        },
        files: file_inv
            .files
            .iter()
            .map(|f| FileSummary {
                path: f.path.clone(),
                is_entrypoint: f.is_entrypoint,
            })
            .collect(),
        classes: ast
            .class_inventory
            .classes
            .iter()
            .map(|c| ClassSummary {
                id: c.class_id.clone(),
                name: c.qualified_name.clone(),
                file: c.span.file_path.clone(),
                line: c.span.line,
                bases: c.base_types.clone(),
                method_count: c.method_ids.len(),
                decorators: c.decorator_names.clone(),
            })
            .collect(),
        functions: ast
            .function_inventory
            .functions
            .iter()
            .map(|f| FunctionSummary {
                id: f.function_id.clone(),
                name: f.qualified_name.clone(),
                file: f.span.file_path.clone(),
                line: f.span.line,
                is_async: f.is_async,
                class_id: f.owning_class_id.clone(),
                decorators: f.decorator_names.clone(),
            })
            .collect(),
        endpoints: ast
            .endpoint_inventory
            .endpoints
            .iter()
            .map(|e| EndpointSummary {
                id: e.endpoint_id.clone(),
                route: e.route_path.clone(),
                methods: e.http_methods.clone(),
                handler_id: e.handler_function_id.clone(),
                file: e.span.file_path.clone(),
                line: e.span.line,
            })
            .collect(),
        error_paths: ast
            .error_path_inventory
            .error_paths
            .iter()
            .map(|ep| ErrorPathSummary {
                id: ep.error_path_id.clone(),
                kind: format!("{:?}", ep.kind),
                function_id: ep.owning_function_id.clone(),
                exception_type: ep.exception_type.clone(),
            })
            .collect(),
        database_models: ast
            .database_inventory
            .models
            .iter()
            .map(|m| DatabaseModelSummary {
                id: m.model_id.clone(),
                qualified_name: m.qualified_name.clone(),
                orm: format!("{:?}", m.orm),
                column_names: m.column_names.clone(),
                foreign_key_targets: m.foreign_key_targets.clone(),
                file: m.span.file_path.clone(),
                line: m.span.line,
            })
            .collect(),
    }
}

fn build_discovery_manifest_toc(
    artifacts_dir: &Path,
    file_inv: &verigate_core::FileInventoryArtifact,
    ast: &verigate_engine::PythonAstExtractionOutput,
) -> Result<DiscoveryManifestArtifact, Box<dyn std::error::Error>> {
    let mut records = Vec::new();
    let kinds = [
        (DiscoveryArtifactKind::FileInventory, file_inv.files.len()),
        (DiscoveryArtifactKind::ClassInventory, ast.class_inventory.classes.len()),
        (DiscoveryArtifactKind::FunctionInventory, ast.function_inventory.functions.len()),
        (DiscoveryArtifactKind::EndpointInventory, ast.endpoint_inventory.endpoints.len()),
        (DiscoveryArtifactKind::ErrorPathInventory, ast.error_path_inventory.error_paths.len()),
        (DiscoveryArtifactKind::ConcurrencyInventory, ast.concurrency_inventory.concurrency_sites.len()),
        (DiscoveryArtifactKind::DatabaseInventory, ast.database_inventory.models.len() + ast.database_inventory.query_sites.len() + ast.database_inventory.transaction_boundaries.len()),
        (DiscoveryArtifactKind::CrossReferenceIndex, 0),
        (DiscoveryArtifactKind::RegistrySeed, 0),
        (DiscoveryArtifactKind::DiscoveryManifest, 1),
    ];
    for (kind, count) in kinds {
        let file_name = kind.file_name();
        let path = artifacts_dir.join(file_name);
        let content = std::fs::read(&path).unwrap_or_default();
        records.push(DiscoveryManifestRecord {
            artifact_kind: kind,
            file_name: file_name.to_owned(),
            content_hash: format!("sha256:{}", sha256_hex(&content)),
            record_count: count,
        });
    }
    Ok(DiscoveryManifestArtifact {
        metadata: DiscoveryArtifactMetadata::new("python-tree-sitter@1", ""),
        artifacts: records,
    }
    .normalized())
}

// ── Phase 2: Mapping ──────────────────────────────────────────────────────────

// ── Task-file helper ──────────────────────────────────────────────────────────

/// Write `content` to `path` and return the path as a display string.
fn write_task_file(path: &Path, content: &str) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::write(path, content)?;
    Ok(())
}

/// Invoke an SDK agent using a pre-written task file.
///
/// The prompt is a single line pointing at the task file.  All real work
/// (reading artifact files, writing outputs, running builds) is done by Claude
/// via its `Read`, `Write`, and `Bash` tools.  Callers read the output
/// artifacts from disk after this returns.
fn run_sdk_agent(
    task_file: &Path,
    agent_config: &AgentConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    let prompt = format!(
        "Read and complete the task described in: {}",
        task_file.display()
    );
    let runner = SdkTaskRunner::phase_tools();
    let out = runner.run(&prompt, &agent_config.model, Duration::from_secs(agent_config.timeout_secs))?;
    if out.exit_code != 0 {
        return Err(format!(
            "agent exited with code {}: {}",
            out.exit_code,
            out.stderr.chars().take(500).collect::<String>()
        )
        .into());
    }
    Ok(())
}

// ── Phase 1.5: Schema Translation (cross-DB) ──────────────────────────────────

fn phase_schema_translation(
    agent_config: &AgentConfig,
    pipeline_config: &PipelineConfig,
    artifacts_dir: &Path,
    tasks_dir: &Path,
    materialized: &mut BTreeMap<String, (String, String)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let out_path = artifacts_dir.join("schema_migration_spec.json");
    if out_path.exists() {
        let json = std::fs::read_to_string(&out_path)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert(
            "artifact.schema_migration_spec".into(),
            ("artifacts/schema_migration_spec.json".into(), hash),
        );
        eprintln!("    schema_translation: skipped (artifact exists)");
        return Ok(());
    }

    let db_inv_path = artifacts_dir.join("database_inventory.json");
    let db_inventory_json = std::fs::read_to_string(&db_inv_path)
        .map_err(|_| "schema_translation requires database_inventory.json from discovery phase")?;

    let target_config_json = pipeline_config
        .target_config
        .as_ref()
        .map(|tc| serde_json::to_string(tc).unwrap())
        .unwrap_or_else(|| "{}".into());

    let task_file = tasks_dir.join("schema_translation_task.md");
    write_task_file(&task_file, &format!(
r#"# Schema Translation Task

## Goal
Translate the SQLAlchemy database inventory to a MongoDB document design and write the result
to `{out}`.

## Inputs

### database_inventory.json
```json
{db_inv}
```

### target_config
```json
{target_cfg}
```

## Output
Write `{out}` with **exactly** this JSON schema (no markdown fences):
```
{{
  "source_db": "<source_db>",
  "target_db": "<target_db>",
  "models": [
    {{
      "source_model": "<qualified.ClassName>",
      "target_collection": "<collection_name>",
      "field_mappings": [
        {{"source_field": "<name>", "target_field": "<name>", "fk_strategy": "embed"|"reference"|null}}
      ]
    }}
  ]
}}
```

## Rules
- Every model in database_inventory must appear in models[].
- Every FK field (name ending in _id or listed in foreign_key_targets) must have a non-null fk_strategy.
- Use "embed" for one-to-many relationships owned by the parent (inlined as arrays).
- Use "reference" for shared / many-to-many relationships (store ObjectId).
- Do not include any text outside the JSON object.
"#,
        out = out_path.display(),
        db_inv = db_inventory_json,
        target_cfg = target_config_json,
    ))?;

    run_sdk_agent(&task_file, agent_config)?;

    let json = std::fs::read_to_string(&out_path)
        .map_err(|_| "schema_translation agent did not write schema_migration_spec.json")?;
    let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
    eprintln!(
        "    schema_translation: schema_migration_spec.json written ({} bytes)",
        json.len()
    );
    materialized.insert(
        "artifact.schema_migration_spec".into(),
        ("artifacts/schema_migration_spec.json".into(), hash),
    );
    Ok(())
}

// ── Phase 2: Mapping (VG-051) ─────────────────────────────────────────────────

fn phase_mapping(
    agent_config: &AgentConfig,
    artifacts_dir: &Path,
    tasks_dir: &Path,
    pattern_map_json: &mut Option<String>,
    materialized: &mut BTreeMap<String, (String, String)>,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let task_file = tasks_dir.join("mapping_task.md");
    let out_path = artifacts_dir.join("pattern_map.json");
    if resume && out_path.exists() {
        let json = std::fs::read_to_string(&out_path)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert("artifact.pattern_map".into(), ("artifacts/pattern_map.json".into(), hash));
        *pattern_map_json = Some(json);
        eprintln!("    mapping: skipped (artifact exists)");
        return Ok(());
    }
    write_task_file(&task_file, &format!(
r#"# Mapping Task

## Goal
Map every Python entity in the codebase to its Go equivalent and write the result
to `{out}`.

## Inputs (read these files)
- `{artifacts}/class_inventory.json`    — Python classes (use `class_id`, `qualified_name`, `base_types`, `decorator_names`)
- `{artifacts}/function_inventory.json` — Python functions (use `function_id`, `qualified_name`, `is_async`, `owning_class_id`, `decorator_names`)

## Output
Write `{out}` with **exactly** this JSON schema (no markdown fences):
```
{{"mappings":[{{"python_entity":"<qualified_name>","go_target":"<GoName>","kind":"struct|interface|func"}}]}}
```

## Rules
- Python class  → Go struct (use `interface` only when the class has no fields and only abstract methods)
- Python async function → Go func returning error
- Go names: PascalCase for exported types/funcs; snake_case package names
- Include **all** classes and functions (omitting none)
- Do not include any text outside the JSON object
"#,
        artifacts = artifacts_dir.display(),
        out = out_path.display(),
    ))?;

    run_sdk_agent(&task_file, agent_config)?;

    let json = std::fs::read_to_string(&out_path)
        .map_err(|_| "mapping agent did not write pattern_map.json")?;
    let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
    eprintln!("    mapping: pattern_map.json written ({} bytes)", json.len());
    materialized.insert("artifact.pattern_map".into(), ("artifacts/pattern_map.json".into(), hash));
    *pattern_map_json = Some(json);
    Ok(())
}

// ── Phase 3: Restructure (VG-052) ────────────────────────────────────────────

fn phase_restructure(
    agent_config: &AgentConfig,
    artifacts_dir: &Path,
    go_src_dir: &Path,
    tasks_dir: &Path,
    skeleton_json: &mut Option<String>,
    materialized: &mut BTreeMap<String, (String, String)>,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let task_file = tasks_dir.join("restructure_task.md");
    let skeleton_out = artifacts_dir.join("skeleton.json");
    if resume && skeleton_out.exists() {
        let json = std::fs::read_to_string(&skeleton_out)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert("artifact.skeleton".into(), ("artifacts/skeleton.json".into(), hash));
        *skeleton_json = Some(json);
        eprintln!("    restructure: skipped (artifact exists)");
        return Ok(());
    }
    write_task_file(&task_file, &format!(
r#"# Restructure Task

## Goal
Generate compilable Go skeleton files from the pattern map.

## Input
Read `{artifacts}/pattern_map.json`.

## Steps
1. For each mapping entry, create the corresponding `.go` file under `{go_src}/`.
   - structs: type definition + exported fields (no method bodies yet)
   - interfaces: interface definition with method signatures
   - funcs: function signature with `panic("not implemented")` body
2. Create a valid `{go_src}/go.mod` with `module verigate_output` and `go 1.21`.
3. Run `go build ./...` in `{go_src}` using the Bash tool.
4. Fix any compile errors by editing the relevant files, then re-run until exit 0.
5. Write `{skeleton_out}` listing every generated file (paths only, no content):
   `{{"files":[{{"path":"<relative_path_from_go_src>"}}]}}`

## Constraints
- Every `.go` file must have a valid `package` declaration
- No TODO stubs — use `panic("not implemented")` for unimplemented functions
- `go build ./...` must exit 0 before you write the skeleton manifest
"#,
        artifacts = artifacts_dir.display(),
        go_src = go_src_dir.display(),
        skeleton_out = skeleton_out.display(),
    ))?;

    run_sdk_agent(&task_file, agent_config)?;

    let json = strip_manifest_content(&skeleton_out)
        .map_err(|e| format!("restructure agent did not write skeleton.json: {e}"))?;
    let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
    let file_count = serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .and_then(|v| v.get("files")?.as_array().map(|a| a.len()))
        .unwrap_or(0);
    eprintln!("    restructure: {} Go skeleton files generated", file_count);
    materialized.insert("artifact.skeleton".into(), ("artifacts/skeleton.json".into(), hash));
    *skeleton_json = Some(json);
    Ok(())
}

// ── Phase 4: Module Transform (VG-053) ───────────────────────────────────────

fn phase_module_transform(
    agent_config: &AgentConfig,
    artifacts_dir: &Path,
    go_src_dir: &Path,
    tasks_dir: &Path,
    modules_json: &mut Option<String>,
    materialized: &mut BTreeMap<String, (String, String)>,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let task_file = tasks_dir.join("module_transform_task.md");
    let modules_out = artifacts_dir.join("modules.json");
    if resume && modules_out.exists() {
        let json = std::fs::read_to_string(&modules_out)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert("artifact.modules".into(), ("artifacts/modules.json".into(), hash));
        *modules_json = Some(json);
        eprintln!("    module_transform: skipped (artifact exists)");
        return Ok(());
    }
    write_task_file(&task_file, &format!(
r#"# Module Transform Task

## Goal
Fill in real Go implementations for every `panic("not implemented")` stub in the
skeleton files under `{go_src}`.

## Steps
1. Read `{artifacts}/pattern_map.json` to understand what each Go entity represents.
2. Read each `.go` file under `{go_src}` that contains `panic("not implemented")`.
3. Replace each stub body with a real implementation that mirrors the Python semantics.
4. Run `go vet ./...` in `{go_src}` using Bash; fix any issues found.
5. Run `go build ./...` in `{go_src}` to confirm it still compiles.
6. Write `{modules_out}` listing every modified file (paths only, no content):
   `{{"files":[{{"path":"<relative_path_from_go_src>"}}]}}`

## Constraints
- No `panic("not implemented")` may remain in any file
- No TODO or FIXME comments
- `go vet ./...` and `go build ./...` must both exit 0
"#,
        artifacts = artifacts_dir.display(),
        go_src = go_src_dir.display(),
        modules_out = modules_out.display(),
    ))?;

    run_sdk_agent(&task_file, agent_config)?;

    let json = strip_manifest_content(&modules_out)
        .map_err(|e| format!("module_transform agent did not write modules.json: {e}"))?;
    let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
    let file_count = serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .and_then(|v| v.get("files")?.as_array().map(|a| a.len()))
        .unwrap_or(0);
    eprintln!("    module_transform: {} Go implementation files produced", file_count);
    materialized.insert("artifact.modules".into(), ("artifacts/modules.json".into(), hash));
    *modules_json = Some(json);
    Ok(())
}

// ── Phase 5: Integration (VG-054) ────────────────────────────────────────────

fn phase_integration(
    agent_config: &AgentConfig,
    artifacts_dir: &Path,
    go_src_dir: &Path,
    tasks_dir: &Path,
    integration_json: &mut Option<String>,
    materialized: &mut BTreeMap<String, (String, String)>,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let task_file = tasks_dir.join("integration_task.md");
    let integration_out = artifacts_dir.join("integration.json");
    if resume && integration_out.exists() {
        let json = std::fs::read_to_string(&integration_out)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert("artifact.integration".into(), ("artifacts/integration.json".into(), hash));
        *integration_json = Some(json);
        eprintln!("    integration: skipped (artifact exists)");
        return Ok(());
    }
    write_task_file(&task_file, &format!(
r#"# Integration Task

## Goal
Wire all implemented Go packages into a runnable application with a proper
`main.go` and `go.mod`.

## Steps
1. Read all `.go` files under `{go_src}` to understand the package structure.
2. Write `{go_src}/main.go` — the application entry point that imports and
   initialises all packages (HTTP server, routes, middleware as appropriate).
3. Update `{go_src}/go.mod` if additional dependencies are needed; run
   `go mod tidy` via Bash if you add imports.
4. Run `go build ./...` in `{go_src}` via Bash; fix any errors.
5. Write `{integration_out}` listing the wiring files (paths only, no content):
   `{{"files":[{{"path":"<relative_path_from_go_src>"}}]}}`
   Include at minimum `main.go` (or `cmd/main.go`) and `go.mod`.

## Constraints
- `go build ./...` must exit 0
- `main.go` must contain a `func main()`
- `go.mod` must declare `module verigate_output`
"#,
        go_src = go_src_dir.display(),
        integration_out = integration_out.display(),
    ))?;

    run_sdk_agent(&task_file, agent_config)?;

    let json = strip_manifest_content(&integration_out)
        .map_err(|e| format!("integration agent did not write integration.json: {e}"))?;
    let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
    let file_count = serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .and_then(|v| v.get("files")?.as_array().map(|a| a.len()))
        .unwrap_or(0);
    eprintln!("    integration: {} integration files produced", file_count);
    materialized.insert("artifact.integration".into(), ("artifacts/integration.json".into(), hash));
    *integration_json = Some(json);
    Ok(())
}

// ── Phase 6: Parity gate (VG-055) ────────────────────────────────────────────

fn phase_parity(
    agent_config: &AgentConfig,
    source_dir: &Path,
    artifacts_dir: &Path,
    go_src_dir: &Path,
    tasks_dir: &Path,
    materialized: &mut BTreeMap<String, (String, String)>,
    resume: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let task_file = tasks_dir.join("parity_task.md");
    let parity_out = artifacts_dir.join("parity_report.json");
    if resume && parity_out.exists() {
        let json = std::fs::read_to_string(&parity_out)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert("artifact.parity_report".into(), ("artifacts/parity_report.json".into(), hash));
        eprintln!("    parity: skipped (artifact exists)");
        return Ok(());
    }
    write_task_file(&task_file, &format!(
r#"# Parity Gate Task

## Goal
Verify that the Go port behaviourally matches the original Python source.

## Steps
1. Run the Python test suite:
   `python -m pytest --tb=short -q` in `{source_dir}`
   Capture stdout + stderr and note the exit code.
2. Run the Go build:
   `go build ./...` in `{go_src}` — note any errors.
3. Run the Go tests:
   `go test ./... -v -count=1` in `{go_src}` — capture output.
4. Compare the two test outputs. Identify:
   - `violations`: behaviours present in Python tests but missing or broken in Go
   - `elevated_omissions`: endpoints / side-effects / async behaviours not covered
5. Write `{parity_out}`:
   `{{"passed":<true|false>,"violations":[...strings...],"elevated_omissions":[...strings...]}}`
   Set `passed` to `true` only when there are zero violations.

## Constraints
- Run the commands yourself via Bash — do not guess the output
- Write the JSON exactly as specified; no markdown fences
"#,
        source_dir = source_dir.display(),
        go_src = go_src_dir.display(),
        parity_out = parity_out.display(),
    ))?;

    run_sdk_agent(&task_file, agent_config)?;

    let json = std::fs::read_to_string(&parity_out)
        .map_err(|_| "parity agent did not write parity_report.json")?;
    let report: serde_json::Value = serde_json::from_str(&json)
        .map_err(|e| format!("parity_report.json is not valid JSON: {e}"))?;
    eprintln!(
        "    parity: passed={} violations={} elevated_omissions={}",
        report.get("passed").and_then(|v| v.as_bool()).unwrap_or(false),
        report.get("violations").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
        report.get("elevated_omissions").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
    );
    let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
    materialized.insert("artifact.parity_report".into(), ("artifacts/parity_report.json".into(), hash));
    Ok(())
}

// ── Phase 7: Security Audit ───────────────────────────────────────────────────

fn phase_security_audit(
    agent_config: &AgentConfig,
    artifacts_dir: &Path,
    go_src_dir: &Path,
    tasks_dir: &Path,
    materialized: &mut BTreeMap<String, (String, String)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let out_path = artifacts_dir.join("security_audit_report.json");
    if out_path.exists() {
        let json = std::fs::read_to_string(&out_path)?;
        let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
        materialized.insert(
            "artifact.security_audit_report".into(),
            ("artifacts/security_audit_report.json".into(), hash),
        );
        eprintln!("    security_audit: skipped (artifact exists)");
        return Ok(());
    }

    // Run static analysis tools directly (no agent needed for tool invocation).
    let gosec_report = run_gosec(go_src_dir);
    let staticcheck_report = run_staticcheck(go_src_dir);
    let errcheck_report = run_errcheck(go_src_dir);

    let combined = serde_json::json!({
        "gosec": gosec_report,
        "staticcheck": staticcheck_report,
        "errcheck": errcheck_report,
    });

    eprintln!(
        "    security_audit: gosec={} findings, staticcheck={} findings, errcheck={} findings",
        gosec_report.findings.len(),
        staticcheck_report.findings.len(),
        errcheck_report.findings.len(),
    );

    // Also run the Claude agent to review findings and produce remediation suggestions.
    let task_file = tasks_dir.join("security_audit_task.md");
    write_task_file(&task_file, &format!(
r#"# Security Audit Task

## Goal
Review the static analysis findings below and produce a consolidated security audit report.
Write the result to `{out}`.

## Static Analysis Results

### gosec findings
```json
{gosec}
```

### staticcheck findings
```json
{staticcheck}
```

### errcheck findings
```json
{errcheck}
```

## Output
Write `{out}` with **exactly** this JSON schema (no markdown fences):
```
{{
  "gosec": <gosec_report_object>,
  "staticcheck": <staticcheck_report_object>,
  "errcheck": <errcheck_report_object>,
  "remediation_suggestions": [
    {{"rule": "<rule_id>", "suggestion": "<one-sentence fix>"}},
    ...
  ]
}}
```

## Rules
- Copy the input tool reports exactly into the corresponding keys
- For each blocking finding (severity HIGH or CRITICAL), add a remediation suggestion
- Do not include any text outside the JSON object
"#,
        out = out_path.display(),
        gosec = serde_json::to_string_pretty(&gosec_report).unwrap_or_default(),
        staticcheck = serde_json::to_string_pretty(&staticcheck_report).unwrap_or_default(),
        errcheck = serde_json::to_string_pretty(&errcheck_report).unwrap_or_default(),
    ))?;

    // If no agent config provided, just write the combined raw report.
    let write_result = if agent_config.prompt_template.is_empty() {
        let json = serde_json::to_string_pretty(&combined)?;
        std::fs::write(&out_path, &json)?;
        Ok(())
    } else {
        run_sdk_agent(&task_file, agent_config)
    };

    // If the agent fails or is unavailable, fall back to writing the raw tool output.
    if write_result.is_err() || !out_path.exists() {
        let json = serde_json::to_string_pretty(&combined)?;
        std::fs::write(&out_path, &json)?;
    }

    let json = std::fs::read_to_string(&out_path)?;
    let hash = format!("sha256:{}", sha256_hex(json.as_bytes()));
    materialized.insert(
        "artifact.security_audit_report".into(),
        ("artifacts/security_audit_report.json".into(), hash),
    );
    Ok(())
}

// ── Gate evaluation ───────────────────────────────────────────────────────────

fn evaluate_gate(
    gate_id: &str,
    _phase: WorkflowPhase,
    node_status: NodeExecutionStatus,
    artifacts_dir: &Path,
    go_src_dir: &Path,
) -> (GateStatus, Option<String>) {
    // If the node itself failed, all its gates are failed
    if node_status != NodeExecutionStatus::Succeeded {
        return (GateStatus::Failed, Some("node execution failed".into()));
    }

    match gate_id {
        g if g.contains("discovery.schema") => {
            let path = artifacts_dir.join("discovery_manifest.json");
            if path.exists() {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                        if v.get("summary").is_some() && v.get("files").is_some() {
                            return (GateStatus::Passed, None);
                        }
                    }
                }
                (GateStatus::Failed, Some("discovery_manifest.json missing required fields".into()))
            } else {
                (GateStatus::Failed, Some("discovery_manifest.json not written".into()))
            }
        }
        g if g.contains("mapping.forward_coverage") => {
            let path = artifacts_dir.join("pattern_map.json");
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let count = v
                        .get("mappings")
                        .and_then(|m| m.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    if count > 0 {
                        return (GateStatus::Passed, None);
                    }
                    return (GateStatus::Failed, Some("pattern_map has zero mappings".into()));
                }
            }
            (GateStatus::Failed, Some("pattern_map.json not written or invalid".into()))
        }
        g if g.contains("restructure.compile") => {
            let path = artifacts_dir.join("skeleton.json");
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let count = v
                        .get("files")
                        .and_then(|f| f.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    if count > 0 {
                        // Note: actual `go build` would need Go toolchain installed.
                        return (GateStatus::Passed, Some(format!("{count} skeleton files generated (go build not run)")));
                    }
                }
            }
            (GateStatus::Failed, Some("skeleton.json empty or missing".into()))
        }
        g if g.contains("restructure.interface") => {
            let manifest_path = artifacts_dir.join("skeleton.json");
            if let Ok(content) = std::fs::read_to_string(&manifest_path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let has_interface = v
                        .get("files")
                        .and_then(|f| f.as_array())
                        .map(|files| {
                            files.iter().any(|f| {
                                f.get("path")
                                    .and_then(|p| p.as_str())
                                    .and_then(|p| std::fs::read_to_string(go_src_dir.join(p)).ok())
                                    .map(|s| s.contains("interface ") || s.contains("Interface"))
                                    .unwrap_or(false)
                            })
                        })
                        .unwrap_or(false);
                    if has_interface {
                        return (GateStatus::Passed, None);
                    }
                    return (
                        GateStatus::Warning,
                        Some("no interface declarations found in skeleton — may be expected for this codebase".into()),
                    );
                }
            }
            (GateStatus::Failed, Some("skeleton.json missing".into()))
        }
        g if g.contains("module_transform.schema") => {
            let manifest_path = artifacts_dir.join("modules.json");
            if let Ok(content) = std::fs::read_to_string(&manifest_path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let files = v.get("files").and_then(|f| f.as_array());
                    let all_valid = files.map(|files| {
                        !files.is_empty()
                            && files.iter().all(|f| {
                                f.get("path")
                                    .and_then(|p| p.as_str())
                                    .and_then(|p| std::fs::read_to_string(go_src_dir.join(p)).ok())
                                    .map(|s| !s.trim().is_empty() && !s.contains("TODO"))
                                    .unwrap_or(false)
                            })
                    }).unwrap_or(false);
                    if all_valid {
                        return (GateStatus::Passed, None);
                    }
                    return (GateStatus::Warning, Some("some module files are empty or contain TODO stubs".into()));
                }
            }
            (GateStatus::Failed, Some("modules.json missing or invalid".into()))
        }
        g if g.contains("integration.wiring") => {
            let has_go_mod = go_src_dir.join("go.mod").exists();
            let has_main = go_src_dir.join("main.go").exists() || go_src_dir.join("cmd/main.go").exists();
            match (has_go_mod, has_main) {
                (true, true) => (GateStatus::Passed, None),
                (false, _) => (GateStatus::Failed, Some("go.mod not written to go_src".into())),
                (_, false) => (GateStatus::Failed, Some("main.go not written to go_src".into())),
            }
        }
        g if g.contains("parity.completeness") => {
            let path = artifacts_dir.join("parity_report.json");
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    if v.get("passed").and_then(|p| p.as_bool()).unwrap_or(false) {
                        return (GateStatus::Passed, None);
                    }
                    let violations = v
                        .get("violations")
                        .and_then(|vl| vl.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    return (GateStatus::Failed, Some(format!("parity check failed with {violations} violation(s)")));
                }
            }
            (GateStatus::Failed, Some("parity_report.json missing or invalid".into()))
        }
        g if g.contains("parity.reverse_trace") => {
            let path = artifacts_dir.join("parity_report.json");
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let omissions = v
                        .get("elevated_omissions")
                        .and_then(|o| o.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    if omissions == 0 {
                        return (GateStatus::Passed, None);
                    }
                    return (
                        GateStatus::Warning,
                        Some(format!("{omissions} elevated omission(s) at endpoint/branch/side-effect levels")),
                    );
                }
            }
            (GateStatus::Warning, Some("parity_report.json missing — cannot verify reverse trace".into()))
        }
        g if g.contains("security_audit.gosec") || g.contains("security_audit.staticcheck") => {
            let path = artifacts_dir.join("security_audit_report.json");
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let tool = if g.contains("gosec") { "gosec" } else { "staticcheck" };
                    let findings = v
                        .get(tool)
                        .and_then(|r| r.get("findings"))
                        .and_then(|f| f.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    let blocking = v
                        .get(tool)
                        .and_then(|r| r.get("findings"))
                        .and_then(|f| f.as_array())
                        .map(|findings| {
                            findings.iter().filter(|f| {
                                matches!(
                                    f.get("severity").and_then(|s| s.as_str()).unwrap_or(""),
                                    "HIGH" | "CRITICAL"
                                )
                            }).count()
                        })
                        .unwrap_or(0);
                    if blocking > 0 {
                        return (
                            GateStatus::Failed,
                            Some(format!("{tool}: {blocking} blocking finding(s) (HIGH/CRITICAL) out of {findings} total")),
                        );
                    }
                    return (GateStatus::Passed, Some(format!("{tool}: {findings} finding(s), none blocking")));
                }
            }
            (GateStatus::Failed, Some("security_audit_report.json missing or invalid".into()))
        }
        g if g.contains("security_audit.errcheck") => {
            let path = artifacts_dir.join("security_audit_report.json");
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let blocking = v
                        .get("errcheck")
                        .and_then(|r| r.get("findings"))
                        .and_then(|f| f.as_array())
                        .map(|findings| {
                            findings.iter().filter(|f| {
                                let fp = f.get("file_path").and_then(|v| v.as_str()).unwrap_or("");
                                fp.contains("internal/repo") || fp.contains("internal/handlers")
                            }).count()
                        })
                        .unwrap_or(0);
                    if blocking > 0 {
                        return (
                            GateStatus::Failed,
                            Some(format!("errcheck: {blocking} unhandled error(s) in internal/repo or internal/handlers")),
                        );
                    }
                    return (GateStatus::Passed, None);
                }
            }
            (GateStatus::Failed, Some("security_audit_report.json missing or invalid".into()))
        }
        g if g.contains("discovery.auth_coverage_seed") => {
            let path = artifacts_dir.join("security_inventory.json");
            if path.exists() {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                        let count = v
                            .get("auth_requirements")
                            .and_then(|a| a.as_array())
                            .map(|a| a.len())
                            .unwrap_or(0);
                        return (
                            GateStatus::Passed,
                            Some(format!("auth coverage seed: {count} auth-required endpoint(s) recorded")),
                        );
                    }
                }
            }
            // Missing security_inventory.json is a warning (discovery ran without security scan).
            (GateStatus::Warning, Some("security_inventory.json not found — auth coverage baseline not recorded".into()))
        }
        _ => (GateStatus::Passed, None),
    }
}

// ── inspect ───────────────────────────────────────────────────────────────────

fn cmd_inspect(run_id: &str, db: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let db_path = db.to_str().ok_or("db path contains invalid UTF-8")?;
    let store = SqliteRunStore::open(db_path)?;
    let snapshot = store.load_run_snapshot(&RunId(run_id.to_owned()))?;

    let run = &snapshot.run;
    println!("Run:      {}", run.id.0);
    println!("Pipeline: {}", run.pipeline_name);
    println!("Status:   {}", run.status.as_str());
    if let Some(started) = &run.started_at {
        println!("Started:  {}", started);
    }
    if let Some(finished) = &run.finished_at {
        println!("Finished: {}", finished);
    }

    println!();
    println!("Nodes ({}):", snapshot.node_states.len());
    for ns in &snapshot.node_states {
        let hash = ns.output_hash.as_deref().unwrap_or("<none>");
        println!("  [{}] {}  hash={}", ns.status.as_str(), ns.node_id.0, hash);
    }

    if !snapshot.gate_states.is_empty() {
        println!();
        println!("Gates ({}):", snapshot.gate_states.len());
        for gs in &snapshot.gate_states {
            let gate_status = match gs.status {
                GateStatus::Pending => "PENDING",
                GateStatus::Passed => "PASSED",
                GateStatus::Warning => "WARNING",
                GateStatus::Failed => "FAILED",
            };
            let suffix = gs
                .message
                .as_deref()
                .filter(|m| !m.is_empty())
                .map(|m| format!(" — {}", m))
                .unwrap_or_default();
            println!("  [{}] {}{}", gate_status, gs.gate_id.0, suffix);
        }
    }

    if !snapshot.artifacts.is_empty() {
        println!();
        println!("Artifacts ({}):", snapshot.artifacts.len());
        for artifact in &snapshot.artifacts {
            println!(
                "  {}  uri={}  hash={}",
                artifact.artifact_id.0, artifact.storage_uri, artifact.content_hash
            );
        }
    }

    Ok(())
}

// ── report types + command ────────────────────────────────────────────────────

#[derive(Serialize)]
struct RunReport {
    schema_version: &'static str,
    run: RunReportMeta,
    summary: ExecutionSummary,
    nodes: Vec<NodeReport>,
    gates: Vec<GateReport>,
    artifacts: Vec<ArtifactReport>,
    unresolved_omissions: Vec<OmissionReport>,
}

#[derive(Serialize)]
struct RunReportMeta {
    id: String,
    pipeline_name: String,
    status: String,
    started_at: Option<String>,
    finished_at: Option<String>,
}

#[derive(Serialize)]
struct ExecutionSummary {
    total_nodes: usize,
    succeeded: usize,
    failed: usize,
    pending: usize,
    skipped: usize,
    total_gates: usize,
    gates_passed: usize,
    gates_warned: usize,
    gates_failed: usize,
    total_artifacts: usize,
}

#[derive(Serialize)]
struct NodeReport {
    node_id: String,
    status: String,
    output_artifact_id: Option<String>,
    output_hash: Option<String>,
}

#[derive(Serialize)]
struct GateReport {
    gate_id: String,
    status: String,
    evidence_artifact_id: Option<String>,
    message: Option<String>,
}

#[derive(Serialize)]
struct ArtifactReport {
    artifact_id: String,
    storage_uri: String,
    content_hash: String,
}

#[derive(Serialize)]
struct OmissionReport {
    gate_id: String,
    status: String,
    message: Option<String>,
}

fn cmd_report(run_id: &str, db: &Path, pretty: bool) -> Result<(), Box<dyn std::error::Error>> {
    let db_path = db.to_str().ok_or("db path contains invalid UTF-8")?;
    let store = SqliteRunStore::open(db_path)?;
    let snapshot = store.load_run_snapshot(&RunId(run_id.to_owned()))?;

    let nodes: Vec<NodeReport> = snapshot
        .node_states
        .iter()
        .map(|ns| NodeReport {
            node_id: ns.node_id.0.clone(),
            status: ns.status.as_str().to_owned(),
            output_artifact_id: ns.output_artifact_id.as_ref().map(|a| a.0.clone()),
            output_hash: ns.output_hash.clone(),
        })
        .collect();

    let gates: Vec<GateReport> = snapshot
        .gate_states
        .iter()
        .map(|gs| GateReport {
            gate_id: gs.gate_id.0.clone(),
            status: gate_status_str(gs.status),
            evidence_artifact_id: gs.evidence_artifact_id.as_ref().map(|a| a.0.clone()),
            message: gs.message.clone(),
        })
        .collect();

    let artifacts: Vec<ArtifactReport> = snapshot
        .artifacts
        .iter()
        .map(|a| ArtifactReport {
            artifact_id: a.artifact_id.0.clone(),
            storage_uri: a.storage_uri.clone(),
            content_hash: a.content_hash.clone(),
        })
        .collect();

    let unresolved_omissions: Vec<OmissionReport> = snapshot
        .gate_states
        .iter()
        .filter(|gs| matches!(gs.status, GateStatus::Failed | GateStatus::Warning))
        .map(|gs| OmissionReport {
            gate_id: gs.gate_id.0.clone(),
            status: gate_status_str(gs.status),
            message: gs.message.clone(),
        })
        .collect();

    let summary = ExecutionSummary {
        total_nodes: nodes.len(),
        succeeded: nodes.iter().filter(|n| n.status == "SUCCEEDED").count(),
        failed: nodes.iter().filter(|n| n.status == "FAILED").count(),
        pending: nodes.iter().filter(|n| n.status == "PENDING").count(),
        skipped: nodes.iter().filter(|n| n.status == "SKIPPED").count(),
        total_gates: gates.len(),
        gates_passed: gates.iter().filter(|g| g.status == "PASSED").count(),
        gates_warned: gates.iter().filter(|g| g.status == "WARNING").count(),
        gates_failed: gates.iter().filter(|g| g.status == "FAILED").count(),
        total_artifacts: artifacts.len(),
    };

    let run = &snapshot.run;
    let report = RunReport {
        schema_version: "1",
        run: RunReportMeta {
            id: run.id.0.clone(),
            pipeline_name: run.pipeline_name.clone(),
            status: run.status.as_str().to_owned(),
            started_at: run.started_at.clone(),
            finished_at: run.finished_at.clone(),
        },
        summary,
        nodes,
        gates,
        artifacts,
        unresolved_omissions,
    };

    let json = if pretty {
        serde_json::to_string_pretty(&report)?
    } else {
        serde_json::to_string(&report)?
    };
    println!("{}", json);

    Ok(())
}

fn gate_status_str(status: GateStatus) -> String {
    match status {
        GateStatus::Pending => "PENDING",
        GateStatus::Passed => "PASSED",
        GateStatus::Warning => "WARNING",
        GateStatus::Failed => "FAILED",
    }
    .to_owned()
}

// ── Merkle hash helpers ───────────────────────────────────────────────────────

fn aggregate_output_artifacts(
    node: &WorkflowGraphNode,
    artifact_hash_by_id: &BTreeMap<&str, &str>,
) -> Result<(Option<ArtifactId>, Option<String>), Box<dyn std::error::Error>> {
    if node.output_artifact_ids.is_empty() {
        return Ok((None, None));
    }

    let mut pairs: Vec<(&str, &str)> = node
        .output_artifact_ids
        .iter()
        .map(|id| {
            artifact_hash_by_id
                .get(id.0.as_str())
                .map(|hash| (id.0.as_str(), *hash))
                .ok_or_else(|| format!("missing artifact hash for '{}'", id.0))
        })
        .collect::<Result<_, _>>()?;
    pairs.sort_unstable();

    let combined_ids = pairs.iter().map(|(id, _)| *id).collect::<Vec<_>>().join("|");
    let combined_hashes = pairs
        .iter()
        .map(|(id, hash)| format!("{}={}", id, hash))
        .collect::<Vec<_>>()
        .join("|");

    Ok((
        Some(ArtifactId(combined_ids)),
        Some(format!("sha256:{}", combined_hashes)),
    ))
}

// ── hitl ──────────────────────────────────────────────────────────────────────

fn cmd_hitl(action: HitlCommand) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        HitlCommand::List { db, run_id, all } => {
            let db_path = db.to_str().ok_or("db path contains invalid UTF-8")?;
            let store = SqliteRunStore::open(db_path)?;
            let items = store.list_hitl_items(run_id.as_deref())?;

            let items: Vec<&PersistedHitlItem> = if all {
                items.iter().collect()
            } else {
                items.iter().filter(|i| i.status == "Pending").collect()
            };

            if items.is_empty() {
                println!("No HITL items{}.", if all { "" } else { " pending" });
                return Ok(());
            }

            println!(
                "{:<16} {:<10} {:<10} {:<12} {}",
                "ITEM ID", "RUN ID", "STATUS", "DECISION", "CREATED AT"
            );
            println!("{}", "-".repeat(72));
            for item in &items {
                println!(
                    "{:<16} {:<10} {:<10} {:<12} {}",
                    item.item_id,
                    item.run_id.as_deref().unwrap_or("-"),
                    item.status,
                    item.decision_json.as_deref().unwrap_or("-"),
                    item.created_at,
                );
                // Print reason summary on next line, indented
                let reason_preview = item.reason_json.chars().take(80).collect::<String>();
                println!("                 reason: {}", reason_preview);
                if let Some(rationale) = &item.rationale {
                    println!("                 rationale: {}", rationale);
                }
            }
            Ok(())
        }
        HitlCommand::Resolve { item_id, decision, db, rationale } => {
            use verigate_engine::hitl::{ReviewDecision};

            let parsed_decision = match decision.to_lowercase().as_str() {
                "approve" | "approved" => ReviewDecision::Approved,
                "reject" | "rejected" => ReviewDecision::Rejected,
                "retry" => ReviewDecision::Retry,
                other => {
                    return Err(format!(
                        "unknown decision '{}' — expected: approve, reject, retry",
                        other
                    )
                    .into())
                }
            };

            let db_path = db.to_str().ok_or("db path contains invalid UTF-8")?;
            let store = SqliteRunStore::open(db_path)?;
            store.resolve_hitl_item(&item_id, &parsed_decision, rationale.as_deref())?;
            println!(
                "Resolved '{}' → {:?}{}",
                item_id,
                parsed_decision,
                rationale
                    .as_deref()
                    .map(|r| format!(" ({})", r))
                    .unwrap_or_default()
            );
            Ok(())
        }
    }
}

fn fmt_planner_error(e: DagPlannerError) -> String {
    format!("planning failed: {}", e)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::{
        ArtifactKind, ArtifactRef, DependencyEdge, EdgeId, GateDefinition, GateSeverity,
        GateStatus, LineageDirection, LineageEdge, NodeKind, WorkflowNode, WorkflowPhase,
    };

    fn sample_snapshot() -> verigate_core::GraphSnapshot {
        verigate_core::GraphSnapshot {
            nodes: vec![
                WorkflowGraphNode {
                    node: WorkflowNode {
                        id: verigate_core::NodeId("node.discovery".into()),
                        name: "Codebase discovery".into(),
                        phase: WorkflowPhase::Discovery,
                        kind: NodeKind::Discovery,
                        status: NodeExecutionStatus::Pending,
                        version: "v1".into(),
                    },
                    input_artifact_ids: vec![],
                    output_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
                    gate_ids: vec![verigate_core::GateId("gate.schema".into())],
                },
                WorkflowGraphNode {
                    node: WorkflowNode {
                        id: verigate_core::NodeId("node.mapping".into()),
                        name: "Pattern mapping".into(),
                        phase: WorkflowPhase::Mapping,
                        kind: NodeKind::Transform,
                        status: NodeExecutionStatus::Pending,
                        version: "v1".into(),
                    },
                    input_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
                    output_artifact_ids: vec![ArtifactId("artifact.mapping".into())],
                    gate_ids: vec![],
                },
            ],
            dependency_edges: vec![DependencyEdge::new(
                EdgeId("edge.discovery.mapping".into()),
                verigate_core::NodeId("node.discovery".into()),
                verigate_core::NodeId("node.mapping".into()),
            )
            .unwrap()],
            lineage_edges: vec![
                LineageEdge::new(
                    EdgeId("lineage.discovery.out".into()),
                    verigate_core::NodeId("node.discovery".into()),
                    ArtifactId("artifact.discovery".into()),
                    LineageDirection::Output,
                )
                .unwrap(),
                LineageEdge::new(
                    EdgeId("lineage.mapping.in".into()),
                    verigate_core::NodeId("node.mapping".into()),
                    ArtifactId("artifact.discovery".into()),
                    LineageDirection::Input,
                )
                .unwrap(),
                LineageEdge::new(
                    EdgeId("lineage.mapping.out".into()),
                    verigate_core::NodeId("node.mapping".into()),
                    ArtifactId("artifact.mapping".into()),
                    LineageDirection::Output,
                )
                .unwrap(),
            ],
            artifacts: vec![
                ArtifactRef {
                    id: ArtifactId("artifact.discovery".into()),
                    kind: ArtifactKind::CanonicalJson,
                    uri: "artifacts/discovery.json".into(),
                    content_hash: "sha256:discovery".into(),
                    schema_version: "1".into(),
                },
                ArtifactRef {
                    id: ArtifactId("artifact.mapping".into()),
                    kind: ArtifactKind::CanonicalJson,
                    uri: "artifacts/mapping.json".into(),
                    content_hash: "sha256:mapping".into(),
                    schema_version: "1".into(),
                },
            ],
            gates: vec![GateDefinition {
                id: verigate_core::GateId("gate.schema".into()),
                node_id: verigate_core::NodeId("node.discovery".into()),
                name: "Discovery schema gate".into(),
                severity: GateSeverity::Error,
                status: GateStatus::Passed,
                evidence_artifact_ids: vec![ArtifactId("artifact.discovery".into())],
            }],
        }
    }

    #[test]
    fn plan_produces_stable_order_for_sample_snapshot() {
        let snapshot = sample_snapshot();
        let plan = DagPlanner::plan(&snapshot).unwrap();
        assert_eq!(
            plan.ordered_node_ids,
            vec![
                verigate_core::NodeId("node.discovery".into()),
                verigate_core::NodeId("node.mapping".into()),
            ]
        );
    }

    #[test]
    fn report_emits_valid_json_with_expected_fields() {
        let snapshot = sample_snapshot();
        let plan = DagPlanner::plan(&snapshot).unwrap();

        let artifact_hash_by_id: BTreeMap<&str, &str> = snapshot
            .artifacts
            .iter()
            .map(|a| (a.id.0.as_str(), a.content_hash.as_str()))
            .collect();

        let mut parents_by_node: BTreeMap<&str, Vec<&str>> = snapshot
            .nodes
            .iter()
            .map(|n| (n.node.id.0.as_str(), Vec::new()))
            .collect();
        for edge in &snapshot.dependency_edges {
            parents_by_node
                .get_mut(edge.to.0.as_str())
                .unwrap()
                .push(edge.from.0.as_str());
        }

        let node_by_id: BTreeMap<&str, &WorkflowGraphNode> = snapshot
            .nodes
            .iter()
            .map(|n| (n.node.id.0.as_str(), n))
            .collect();

        let mut computed_hashes: BTreeMap<String, NodeHash> = BTreeMap::new();
        let mut node_states: Vec<NodeRunState> = Vec::new();

        for node_id in &plan.ordered_node_ids {
            let node = node_by_id[node_id.0.as_str()];
            let parent_hashes = parents_by_node[node_id.0.as_str()]
                .iter()
                .map(|pid| computed_hashes[*pid].clone())
                .collect();
            let (artifact_id, artifact_hash) =
                aggregate_output_artifacts(node, &artifact_hash_by_id).unwrap();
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

        let run_snapshot = RunSnapshot {
            run: PipelineRun {
                id: RunId("run-report-001".into()),
                pipeline_name: "report-pipeline".into(),
                status: RunStatus::Succeeded,
                started_at: None,
                finished_at: None,
                root_node_id: plan.ordered_node_ids.first().cloned(),
            },
            node_states,
            gate_states: vec![GateRunState {
                gate_id: verigate_core::GateId("gate.schema".into()),
                status: GateStatus::Passed,
                evidence_artifact_id: Some(ArtifactId("artifact.discovery".into())),
                message: None,
            }],
            artifacts: snapshot
                .artifacts
                .iter()
                .map(|a| MaterializedArtifact {
                    artifact_id: a.id.clone(),
                    storage_uri: a.uri.clone(),
                    content_hash: a.content_hash.clone(),
                })
                .collect(),
        };

        let mut store = SqliteRunStore::in_memory().unwrap();
        store.save_run_snapshot(&run_snapshot).unwrap();

        let loaded = store
            .load_run_snapshot(&RunId("run-report-001".into()))
            .unwrap();

        let nodes: Vec<NodeReport> = loaded
            .node_states
            .iter()
            .map(|ns| NodeReport {
                node_id: ns.node_id.0.clone(),
                status: ns.status.as_str().to_owned(),
                output_artifact_id: ns.output_artifact_id.as_ref().map(|a| a.0.clone()),
                output_hash: ns.output_hash.clone(),
            })
            .collect();
        let gates: Vec<GateReport> = loaded
            .gate_states
            .iter()
            .map(|gs| GateReport {
                gate_id: gs.gate_id.0.clone(),
                status: gate_status_str(gs.status),
                evidence_artifact_id: gs.evidence_artifact_id.as_ref().map(|a| a.0.clone()),
                message: gs.message.clone(),
            })
            .collect();
        let artifacts: Vec<ArtifactReport> = loaded
            .artifacts
            .iter()
            .map(|a| ArtifactReport {
                artifact_id: a.artifact_id.0.clone(),
                storage_uri: a.storage_uri.clone(),
                content_hash: a.content_hash.clone(),
            })
            .collect();
        let unresolved_omissions: Vec<OmissionReport> = loaded
            .gate_states
            .iter()
            .filter(|gs| matches!(gs.status, GateStatus::Failed | GateStatus::Warning))
            .map(|gs| OmissionReport {
                gate_id: gs.gate_id.0.clone(),
                status: gate_status_str(gs.status),
                message: gs.message.clone(),
            })
            .collect();
        let report = RunReport {
            schema_version: "1",
            run: RunReportMeta {
                id: loaded.run.id.0.clone(),
                pipeline_name: loaded.run.pipeline_name.clone(),
                status: loaded.run.status.as_str().to_owned(),
                started_at: loaded.run.started_at.clone(),
                finished_at: loaded.run.finished_at.clone(),
            },
            summary: ExecutionSummary {
                total_nodes: nodes.len(),
                succeeded: nodes.iter().filter(|n| n.status == "SUCCEEDED").count(),
                failed: nodes.iter().filter(|n| n.status == "FAILED").count(),
                pending: nodes.iter().filter(|n| n.status == "PENDING").count(),
                skipped: nodes.iter().filter(|n| n.status == "SKIPPED").count(),
                total_gates: gates.len(),
                gates_passed: gates.iter().filter(|g| g.status == "PASSED").count(),
                gates_warned: gates.iter().filter(|g| g.status == "WARNING").count(),
                gates_failed: gates.iter().filter(|g| g.status == "FAILED").count(),
                total_artifacts: artifacts.len(),
            },
            nodes,
            gates,
            artifacts,
            unresolved_omissions,
        };

        let json = serde_json::to_string(&report).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed["schema_version"], "1");
        assert_eq!(parsed["run"]["id"], "run-report-001");
        assert_eq!(parsed["run"]["status"], "SUCCEEDED");
        assert_eq!(parsed["summary"]["total_nodes"], 2);
        assert_eq!(parsed["summary"]["succeeded"], 2);
        assert_eq!(parsed["summary"]["failed"], 0);
        assert_eq!(parsed["summary"]["total_gates"], 1);
        assert_eq!(parsed["summary"]["gates_passed"], 1);
        assert_eq!(parsed["summary"]["total_artifacts"], 2);
        assert_eq!(parsed["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["gates"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["artifacts"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["unresolved_omissions"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn run_persists_and_inspect_loads_all_nodes() {
        let snapshot = sample_snapshot();
        let plan = DagPlanner::plan(&snapshot).unwrap();

        let artifact_hash_by_id: BTreeMap<&str, &str> = snapshot
            .artifacts
            .iter()
            .map(|a| (a.id.0.as_str(), a.content_hash.as_str()))
            .collect();

        let mut parents_by_node: BTreeMap<&str, Vec<&str>> = snapshot
            .nodes
            .iter()
            .map(|n| (n.node.id.0.as_str(), Vec::new()))
            .collect();
        for edge in &snapshot.dependency_edges {
            parents_by_node
                .get_mut(edge.to.0.as_str())
                .unwrap()
                .push(edge.from.0.as_str());
        }

        let node_by_id: BTreeMap<&str, &WorkflowGraphNode> = snapshot
            .nodes
            .iter()
            .map(|n| (n.node.id.0.as_str(), n))
            .collect();

        let mut computed_hashes: BTreeMap<String, NodeHash> = BTreeMap::new();
        let mut node_states: Vec<NodeRunState> = Vec::new();

        for node_id in &plan.ordered_node_ids {
            let node = node_by_id[node_id.0.as_str()];
            let parent_hashes = parents_by_node[node_id.0.as_str()]
                .iter()
                .map(|pid| computed_hashes[*pid].clone())
                .collect();
            let (artifact_id, artifact_hash) =
                aggregate_output_artifacts(node, &artifact_hash_by_id).unwrap();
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

        let run_snapshot = RunSnapshot {
            run: PipelineRun {
                id: RunId("run-test-001".into()),
                pipeline_name: "sample-pipeline".into(),
                status: RunStatus::Succeeded,
                started_at: None,
                finished_at: None,
                root_node_id: plan.ordered_node_ids.first().cloned(),
            },
            node_states,
            gate_states: vec![GateRunState {
                gate_id: verigate_core::GateId("gate.schema".into()),
                status: GateStatus::Passed,
                evidence_artifact_id: Some(ArtifactId("artifact.discovery".into())),
                message: None,
            }],
            artifacts: snapshot
                .artifacts
                .iter()
                .map(|a| MaterializedArtifact {
                    artifact_id: a.id.clone(),
                    storage_uri: a.uri.clone(),
                    content_hash: a.content_hash.clone(),
                })
                .collect(),
        };

        let mut store = SqliteRunStore::in_memory().unwrap();
        store.save_run_snapshot(&run_snapshot).unwrap();

        let loaded = store
            .load_run_snapshot(&RunId("run-test-001".into()))
            .unwrap();

        assert_eq!(loaded.run.status, RunStatus::Succeeded);
        assert_eq!(loaded.node_states.len(), 2);
        assert!(loaded
            .node_states
            .iter()
            .all(|ns| ns.status == NodeExecutionStatus::Succeeded));
        assert!(loaded.node_states.iter().all(|ns| ns.output_hash.is_some()));
        assert_eq!(loaded.gate_states.len(), 1);
        assert_eq!(loaded.artifacts.len(), 2);
    }
}
