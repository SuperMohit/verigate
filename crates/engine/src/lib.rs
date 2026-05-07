//! Deterministic planning and execution orchestration for VeriGate.

pub mod agent;
mod completeness;
pub mod dependency_resolver;
pub mod phase_agents;
pub mod pipeline_config;
mod discovery;
mod dominators;
mod failure_policy;
mod fuzzy;
mod gates;
mod llm_judge_stub;
mod hashing;
pub mod hitl;
mod incremental;
mod information_bounds;
mod parity;
mod planner;
mod run_store;
mod scc;
mod tiers;

pub use phase_agents::{
    DependencyAnalysisAgent, DependencyAnalysisEntry, DependencyAnalysisResponse,
    FieldMapping, GeneratedFile, GoVerificationResult, IntegrationAgent, IntegrationBundle,
    MappingAgent, MappingEntry, ModelMigrationEntry, ModuleBundle, ModuleTransformAgent, ParityGate,
    ParityMode, ParityReport, PatternMap, PhaseAgentError, PythonTestResult, RestructureAgent,
    SchemaMigrationSpec, SchemaTranslationAgent, SkeletonBundle, collect_go_test_output,
    collect_python_test_output, find_unimplemented_panics, run_bandit, run_errcheck, run_go_vet,
    run_gosec, run_mypy, run_staticcheck,
};
pub use dependency_resolver::{
    classify, classify_dependencies, resolve_dependency, TierClassification,
};
pub use pipeline_config::PipelineConfig;
pub use agent::{
    AgentConfig, AgentError, AgentInput, AgentOutput, ClaudeCodeAgent, MockSubprocessRunner,
    RealClaudeRunner, RetryPolicy, SdkTaskRunner, SubprocessOutput, SubprocessRunner,
    render_template,
};
pub use completeness::*;
pub use discovery::*;
pub use dominators::*;
pub use failure_policy::*;
pub use fuzzy::*;
pub use gates::*;
pub use llm_judge_stub::*;
pub use hashing::*;
pub use hitl::*;
pub use incremental::*;
pub use information_bounds::*;
pub use parity::*;
pub use planner::*;
pub use run_store::{
    GateRunState, MaterializedArtifact, NodeRunState, PersistedHitlItem, RunSnapshot,
    RunStoreError, SqliteRunStore,
};
pub use scc::*;
pub use tiers::*;

pub struct EngineBootstrap {
    name: &'static str,
}

impl EngineBootstrap {
    pub fn new() -> Self {
        Self {
            name: "verigate-engine",
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn summary(&self) -> String {
        format!("{} bootstrap ready.", self.name())
    }
}

impl Default for EngineBootstrap {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_has_stable_name() {
        let bootstrap = EngineBootstrap::new();
        assert_eq!(bootstrap.name(), "verigate-engine");
        assert_eq!(bootstrap.summary(), "verigate-engine bootstrap ready.");
    }
}
