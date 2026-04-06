use sha2::{Digest, Sha256};
use verigate_core::{ArtifactId, NodeId};

/// Deterministic Merkle hash for a workflow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeHash(pub String);

/// Inputs that define a node's hash in the execution graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeHashInput {
    pub node_id: NodeId,
    pub parent_hashes: Vec<NodeHash>,
    pub artifact_id: Option<ArtifactId>,
    pub artifact_hash: Option<String>,
    pub node_version: String,
}

impl NodeHashInput {
    /// Computes the Merkle hash for a node from parent hashes, artifact hash,
    /// and node version. Parent hashes are sorted to make the result stable.
    pub fn compute(&self) -> NodeHash {
        let mut hasher = Sha256::new();

        hasher.update(b"verigate-node-hash-v1");
        hasher.update(self.node_id.0.as_bytes());
        hasher.update(b"\n");

        let mut parent_hashes: Vec<&str> = self
            .parent_hashes
            .iter()
            .map(|hash| hash.0.as_str())
            .collect();
        parent_hashes.sort_unstable();
        for parent_hash in parent_hashes {
            hasher.update(parent_hash.as_bytes());
            hasher.update(b"\n");
        }

        hasher.update(
            self.artifact_id
                .as_ref()
                .map(|id| id.0.as_str())
                .unwrap_or(""),
        );
        hasher.update(b"\n");
        hasher.update(self.artifact_hash.as_deref().unwrap_or(""));
        hasher.update(b"\n");
        hasher.update(self.node_version.as_bytes());

        NodeHash(format!("sha256:{:x}", hasher.finalize()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_hash_is_stable_for_same_inputs() {
        let input = sample_input();

        let left = input.compute();
        let right = input.compute();

        assert_eq!(left, right);
    }

    #[test]
    fn node_hash_changes_when_parent_hash_changes() {
        let original = sample_input().compute();

        let changed = NodeHashInput {
            parent_hashes: vec![
                NodeHash("sha256:parent-a".into()),
                NodeHash("sha256:parent-c".into()),
            ],
            ..sample_input()
        }
        .compute();

        assert_ne!(original, changed);
    }

    #[test]
    fn node_hash_changes_when_artifact_hash_changes() {
        let original = sample_input().compute();

        let changed = NodeHashInput {
            artifact_hash: Some("sha256:artifact-v2".into()),
            ..sample_input()
        }
        .compute();

        assert_ne!(original, changed);
    }

    #[test]
    fn node_hash_changes_when_node_version_changes() {
        let original = sample_input().compute();

        let changed = NodeHashInput {
            node_version: "v2".into(),
            ..sample_input()
        }
        .compute();

        assert_ne!(original, changed);
    }

    #[test]
    fn parent_hash_order_does_not_change_hash() {
        let first = sample_input().compute();
        let reordered = NodeHashInput {
            parent_hashes: vec![
                NodeHash("sha256:parent-b".into()),
                NodeHash("sha256:parent-a".into()),
            ],
            ..sample_input()
        }
        .compute();

        assert_eq!(first, reordered);
    }

    fn sample_input() -> NodeHashInput {
        NodeHashInput {
            node_id: NodeId("node.mapping".into()),
            parent_hashes: vec![
                NodeHash("sha256:parent-a".into()),
                NodeHash("sha256:parent-b".into()),
            ],
            artifact_id: Some(ArtifactId("artifact.mapping".into())),
            artifact_hash: Some("sha256:artifact-v1".into()),
            node_version: "v1".into(),
        }
    }
}
