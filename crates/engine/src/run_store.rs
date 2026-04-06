use rusqlite::{params, Connection, OptionalExtension};
use verigate_core::{
    ArtifactId, GateId, GateStatus, NodeExecutionStatus, NodeId, PipelineRun, RunId, RunStatus,
};

use crate::hitl::{ReviewDecision, ReviewReason};

/// SQLite-backed persistence for execution run state and artifact metadata.
pub struct SqliteRunStore {
    connection: Connection,
}

impl SqliteRunStore {
    pub fn in_memory() -> Result<Self, RunStoreError> {
        let connection = Connection::open_in_memory()?;
        let store = Self { connection };
        store.initialize()?;
        Ok(store)
    }

    pub fn open(path: &str) -> Result<Self, RunStoreError> {
        let connection = Connection::open(path)?;
        let store = Self { connection };
        store.initialize()?;
        Ok(store)
    }

    pub fn initialize(&self) -> Result<(), RunStoreError> {
        self.connection.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS runs (
                run_id TEXT PRIMARY KEY,
                pipeline_name TEXT NOT NULL,
                status TEXT NOT NULL,
                started_at TEXT,
                finished_at TEXT,
                root_node_id TEXT
            );

            CREATE TABLE IF NOT EXISTS node_run_state (
                run_id TEXT NOT NULL,
                node_id TEXT NOT NULL,
                status TEXT NOT NULL,
                output_artifact_id TEXT,
                output_hash TEXT,
                PRIMARY KEY (run_id, node_id)
            );

            CREATE TABLE IF NOT EXISTS gate_run_state (
                run_id TEXT NOT NULL,
                gate_id TEXT NOT NULL,
                status TEXT NOT NULL,
                evidence_artifact_id TEXT,
                message TEXT,
                PRIMARY KEY (run_id, gate_id)
            );

            CREATE TABLE IF NOT EXISTS artifact_materializations (
                run_id TEXT NOT NULL,
                artifact_id TEXT NOT NULL,
                storage_uri TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                PRIMARY KEY (run_id, artifact_id)
            );

            CREATE TABLE IF NOT EXISTS hitl_queue (
                item_id   TEXT PRIMARY KEY,
                run_id    TEXT,
                reason    TEXT NOT NULL,
                status    TEXT NOT NULL DEFAULT 'Pending',
                decision  TEXT,
                rationale TEXT,
                created_at TEXT NOT NULL
            );
            ",
        )?;

        Ok(())
    }

    pub fn save_run_snapshot(&mut self, snapshot: &RunSnapshot) -> Result<(), RunStoreError> {
        let tx = self.connection.transaction()?;

        tx.execute(
            "
            INSERT INTO runs (run_id, pipeline_name, status, started_at, finished_at, root_node_id)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(run_id) DO UPDATE SET
                pipeline_name = excluded.pipeline_name,
                status = excluded.status,
                started_at = excluded.started_at,
                finished_at = excluded.finished_at,
                root_node_id = excluded.root_node_id
            ",
            params![
                snapshot.run.id.0,
                snapshot.run.pipeline_name,
                run_status_to_str(snapshot.run.status),
                snapshot.run.started_at,
                snapshot.run.finished_at,
                snapshot.run.root_node_id.as_ref().map(|id| id.0.as_str()),
            ],
        )?;

        for node_state in &snapshot.node_states {
            tx.execute(
                "
                INSERT INTO node_run_state (run_id, node_id, status, output_artifact_id, output_hash)
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(run_id, node_id) DO UPDATE SET
                    status = excluded.status,
                    output_artifact_id = excluded.output_artifact_id,
                    output_hash = excluded.output_hash
                ",
                params![
                    snapshot.run.id.0,
                    node_state.node_id.0,
                    node_status_to_str(node_state.status),
                    node_state.output_artifact_id.as_ref().map(|id| id.0.as_str()),
                    node_state.output_hash.as_deref(),
                ],
            )?;
        }

        for gate_state in &snapshot.gate_states {
            tx.execute(
                "
                INSERT INTO gate_run_state (run_id, gate_id, status, evidence_artifact_id, message)
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(run_id, gate_id) DO UPDATE SET
                    status = excluded.status,
                    evidence_artifact_id = excluded.evidence_artifact_id,
                    message = excluded.message
                ",
                params![
                    snapshot.run.id.0,
                    gate_state.gate_id.0,
                    gate_status_to_str(gate_state.status),
                    gate_state
                        .evidence_artifact_id
                        .as_ref()
                        .map(|id| id.0.as_str()),
                    gate_state.message.as_deref(),
                ],
            )?;
        }

        for artifact in &snapshot.artifacts {
            tx.execute(
                "
                INSERT INTO artifact_materializations (run_id, artifact_id, storage_uri, content_hash)
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(run_id, artifact_id) DO UPDATE SET
                    storage_uri = excluded.storage_uri,
                    content_hash = excluded.content_hash
                ",
                params![
                    snapshot.run.id.0,
                    artifact.artifact_id.0,
                    artifact.storage_uri,
                    artifact.content_hash,
                ],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn load_run_snapshot(&self, run_id: &RunId) -> Result<RunSnapshot, RunStoreError> {
        let run_row = self
            .connection
            .query_row(
                "
                SELECT run_id, pipeline_name, status, started_at, finished_at, root_node_id
                FROM runs
                WHERE run_id = ?1
                ",
                params![run_id.0],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| RunStoreError::NotFound(run_id.0.clone()))?;
        let run = PipelineRun {
            id: RunId(run_row.0),
            pipeline_name: run_row.1,
            status: str_to_run_status(&run_row.2)?,
            started_at: run_row.3,
            finished_at: run_row.4,
            root_node_id: run_row.5.map(NodeId),
        };

        let mut node_statement = self.connection.prepare(
            "
            SELECT node_id, status, output_artifact_id, output_hash
            FROM node_run_state
            WHERE run_id = ?1
            ORDER BY node_id
            ",
        )?;
        let node_rows = node_statement
            .query_map(params![run_id.0], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let node_states = node_rows
            .into_iter()
            .map(|(node_id, status, output_artifact_id, output_hash)| {
                Ok(NodeRunState {
                    node_id: NodeId(node_id),
                    status: str_to_node_status(&status)?,
                    output_artifact_id: output_artifact_id.map(ArtifactId),
                    output_hash,
                })
            })
            .collect::<Result<Vec<_>, RunStoreError>>()?;

        let mut gate_statement = self.connection.prepare(
            "
            SELECT gate_id, status, evidence_artifact_id, message
            FROM gate_run_state
            WHERE run_id = ?1
            ORDER BY gate_id
            ",
        )?;
        let gate_rows = gate_statement
            .query_map(params![run_id.0], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let gate_states = gate_rows
            .into_iter()
            .map(|(gate_id, status, evidence_artifact_id, message)| {
                Ok(GateRunState {
                    gate_id: GateId(gate_id),
                    status: str_to_gate_status(&status)?,
                    evidence_artifact_id: evidence_artifact_id.map(ArtifactId),
                    message,
                })
            })
            .collect::<Result<Vec<_>, RunStoreError>>()?;

        let mut artifact_statement = self.connection.prepare(
            "
            SELECT artifact_id, storage_uri, content_hash
            FROM artifact_materializations
            WHERE run_id = ?1
            ORDER BY artifact_id
            ",
        )?;
        let artifacts = artifact_statement
            .query_map(params![run_id.0], |row| {
                Ok(MaterializedArtifact {
                    artifact_id: ArtifactId(row.get::<_, String>(0)?),
                    storage_uri: row.get(1)?,
                    content_hash: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(RunSnapshot {
            run,
            node_states,
            gate_states,
            artifacts,
        })
    }

    /// Persist a new HITL queue item. `reason` is serialized as JSON.
    pub fn enqueue_hitl_item(
        &self,
        item_id: &str,
        run_id: Option<&str>,
        reason: &ReviewReason,
    ) -> Result<(), RunStoreError> {
        let reason_json = serde_json::to_string(reason)
            .map_err(|e| RunStoreError::SerdeJson(e.to_string()))?;
        let created_at = {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            format!("{}", secs)
        };
        self.connection.execute(
            "INSERT OR IGNORE INTO hitl_queue (item_id, run_id, reason, status, created_at)
             VALUES (?1, ?2, ?3, 'Pending', ?4)",
            params![item_id, run_id, reason_json, created_at],
        )?;
        Ok(())
    }

    /// Record a reviewer decision on an existing HITL item.
    pub fn resolve_hitl_item(
        &self,
        item_id: &str,
        decision: &ReviewDecision,
        rationale: Option<&str>,
    ) -> Result<(), RunStoreError> {
        let decision_json = serde_json::to_string(decision)
            .map_err(|e| RunStoreError::SerdeJson(e.to_string()))?;
        let rows = self.connection.execute(
            "UPDATE hitl_queue SET status = 'Resolved', decision = ?2, rationale = ?3
             WHERE item_id = ?1 AND status = 'Pending'",
            params![item_id, decision_json, rationale],
        )?;
        if rows == 0 {
            return Err(RunStoreError::NotFound(format!(
                "hitl item '{}' not found or already resolved",
                item_id
            )));
        }
        Ok(())
    }

    /// List HITL queue items, optionally filtered to a single run.
    pub fn list_hitl_items(
        &self,
        run_id: Option<&str>,
    ) -> Result<Vec<PersistedHitlItem>, RunStoreError> {
        let mut stmt = self.connection.prepare(
            "SELECT item_id, run_id, reason, status, decision, rationale, created_at
             FROM hitl_queue
             WHERE (?1 IS NULL OR run_id = ?1)
             ORDER BY created_at ASC",
        )?;
        let rows = stmt
            .query_map(params![run_id], |row| {
                Ok(PersistedHitlItem {
                    item_id: row.get(0)?,
                    run_id: row.get(1)?,
                    reason_json: row.get(2)?,
                    status: row.get(3)?,
                    decision_json: row.get(4)?,
                    rationale: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Return the most recent run ID (by started_at), if any.
    pub fn latest_run_id(&self) -> Result<Option<String>, RunStoreError> {
        let id = self
            .connection
            .query_row(
                "SELECT run_id FROM runs ORDER BY started_at DESC LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(id)
    }
}

/// Queryable run-state snapshot kept separate from the workflow graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSnapshot {
    pub run: PipelineRun,
    pub node_states: Vec<NodeRunState>,
    pub gate_states: Vec<GateRunState>,
    pub artifacts: Vec<MaterializedArtifact>,
}

/// Persisted node execution state for a specific run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRunState {
    pub node_id: NodeId,
    pub status: NodeExecutionStatus,
    pub output_artifact_id: Option<ArtifactId>,
    pub output_hash: Option<String>,
}

/// Persisted gate result for a specific run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRunState {
    pub gate_id: GateId,
    pub status: GateStatus,
    pub evidence_artifact_id: Option<ArtifactId>,
    pub message: Option<String>,
}

/// Persisted materialized artifact metadata for a specific run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterializedArtifact {
    pub artifact_id: ArtifactId,
    pub storage_uri: String,
    pub content_hash: String,
}

/// A HITL queue item as stored in SQLite (reason and decision kept as JSON strings).
#[derive(Debug, Clone)]
pub struct PersistedHitlItem {
    pub item_id: String,
    pub run_id: Option<String>,
    pub reason_json: String,
    pub status: String,
    pub decision_json: Option<String>,
    pub rationale: Option<String>,
    pub created_at: String,
}

/// SQLite and run-state decoding failures.
#[derive(Debug)]
pub enum RunStoreError {
    Sqlite(rusqlite::Error),
    InvalidEnumValue { field: &'static str, value: String },
    NotFound(String),
    SerdeJson(String),
}

impl std::fmt::Display for RunStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "sqlite error: {}", error),
            Self::InvalidEnumValue { field, value } => {
                write!(f, "invalid enum value '{}' for {}", value, field)
            }
            Self::NotFound(id) => write!(f, "not found: {}", id),
            Self::SerdeJson(msg) => write!(f, "json error: {}", msg),
        }
    }
}

impl std::error::Error for RunStoreError {}

impl From<rusqlite::Error> for RunStoreError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value)
    }
}

fn run_status_to_str(status: RunStatus) -> &'static str {
    status.as_str()
}

fn node_status_to_str(status: NodeExecutionStatus) -> &'static str {
    status.as_str()
}

fn gate_status_to_str(status: GateStatus) -> &'static str {
    match status {
        GateStatus::Pending => "PENDING",
        GateStatus::Passed => "PASSED",
        GateStatus::Warning => "WARNING",
        GateStatus::Failed => "FAILED",
    }
}

fn str_to_run_status(value: &str) -> Result<RunStatus, RunStoreError> {
    match value {
        "PENDING" => Ok(RunStatus::Pending),
        "RUNNING" => Ok(RunStatus::Running),
        "SUCCEEDED" => Ok(RunStatus::Succeeded),
        "FAILED" => Ok(RunStatus::Failed),
        "CANCELLED" => Ok(RunStatus::Cancelled),
        _ => Err(RunStoreError::InvalidEnumValue {
            field: "runs.status",
            value: value.into(),
        }),
    }
}

fn str_to_node_status(value: &str) -> Result<NodeExecutionStatus, RunStoreError> {
    match value {
        "PENDING" => Ok(NodeExecutionStatus::Pending),
        "READY" => Ok(NodeExecutionStatus::Ready),
        "RUNNING" => Ok(NodeExecutionStatus::Running),
        "SUCCEEDED" => Ok(NodeExecutionStatus::Succeeded),
        "FAILED" => Ok(NodeExecutionStatus::Failed),
        "SKIPPED" => Ok(NodeExecutionStatus::Skipped),
        "CANCELLED" => Ok(NodeExecutionStatus::Cancelled),
        _ => Err(RunStoreError::InvalidEnumValue {
            field: "node_run_state.status",
            value: value.into(),
        }),
    }
}

fn str_to_gate_status(value: &str) -> Result<GateStatus, RunStoreError> {
    match value {
        "PENDING" => Ok(GateStatus::Pending),
        "PASSED" => Ok(GateStatus::Passed),
        "WARNING" => Ok(GateStatus::Warning),
        "FAILED" => Ok(GateStatus::Failed),
        _ => Err(RunStoreError::InvalidEnumValue {
            field: "gate_run_state.status",
            value: value.into(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_store_persists_and_loads_full_run_snapshot() {
        let mut store = SqliteRunStore::in_memory().unwrap();
        let snapshot = sample_snapshot();

        store.save_run_snapshot(&snapshot).unwrap();
        let loaded = store.load_run_snapshot(&snapshot.run.id).unwrap();

        assert_eq!(loaded, snapshot);
    }

    #[test]
    fn repeated_writes_update_run_state_without_touching_graph_structure() {
        let mut store = SqliteRunStore::in_memory().unwrap();
        let mut snapshot = sample_snapshot();

        store.save_run_snapshot(&snapshot).unwrap();

        snapshot.run.status = RunStatus::Succeeded;
        snapshot.run.finished_at = Some("2026-04-03T12:30:00Z".into());
        snapshot.node_states[1].status = NodeExecutionStatus::Succeeded;
        snapshot.gate_states[0].status = GateStatus::Passed;
        snapshot.artifacts[0].content_hash = "sha256:updated".into();

        store.save_run_snapshot(&snapshot).unwrap();
        let loaded = store.load_run_snapshot(&snapshot.run.id).unwrap();

        assert_eq!(loaded, snapshot);
    }

    fn sample_snapshot() -> RunSnapshot {
        RunSnapshot {
            run: PipelineRun {
                id: RunId("run-001".into()),
                pipeline_name: "python-to-go".into(),
                status: RunStatus::Running,
                started_at: Some("2026-04-03T12:00:00Z".into()),
                finished_at: None,
                root_node_id: Some(NodeId("node.discovery".into())),
            },
            node_states: vec![
                NodeRunState {
                    node_id: NodeId("node.discovery".into()),
                    status: NodeExecutionStatus::Succeeded,
                    output_artifact_id: Some(ArtifactId("artifact.discovery".into())),
                    output_hash: Some("sha256:discovery".into()),
                },
                NodeRunState {
                    node_id: NodeId("node.mapping".into()),
                    status: NodeExecutionStatus::Running,
                    output_artifact_id: Some(ArtifactId("artifact.mapping".into())),
                    output_hash: Some("sha256:mapping".into()),
                },
            ],
            gate_states: vec![GateRunState {
                gate_id: GateId("gate.restructure".into()),
                status: GateStatus::Warning,
                evidence_artifact_id: Some(ArtifactId("artifact.mapping".into())),
                message: Some("interface mismatch requires review".into()),
            }],
            artifacts: vec![MaterializedArtifact {
                artifact_id: ArtifactId("artifact.mapping".into()),
                storage_uri: "sqlite://runs/run-001/artifacts/mapping.json".into(),
                content_hash: "sha256:mapping".into(),
            }],
        }
    }
}
