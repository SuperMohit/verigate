use serde::{Deserialize, Serialize};

use crate::{OmissionCategory, RegistryEntityKind, TraceLevel};

pub const DISCOVERY_SCHEMA_VERSION: &str = "1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryArtifactMetadata {
    pub schema_version: String,
    pub extractor_version: String,
    pub input_hash: String,
}

impl DiscoveryArtifactMetadata {
    pub fn new(extractor_version: impl Into<String>, input_hash: impl Into<String>) -> Self {
        Self {
            schema_version: DISCOVERY_SCHEMA_VERSION.into(),
            extractor_version: extractor_version.into(),
            input_hash: input_hash.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryArtifactKind {
    FileInventory,
    ClassInventory,
    FunctionInventory,
    EndpointInventory,
    DependencyInventory,
    ErrorPathInventory,
    ConcurrencyInventory,
    SideEffectInventory,
    CrossReferenceIndex,
    RegistrySeed,
    DatabaseInventory,
    DiscoveryManifest,
    SecurityInventory,
}

impl DiscoveryArtifactKind {
    pub fn file_name(self) -> &'static str {
        match self {
            Self::FileInventory => "file_inventory.json",
            Self::ClassInventory => "class_inventory.json",
            Self::FunctionInventory => "function_inventory.json",
            Self::EndpointInventory => "endpoint_inventory.json",
            Self::DependencyInventory => "dependency_inventory.json",
            Self::ErrorPathInventory => "error_path_inventory.json",
            Self::ConcurrencyInventory => "concurrency_inventory.json",
            Self::SideEffectInventory => "side_effect_inventory.json",
            Self::CrossReferenceIndex => "cross_reference_index.json",
            Self::RegistrySeed => "registry_seed.json",
            Self::DatabaseInventory => "database_inventory.json",
            Self::DiscoveryManifest => "discovery_manifest.json",
            Self::SecurityInventory => "security_inventory.json",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceSpan {
    pub file_path: String,
    pub line: u32,
    pub column: u32,
    pub end_line: Option<u32>,
    pub end_column: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FileInventoryRecord {
    pub file_id: String,
    pub path: String,
    pub language: String,
    pub content_hash: String,
    pub is_entrypoint: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClassInventoryRecord {
    pub class_id: String,
    pub qualified_name: String,
    pub span: SourceSpan,
    pub base_types: Vec<String>,
    pub method_ids: Vec<String>,
    pub decorator_names: Vec<String>,
}

impl ClassInventoryRecord {
    fn normalize(&mut self) {
        self.base_types.sort();
        self.method_ids.sort();
        self.decorator_names.sort();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FunctionInventoryRecord {
    pub function_id: String,
    pub qualified_name: String,
    pub span: SourceSpan,
    pub owning_class_id: Option<String>,
    pub is_async: bool,
    pub decorator_names: Vec<String>,
}

impl FunctionInventoryRecord {
    fn normalize(&mut self) {
        self.decorator_names.sort();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EndpointInventoryRecord {
    pub endpoint_id: String,
    pub framework: String,
    pub route_path: String,
    pub http_methods: Vec<String>,
    pub handler_function_id: String,
    pub span: SourceSpan,
}

impl EndpointInventoryRecord {
    fn normalize(&mut self) {
        self.http_methods.sort();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DependencySourceKind {
    Import,
    Requirement,
    Runtime,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DependencyInventoryRecord {
    pub dependency_id: String,
    pub dependency_name: String,
    pub version_spec: Option<String>,
    pub source_kind: DependencySourceKind,
    pub imported_modules: Vec<String>,
}

impl DependencyInventoryRecord {
    fn normalize(&mut self) {
        self.imported_modules.sort();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorPathKind {
    Raise,
    Except,
    Assert,
    ReturnError,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ErrorPathInventoryRecord {
    pub error_path_id: String,
    pub kind: ErrorPathKind,
    pub owning_function_id: Option<String>,
    pub exception_type: Option<String>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConcurrencyKind {
    AsyncFunction,
    Await,
    TaskSpawn,
    ThreadSpawn,
    ProcessSpawn,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ConcurrencyInventoryRecord {
    pub concurrency_id: String,
    pub kind: ConcurrencyKind,
    pub owning_function_id: Option<String>,
    pub target_name: Option<String>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SideEffectKind {
    NetworkCall,
    DatabaseWrite,
    FileWrite,
    QueuePublish,
    MetricEmit,
    LogEmit,
    Notification,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SideEffectInventoryRecord {
    pub side_effect_id: String,
    pub kind: SideEffectKind,
    pub owning_function_id: Option<String>,
    pub target_name: Option<String>,
    pub span: SourceSpan,
}

// ── Database inventory ────────────────────────────────────────────────────────

/// The ORM framework inferred from imports / class declarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OrmFramework {
    SqlAlchemy,
    DjangoOrm,
    Peewee,
    Unknown,
}

/// An ORM model class discovered in the source (e.g. a SQLAlchemy `db.Model` subclass).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DatabaseModelRecord {
    pub model_id: String,
    /// Fully-qualified class name (e.g. `app.models.User`).
    pub qualified_name: String,
    /// Columns / fields declared on the model.
    pub column_names: Vec<String>,
    /// Names of other models referenced via ForeignKey / relationship.
    pub foreign_key_targets: Vec<String>,
    pub orm: OrmFramework,
    pub span: SourceSpan,
}

impl DatabaseModelRecord {
    fn normalize(&mut self) {
        self.column_names.sort();
        self.foreign_key_targets.sort();
    }
}

/// The kind of database interaction at a call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QuerySiteKind {
    /// ORM session / query call (e.g. `db.session.query(...)`, `Model.query.filter(...)`)
    OrmQuery,
    /// Raw SQL string passed to `execute` / `text` / `cursor.execute`
    RawSql,
    /// Bulk-write (insert_many, bulk_save_objects, etc.)
    BulkWrite,
}

/// A database call site (ORM query or raw SQL) in source code.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DatabaseQuerySiteRecord {
    pub query_site_id: String,
    pub kind: QuerySiteKind,
    /// Owning function where the call appears.
    pub owning_function_id: Option<String>,
    /// ORM model or table name involved, if deterministically identifiable.
    pub target_name: Option<String>,
    pub span: SourceSpan,
}

/// The kind of transaction boundary detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransactionBoundaryKind {
    /// `db.session.commit()`
    Commit,
    /// `db.session.rollback()`
    Rollback,
    /// `with db.session.begin():` or `@transactional` decorator
    Begin,
    /// `db.session.flush()`
    Flush,
}

/// A transaction boundary (commit / rollback / begin) in source code.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DatabaseTransactionBoundaryRecord {
    pub boundary_id: String,
    pub kind: TransactionBoundaryKind,
    pub owning_function_id: Option<String>,
    pub span: SourceSpan,
}

/// Canonical database inventory artifact produced by the discovery phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseInventoryArtifact {
    pub metadata: DiscoveryArtifactMetadata,
    pub models: Vec<DatabaseModelRecord>,
    pub query_sites: Vec<DatabaseQuerySiteRecord>,
    pub transaction_boundaries: Vec<DatabaseTransactionBoundaryRecord>,
}

impl DatabaseInventoryArtifact {
    pub fn normalized(mut self) -> Self {
        for model in &mut self.models {
            model.normalize();
        }
        self.models.sort();
        self.query_sites.sort();
        self.transaction_boundaries.sort();
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CrossReferenceRecord {
    pub entity_id: String,
    pub entity_kind: RegistryEntityKind,
    pub trace_level: TraceLevel,
    pub source_name: String,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegistrySeedRecord {
    pub entity_id: String,
    pub source_name: String,
    pub entity_kind: RegistryEntityKind,
    pub trace_level: TraceLevel,
    pub source_location: Option<String>,
    pub omission_categories: Vec<OmissionCategory>,
}

impl RegistrySeedRecord {
    fn normalize(&mut self) {
        self.omission_categories
            .sort_by_key(|category| format!("{:?}", category));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DiscoveryManifestRecord {
    pub artifact_kind: DiscoveryArtifactKind,
    pub file_name: String,
    pub content_hash: String,
    pub record_count: usize,
}

macro_rules! inventory_artifact {
    ($name:ident, $record:ty, $field:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        pub struct $name {
            pub metadata: DiscoveryArtifactMetadata,
            pub $field: Vec<$record>,
        }

        impl $name {
            pub fn normalized(mut self) -> Self {
                self.$field.sort();
                self
            }
        }
    };
}

inventory_artifact!(FileInventoryArtifact, FileInventoryRecord, files);
inventory_artifact!(
    ErrorPathInventoryArtifact,
    ErrorPathInventoryRecord,
    error_paths
);
inventory_artifact!(
    ConcurrencyInventoryArtifact,
    ConcurrencyInventoryRecord,
    concurrency_sites
);
inventory_artifact!(
    SideEffectInventoryArtifact,
    SideEffectInventoryRecord,
    side_effects
);
inventory_artifact!(
    CrossReferenceIndexArtifact,
    CrossReferenceRecord,
    references
);
inventory_artifact!(
    DiscoveryManifestArtifact,
    DiscoveryManifestRecord,
    artifacts
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassInventoryArtifact {
    pub metadata: DiscoveryArtifactMetadata,
    pub classes: Vec<ClassInventoryRecord>,
}

impl ClassInventoryArtifact {
    pub fn normalized(mut self) -> Self {
        for class in &mut self.classes {
            class.normalize();
        }
        self.classes.sort();
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionInventoryArtifact {
    pub metadata: DiscoveryArtifactMetadata,
    pub functions: Vec<FunctionInventoryRecord>,
}

impl FunctionInventoryArtifact {
    pub fn normalized(mut self) -> Self {
        for function in &mut self.functions {
            function.normalize();
        }
        self.functions.sort();
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointInventoryArtifact {
    pub metadata: DiscoveryArtifactMetadata,
    pub endpoints: Vec<EndpointInventoryRecord>,
}

impl EndpointInventoryArtifact {
    pub fn normalized(mut self) -> Self {
        for endpoint in &mut self.endpoints {
            endpoint.normalize();
        }
        self.endpoints.sort();
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyInventoryArtifact {
    pub metadata: DiscoveryArtifactMetadata,
    pub dependencies: Vec<DependencyInventoryRecord>,
}

impl DependencyInventoryArtifact {
    pub fn normalized(mut self) -> Self {
        for dependency in &mut self.dependencies {
            dependency.normalize();
        }
        self.dependencies.sort();
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrySeedArtifact {
    pub metadata: DiscoveryArtifactMetadata,
    pub entities: Vec<RegistrySeedRecord>,
}

impl RegistrySeedArtifact {
    pub fn normalized(mut self) -> Self {
        for entity in &mut self.entities {
            entity.normalize();
        }
        self.entities.sort();
        self
    }
}

// ── Security inventory ────────────────────────────────────────────────────────

/// An endpoint decorated with an auth guard (e.g. `@login_required`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AuthRequirementRecord {
    /// Identifier linking back to the endpoint in `endpoint_inventory`.
    pub endpoint_id: String,
    /// The decorator name that signals an auth requirement (e.g. `login_required`).
    pub auth_decorator: String,
    /// The handler function that carries this decorator.
    pub handler_function_id: String,
    pub span: SourceSpan,
}

/// A possible hardcoded secret detected via static pattern matching.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HardcodedSecretRecord {
    pub secret_id: String,
    /// The LHS name that matched a secret pattern (e.g. `SECRET_KEY`).
    pub lhs_name: String,
    /// Truncated snippet of the RHS value (never the full secret).
    pub rhs_snippet: String,
    pub file_path: String,
    pub line: u32,
}

/// Security-focused discovery artifact produced during the discovery phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityInventoryArtifact {
    pub metadata: DiscoveryArtifactMetadata,
    /// Endpoints that require authentication (carry auth decorators).
    pub auth_requirements: Vec<AuthRequirementRecord>,
    /// Possible hardcoded secrets found via pattern matching.
    pub hardcoded_secrets: Vec<HardcodedSecretRecord>,
    /// Raw SQL call sites where string concatenation or `%`-formatting was detected
    /// (potential SQL injection vectors).
    pub unparameterized_sql_sites: Vec<String>,
}

impl SecurityInventoryArtifact {
    pub fn normalized(mut self) -> Self {
        self.auth_requirements.sort();
        self.hardcoded_secrets.sort();
        self.unparameterized_sql_sites.sort();
        self
    }
}

// ── Static analysis types ─────────────────────────────────────────────────────

/// Severity level for a static analysis finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FindingSeverity {
    Info,
    Warning,
    Medium,
    High,
    Critical,
}

impl FindingSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Medium => "MEDIUM",
            Self::High => "HIGH",
            Self::Critical => "CRITICAL",
        }
    }
}

/// A single finding from a static analysis tool.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StaticAnalysisFinding {
    /// Tool-specific rule ID (e.g. `B105`, `SA1000`).
    pub rule: String,
    pub message: String,
    pub severity: FindingSeverity,
    pub file_path: Option<String>,
    pub line: Option<u32>,
}

/// Aggregated output from a single static analysis tool invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaticAnalysisReport {
    /// Tool name (e.g. `bandit`, `mypy`, `gosec`, `staticcheck`, `errcheck`).
    pub tool: String,
    /// Whether the tool ran to completion without a process error.
    pub success: bool,
    pub findings: Vec<StaticAnalysisFinding>,
    /// Type coverage percentage reported by mypy (0–100), if applicable.
    pub type_coverage_pct: Option<u32>,
}

impl StaticAnalysisReport {
    pub fn blocking_findings(&self, threshold: FindingSeverity) -> Vec<&StaticAnalysisFinding> {
        self.findings
            .iter()
            .filter(|f| f.severity >= threshold)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_artifact_kind_matches_canonical_file_names() {
        assert_eq!(
            DiscoveryArtifactKind::FileInventory.file_name(),
            "file_inventory.json"
        );
        assert_eq!(
            DiscoveryArtifactKind::DiscoveryManifest.file_name(),
            "discovery_manifest.json"
        );
    }

    #[test]
    fn discovery_metadata_defaults_to_current_schema_version() {
        let metadata = DiscoveryArtifactMetadata::new("py-ast@1.0.0", "sha256:repo");

        assert_eq!(metadata.schema_version, DISCOVERY_SCHEMA_VERSION);
        assert_eq!(metadata.extractor_version, "py-ast@1.0.0");
        assert_eq!(metadata.input_hash, "sha256:repo");
    }

    #[test]
    fn file_inventory_normalization_sorts_records_deterministically() {
        let artifact = FileInventoryArtifact {
            metadata: DiscoveryArtifactMetadata::new("extractor", "sha256:1"),
            files: vec![
                FileInventoryRecord {
                    file_id: "file.z".into(),
                    path: "src/z.py".into(),
                    language: "python".into(),
                    content_hash: "sha256:z".into(),
                    is_entrypoint: false,
                },
                FileInventoryRecord {
                    file_id: "file.a".into(),
                    path: "src/a.py".into(),
                    language: "python".into(),
                    content_hash: "sha256:a".into(),
                    is_entrypoint: true,
                },
            ],
        }
        .normalized();

        assert_eq!(artifact.files[0].path, "src/a.py");
        assert_eq!(artifact.files[1].path, "src/z.py");
    }

    #[test]
    fn function_inventory_normalization_sorts_nested_decorators() {
        let artifact = FunctionInventoryArtifact {
            metadata: DiscoveryArtifactMetadata::new("extractor", "sha256:1"),
            functions: vec![FunctionInventoryRecord {
                function_id: "fn.create_user".into(),
                qualified_name: "handlers.create_user".into(),
                span: SourceSpan {
                    file_path: "handlers.py".into(),
                    line: 10,
                    column: 1,
                    end_line: Some(18),
                    end_column: Some(1),
                },
                owning_class_id: None,
                is_async: true,
                decorator_names: vec!["login_required".into(), "app.post".into()],
            }],
        }
        .normalized();

        assert_eq!(
            artifact.functions[0].decorator_names,
            vec!["app.post", "login_required"]
        );
    }

    #[test]
    fn registry_seed_round_trips_through_json() {
        let artifact = RegistrySeedArtifact {
            metadata: DiscoveryArtifactMetadata::new("extractor", "sha256:registry"),
            entities: vec![RegistrySeedRecord {
                entity_id: "entity.endpoint.users.create".into(),
                source_name: "POST /users".into(),
                entity_kind: RegistryEntityKind::Endpoint,
                trace_level: TraceLevel::Endpoint,
                source_location: Some("api/users.py:44".into()),
                omission_categories: vec![
                    OmissionCategory::Middleware,
                    OmissionCategory::ImplicitBehavior,
                ],
            }],
        }
        .normalized();

        let json = serde_json::to_string(&artifact).unwrap();
        let decoded: RegistrySeedArtifact = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, artifact);
        assert!(json.contains("\"trace_level\":\"ENDPOINT\""));
    }

    #[test]
    fn discovery_manifest_round_trips_through_json() {
        let artifact = DiscoveryManifestArtifact {
            metadata: DiscoveryArtifactMetadata::new("extractor", "sha256:manifest"),
            artifacts: vec![
                DiscoveryManifestRecord {
                    artifact_kind: DiscoveryArtifactKind::ClassInventory,
                    file_name: DiscoveryArtifactKind::ClassInventory.file_name().into(),
                    content_hash: "sha256:classes".into(),
                    record_count: 4,
                },
                DiscoveryManifestRecord {
                    artifact_kind: DiscoveryArtifactKind::FileInventory,
                    file_name: DiscoveryArtifactKind::FileInventory.file_name().into(),
                    content_hash: "sha256:files".into(),
                    record_count: 12,
                },
            ],
        }
        .normalized();

        let json = serde_json::to_string(&artifact).unwrap();
        let decoded: DiscoveryManifestArtifact = serde_json::from_str(&json).unwrap();

        assert_eq!(
            decoded.artifacts[0].artifact_kind,
            DiscoveryArtifactKind::FileInventory
        );
        assert_eq!(decoded, artifact);
    }

    #[test]
    fn database_inventory_kind_has_correct_file_name() {
        assert_eq!(
            DiscoveryArtifactKind::DatabaseInventory.file_name(),
            "database_inventory.json"
        );
    }

    #[test]
    fn database_inventory_artifact_round_trips_through_json() {
        let artifact = DatabaseInventoryArtifact {
            metadata: DiscoveryArtifactMetadata::new("py-ast@1.0.0", "sha256:db"),
            models: vec![DatabaseModelRecord {
                model_id: "model:app.models.User".into(),
                qualified_name: "app.models.User".into(),
                column_names: vec!["email".into(), "id".into()],
                foreign_key_targets: vec!["app.models.Role".into()],
                orm: OrmFramework::SqlAlchemy,
                span: SourceSpan {
                    file_path: "app/models.py".into(),
                    line: 10,
                    column: 0,
                    end_line: Some(25),
                    end_column: Some(0),
                },
            }],
            query_sites: vec![DatabaseQuerySiteRecord {
                query_site_id: "qsite:app.views.get_user:1".into(),
                kind: QuerySiteKind::OrmQuery,
                owning_function_id: Some("fn:app.views.get_user".into()),
                target_name: Some("User".into()),
                span: SourceSpan {
                    file_path: "app/views.py".into(),
                    line: 42,
                    column: 4,
                    end_line: None,
                    end_column: None,
                },
            }],
            transaction_boundaries: vec![DatabaseTransactionBoundaryRecord {
                boundary_id: "txn:app.views.create_user:1".into(),
                kind: TransactionBoundaryKind::Commit,
                owning_function_id: Some("fn:app.views.create_user".into()),
                span: SourceSpan {
                    file_path: "app/views.py".into(),
                    line: 60,
                    column: 4,
                    end_line: None,
                    end_column: None,
                },
            }],
        }
        .normalized();

        let json = serde_json::to_string(&artifact).unwrap();
        let decoded: DatabaseInventoryArtifact = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded, artifact);
        assert!(json.contains("\"SQL_ALCHEMY\""));
        assert!(json.contains("\"ORM_QUERY\""));
        assert!(json.contains("\"COMMIT\""));
    }
}
