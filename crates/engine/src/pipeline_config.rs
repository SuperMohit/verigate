/// Extended pipeline definition that wraps a [`GraphSnapshot`] and adds
/// per-phase [`AgentConfig`] entries.
///
/// The `agent_configs` field is a map from node ID to agent config.  It is
/// optional — a plain `GraphSnapshot` JSON file (with no `agent_configs` key)
/// still deserializes correctly because `#[serde(default)]` is applied.
///
/// Backwards-compat rule: any consumer that only needs the graph topology can
/// load this type and ignore `agent_configs`, or load a bare `GraphSnapshot`
/// directly.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use verigate_core::GraphSnapshot;

use crate::AgentConfig;

/// Full pipeline definition including optional agent configs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineConfig {
    /// The workflow graph (nodes, edges, gates, artifacts).
    #[serde(flatten)]
    pub snapshot: GraphSnapshot,
    /// Per-node agent configuration, keyed by node ID.
    ///
    /// Nodes without an entry here fall back to stub / no-op behaviour.
    #[serde(default)]
    pub agent_configs: BTreeMap<String, AgentConfig>,
}

impl PipelineConfig {
    /// Return the agent config for a node, if one was supplied.
    pub fn agent_config_for(&self, node_id: &str) -> Option<&AgentConfig> {
        self.agent_configs.get(node_id)
    }
}

impl From<GraphSnapshot> for PipelineConfig {
    fn from(snapshot: GraphSnapshot) -> Self {
        Self {
            snapshot,
            agent_configs: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_config_deserializes_without_agent_configs() {
        // A minimal GraphSnapshot JSON with no agent_configs key should still parse.
        let json = r#"{
            "nodes": [],
            "dependency_edges": [],
            "lineage_edges": [],
            "artifacts": [],
            "gates": []
        }"#;
        let config: PipelineConfig = serde_json::from_str(json).unwrap();
        assert!(config.agent_configs.is_empty());
    }

    #[test]
    fn pipeline_config_deserializes_agent_configs() {
        let json = r#"{
            "nodes": [],
            "dependency_edges": [],
            "lineage_edges": [],
            "artifacts": [],
            "gates": [],
            "agent_configs": {
                "node.mapping": {
                    "model": "claude-sonnet-4-6",
                    "max_tokens": 8192,
                    "timeout_secs": 120,
                    "retry_policy": { "max_attempts": 2, "backoff_secs": 5 },
                    "prompt_template": "Map {{source}} to Go."
                }
            }
        }"#;
        let config: PipelineConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.agent_configs.len(), 1);
        let ac = config.agent_config_for("node.mapping").unwrap();
        assert_eq!(ac.model, "claude-sonnet-4-6");
        assert_eq!(ac.max_tokens, 8192);
        assert_eq!(ac.retry_policy.max_attempts, 2);
    }

    #[test]
    fn pipeline_config_round_trips_through_json() {
        use crate::{AgentConfig, RetryPolicy};

        let mut agent_configs = BTreeMap::new();
        agent_configs.insert(
            "node.mapping".into(),
            AgentConfig {
                model: "claude-sonnet-4-6".into(),
                max_tokens: 4096,
                timeout_secs: 60,
                retry_policy: RetryPolicy {
                    max_attempts: 1,
                    backoff_secs: 0,
                },
                prompt_template: "Do the work.".into(),
            },
        );

        let config = PipelineConfig {
            snapshot: GraphSnapshot {
                nodes: vec![],
                dependency_edges: vec![],
                lineage_edges: vec![],
                artifacts: vec![],
                gates: vec![],
            },
            agent_configs,
        };

        let json = serde_json::to_string(&config).unwrap();
        let restored: PipelineConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(
            restored.agent_config_for("node.mapping").unwrap().model,
            "claude-sonnet-4-6"
        );
    }
}
