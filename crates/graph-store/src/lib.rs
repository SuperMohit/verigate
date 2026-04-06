//! Graph persistence boundary for VeriGate.
//!
//! The first implementation target is Neo4j-backed workflow and lineage
//! storage.

mod repository;

pub use repository::*;

pub struct GraphStoreBootstrap {
    backend_name: &'static str,
}

impl GraphStoreBootstrap {
    pub fn new() -> Self {
        Self {
            backend_name: "neo4j",
        }
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend_name
    }
}

impl Default for GraphStoreBootstrap {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_targets_neo4j() {
        let bootstrap = GraphStoreBootstrap::new();
        assert_eq!(bootstrap.backend_name(), "neo4j");
    }
}
