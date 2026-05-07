use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tree_sitter::{Node, Parser};
use verigate_core::{
    AuthRequirementRecord, ClassInventoryArtifact, ClassInventoryRecord,
    ConcurrencyInventoryArtifact, ConcurrencyInventoryRecord, ConcurrencyKind,
    CoverageRegistrySnapshot, CrossReferenceIndexArtifact, CrossReferenceRecord,
    DatabaseInventoryArtifact, DatabaseModelRecord, DatabaseQuerySiteRecord,
    DatabaseTransactionBoundaryRecord, DiscoveryArtifactMetadata, EndpointInventoryArtifact,
    EndpointInventoryRecord, ErrorPathInventoryArtifact, ErrorPathInventoryRecord, ErrorPathKind,
    FileInventoryArtifact, FileInventoryRecord, FunctionInventoryArtifact,
    FunctionInventoryRecord, HardcodedSecretRecord, OmissionCategory, OrmFramework,
    PythonDependencyArtifact, PythonDependencyRecord, PythonImportRecord, QuerySiteKind,
    RegistryEntity, RegistryEntityId, RegistryEntityKind, RegistryPhase, RegistrySeedArtifact,
    RegistrySeedRecord, RegistryStatus, SecurityInventoryArtifact, SideEffectInventoryArtifact,
    SourceSpan, TraceLevel, TransactionBoundaryKind,
};

/// Deterministic configuration for Python file enumeration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonFileEnumerationInput {
    pub root_dir: PathBuf,
    pub extractor_version: String,
    pub input_hash: String,
}

/// Filesystem-level failures from Python source discovery.
#[derive(Debug)]
pub enum PythonFileEnumerationError {
    InvalidRoot { path: PathBuf },
    Io(std::io::Error),
    StripPrefix { path: PathBuf, root_dir: PathBuf },
}

impl std::fmt::Display for PythonFileEnumerationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRoot { path } => {
                write!(
                    f,
                    "python file enumeration root does not exist: {}",
                    path.display()
                )
            }
            Self::Io(error) => write!(f, "python file enumeration failed: {}", error),
            Self::StripPrefix { path, root_dir } => write!(
                f,
                "enumerated path '{}' is not under root '{}'",
                path.display(),
                root_dir.display()
            ),
        }
    }
}

impl std::error::Error for PythonFileEnumerationError {}

impl From<std::io::Error> for PythonFileEnumerationError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Deterministic recursive Python source enumerator.
#[derive(Debug, Default)]
pub struct PythonFileEnumerator;

impl PythonFileEnumerator {
    pub fn enumerate(
        input: &PythonFileEnumerationInput,
    ) -> Result<FileInventoryArtifact, PythonFileEnumerationError> {
        if !input.root_dir.exists() {
            return Err(PythonFileEnumerationError::InvalidRoot {
                path: input.root_dir.clone(),
            });
        }

        let mut paths = Vec::new();
        collect_python_files(&input.root_dir, &mut paths)?;
        paths.sort();

        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let relative_path = path.strip_prefix(&input.root_dir).map_err(|_| {
                PythonFileEnumerationError::StripPrefix {
                    path: path.clone(),
                    root_dir: input.root_dir.clone(),
                }
            })?;
            let relative_path = normalize_relative_path(relative_path);
            let content = fs::read(&path)?;

            files.push(FileInventoryRecord {
                file_id: format!("file:{}", relative_path),
                path: relative_path.clone(),
                language: "python".into(),
                content_hash: format!("sha256:{}", hex_sha256(&content)),
                is_entrypoint: is_entrypoint(&relative_path),
            });
        }

        Ok(FileInventoryArtifact {
            metadata: DiscoveryArtifactMetadata::new(
                input.extractor_version.clone(),
                input.input_hash.clone(),
            ),
            files,
        }
        .normalized())
    }
}

/// Inputs for tree-sitter based Python AST extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonAstExtractionInput {
    pub root_dir: PathBuf,
    pub file_inventory: FileInventoryArtifact,
    pub extractor_version: String,
    pub input_hash: String,
}

/// Extra extractor findings that do not yet map to a standalone canonical artifact.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImplicitBehaviorInventory {
    pub middleware_function_ids: Vec<String>,
    pub background_job_function_ids: Vec<String>,
    pub decorated_function_ids: Vec<String>,
}

/// Combined discovery output for Python AST extraction nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonAstExtractionOutput {
    pub class_inventory: ClassInventoryArtifact,
    pub function_inventory: FunctionInventoryArtifact,
    pub endpoint_inventory: EndpointInventoryArtifact,
    pub error_path_inventory: ErrorPathInventoryArtifact,
    pub concurrency_inventory: ConcurrencyInventoryArtifact,
    pub implicit_behavior_inventory: ImplicitBehaviorInventory,
    pub database_inventory: DatabaseInventoryArtifact,
    pub security_inventory: SecurityInventoryArtifact,
}

/// Inputs for canonical cross-reference index construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossReferenceIndexInput {
    pub class_inventory: ClassInventoryArtifact,
    pub function_inventory: FunctionInventoryArtifact,
    pub endpoint_inventory: EndpointInventoryArtifact,
    pub extractor_version: String,
    pub input_hash: String,
}

/// Cross-reference index construction failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrossReferenceIndexError {
    MissingSpan { entity_id: String },
}

impl std::fmt::Display for CrossReferenceIndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingSpan { entity_id } => {
                write!(
                    f,
                    "cross-reference entity '{}' is missing a concrete source location",
                    entity_id
                )
            }
        }
    }
}

impl std::error::Error for CrossReferenceIndexError {}

/// Deterministic cross-reference index builder from canonical discovery artifacts.
#[derive(Debug, Default)]
pub struct CrossReferenceIndexBuilder;

impl CrossReferenceIndexBuilder {
    pub fn build(
        input: &CrossReferenceIndexInput,
    ) -> Result<CrossReferenceIndexArtifact, CrossReferenceIndexError> {
        let mut references = Vec::new();

        for class in &input.class_inventory.classes {
            ensure_concrete_span(&class.class_id, &class.span)?;
            references.push(CrossReferenceRecord {
                entity_id: class.class_id.clone(),
                entity_kind: RegistryEntityKind::Type,
                trace_level: TraceLevel::Type,
                source_name: class.qualified_name.clone(),
                span: class.span.clone(),
            });
        }

        for function in &input.function_inventory.functions {
            ensure_concrete_span(&function.function_id, &function.span)?;
            references.push(CrossReferenceRecord {
                entity_id: function.function_id.clone(),
                entity_kind: RegistryEntityKind::Function,
                trace_level: TraceLevel::Function,
                source_name: function.qualified_name.clone(),
                span: function.span.clone(),
            });
        }

        for endpoint in &input.endpoint_inventory.endpoints {
            ensure_concrete_span(&endpoint.endpoint_id, &endpoint.span)?;
            references.push(CrossReferenceRecord {
                entity_id: endpoint.endpoint_id.clone(),
                entity_kind: RegistryEntityKind::Endpoint,
                trace_level: TraceLevel::Endpoint,
                source_name: format!(
                    "{} {}",
                    endpoint.http_methods.join("|"),
                    endpoint.route_path
                ),
                span: endpoint.span.clone(),
            });
        }

        Ok(CrossReferenceIndexArtifact {
            metadata: DiscoveryArtifactMetadata::new(
                input.extractor_version.clone(),
                input.input_hash.clone(),
            ),
            references,
        }
        .normalized())
    }
}

/// Inputs for registry seed generation from canonical discovery artifacts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrySeedInput {
    pub file_inventory: FileInventoryArtifact,
    pub cross_reference_index: CrossReferenceIndexArtifact,
    pub extractor_version: String,
    pub input_hash: String,
}

/// Deterministic registry seed generation failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrySeedError {
    MissingModulePath { file_id: String },
    MissingSourceName { entity_id: String },
}

impl std::fmt::Display for RegistrySeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingModulePath { file_id } => {
                write!(
                    f,
                    "registry seed file '{}' is missing a canonical path",
                    file_id
                )
            }
            Self::MissingSourceName { entity_id } => {
                write!(
                    f,
                    "registry seed entity '{}' is missing a source name",
                    entity_id
                )
            }
        }
    }
}

impl std::error::Error for RegistrySeedError {}

/// Deterministic projection from discovery artifacts into registry seed rows.
#[derive(Debug, Default)]
pub struct RegistrySeedBuilder;

impl RegistrySeedBuilder {
    pub fn build(input: &RegistrySeedInput) -> Result<RegistrySeedArtifact, RegistrySeedError> {
        let mut entities = Vec::new();

        for file in &input.file_inventory.files {
            if file.path.trim().is_empty() {
                return Err(RegistrySeedError::MissingModulePath {
                    file_id: file.file_id.clone(),
                });
            }

            entities.push(RegistrySeedRecord {
                entity_id: format!("entity.module.{}", module_id_fragment(&file.path)),
                source_name: file.path.clone(),
                entity_kind: RegistryEntityKind::Module,
                trace_level: TraceLevel::Module,
                source_location: Some(file.path.clone()),
                omission_categories: vec![],
            });
        }

        for reference in &input.cross_reference_index.references {
            if reference.source_name.trim().is_empty() {
                return Err(RegistrySeedError::MissingSourceName {
                    entity_id: reference.entity_id.clone(),
                });
            }

            entities.push(RegistrySeedRecord {
                entity_id: normalize_registry_entity_id(&reference.entity_id),
                source_name: reference.source_name.clone(),
                entity_kind: reference.entity_kind,
                trace_level: reference.trace_level,
                source_location: Some(format_source_location(&reference.span)),
                omission_categories: vec![],
            });
        }

        Ok(RegistrySeedArtifact {
            metadata: DiscoveryArtifactMetadata::new(
                input.extractor_version.clone(),
                input.input_hash.clone(),
            ),
            entities,
        }
        .normalized())
    }
}

/// Initializes the discovery-phase registry snapshot from a registry seed.
#[derive(Debug, Default)]
pub struct CoverageRegistryInitializer;

impl CoverageRegistryInitializer {
    pub fn initialize(seed: &RegistrySeedArtifact) -> CoverageRegistrySnapshot {
        CoverageRegistrySnapshot {
            entities: seed
                .entities
                .iter()
                .map(|entity| RegistryEntity {
                    id: RegistryEntityId(entity.entity_id.clone()),
                    source_name: entity.source_name.clone(),
                    kind: entity.entity_kind,
                    trace_level: entity.trace_level,
                    phase: RegistryPhase::Discovery,
                    status: RegistryStatus::Pending,
                    source_location: entity.source_location.clone(),
                    omission_categories: entity.omission_categories.clone(),
                })
                .collect(),
            mappings: vec![],
            exclusions: vec![],
            trace_links: vec![],
            transition_records: vec![],
        }
    }
}

/// Inputs for dangerous omission category enrichment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DangerousOmissionInput {
    pub registry_seed: RegistrySeedArtifact,
    pub error_path_inventory: ErrorPathInventoryArtifact,
    pub implicit_behavior_inventory: ImplicitBehaviorInventory,
    pub side_effect_inventory: Option<SideEffectInventoryArtifact>,
}

/// Detects omission-prone categories from discovery outputs and annotates registry seed rows.
#[derive(Debug, Default)]
pub struct DangerousOmissionClassifier;

impl DangerousOmissionClassifier {
    pub fn classify(input: &DangerousOmissionInput) -> RegistrySeedArtifact {
        let error_handler_function_ids: std::collections::BTreeSet<String> = input
            .error_path_inventory
            .error_paths
            .iter()
            .filter_map(|error_path| error_path.owning_function_id.clone())
            .collect();
        let middleware_function_ids: std::collections::BTreeSet<String> = input
            .implicit_behavior_inventory
            .middleware_function_ids
            .iter()
            .cloned()
            .collect();
        let background_job_function_ids: std::collections::BTreeSet<String> = input
            .implicit_behavior_inventory
            .background_job_function_ids
            .iter()
            .cloned()
            .collect();
        let implicit_behavior_function_ids: std::collections::BTreeSet<String> = input
            .implicit_behavior_inventory
            .decorated_function_ids
            .iter()
            .cloned()
            .collect();
        let side_effect_function_ids: std::collections::BTreeSet<String> = input
            .side_effect_inventory
            .as_ref()
            .map(|artifact| {
                artifact
                    .side_effects
                    .iter()
                    .filter_map(|side_effect| side_effect.owning_function_id.clone())
                    .collect()
            })
            .unwrap_or_default();

        RegistrySeedArtifact {
            metadata: input.registry_seed.metadata.clone(),
            entities: input
                .registry_seed
                .entities
                .iter()
                .cloned()
                .map(|mut entity| {
                    if let Some(function_id) = registry_seed_entity_to_function_id(&entity) {
                        if middleware_function_ids.contains(&function_id) {
                            entity
                                .omission_categories
                                .push(OmissionCategory::Middleware);
                        }
                        if background_job_function_ids.contains(&function_id) {
                            entity
                                .omission_categories
                                .push(OmissionCategory::BackgroundJob);
                        }
                        if implicit_behavior_function_ids.contains(&function_id) {
                            entity
                                .omission_categories
                                .push(OmissionCategory::ImplicitBehavior);
                        }
                        if error_handler_function_ids.contains(&function_id) {
                            entity
                                .omission_categories
                                .push(OmissionCategory::ErrorHandler);
                        }
                        if side_effect_function_ids.contains(&function_id) {
                            entity
                                .omission_categories
                                .push(OmissionCategory::SideEffect);
                        }
                    }

                    entity
                })
                .collect(),
        }
        .normalized()
    }
}

/// AST extraction failures.
#[derive(Debug)]
pub enum PythonAstExtractionError {
    ParserInitialization,
    ParseFailed { file_path: String },
    RootHasErrors { file_path: String },
    InvalidUtf8 { file_path: String },
    Io(std::io::Error),
}

impl std::fmt::Display for PythonAstExtractionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ParserInitialization => {
                write!(f, "failed to initialize tree-sitter Python parser")
            }
            Self::ParseFailed { file_path } => {
                write!(f, "tree-sitter could not parse '{}'", file_path)
            }
            Self::RootHasErrors { file_path } => {
                write!(f, "tree-sitter reported syntax errors for '{}'", file_path)
            }
            Self::InvalidUtf8 { file_path } => write!(f, "file '{}' is not valid UTF-8", file_path),
            Self::Io(error) => write!(f, "python AST extraction failed: {}", error),
        }
    }
}

impl std::error::Error for PythonAstExtractionError {}

impl From<std::io::Error> for PythonAstExtractionError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Deterministic tree-sitter based Python extractor.
#[derive(Debug, Default)]
pub struct PythonAstExtractor;

impl PythonAstExtractor {
    pub fn extract(
        input: &PythonAstExtractionInput,
    ) -> Result<PythonAstExtractionOutput, PythonAstExtractionError> {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_python::LANGUAGE.into())
            .map_err(|_| PythonAstExtractionError::ParserInitialization)?;

        let metadata = DiscoveryArtifactMetadata::new(
            input.extractor_version.clone(),
            input.input_hash.clone(),
        );
        let mut state = ExtractionState::default();

        for file in &input.file_inventory.files {
            let path = input.root_dir.join(&file.path);
            let source_bytes = fs::read(&path)?;
            let source = std::str::from_utf8(&source_bytes).map_err(|_| {
                PythonAstExtractionError::InvalidUtf8 {
                    file_path: file.path.clone(),
                }
            })?;
            let tree = parser.parse(source, None).ok_or_else(|| {
                PythonAstExtractionError::ParseFailed {
                    file_path: file.path.clone(),
                }
            })?;
            if tree.root_node().has_error() {
                return Err(PythonAstExtractionError::RootHasErrors {
                    file_path: file.path.clone(),
                });
            }

            let module_name = module_name_for_path(&file.path);
            let mut walker = AstWalker {
                file_path: &file.path,
                source,
                module_name: &module_name,
                state: &mut state,
            };
            walker.walk_module(tree.root_node());
        }

        Ok(PythonAstExtractionOutput {
            class_inventory: ClassInventoryArtifact {
                metadata: metadata.clone(),
                classes: state.classes,
            }
            .normalized(),
            function_inventory: FunctionInventoryArtifact {
                metadata: metadata.clone(),
                functions: state.functions,
            }
            .normalized(),
            endpoint_inventory: EndpointInventoryArtifact {
                metadata: metadata.clone(),
                endpoints: state.endpoints,
            }
            .normalized(),
            error_path_inventory: ErrorPathInventoryArtifact {
                metadata: metadata.clone(),
                error_paths: state.error_paths,
            }
            .normalized(),
            concurrency_inventory: ConcurrencyInventoryArtifact {
                metadata: metadata.clone(),
                concurrency_sites: state.concurrency_sites,
            }
            .normalized(),
            implicit_behavior_inventory: state.implicit_behavior.normalized(),
            database_inventory: DatabaseInventoryArtifact {
                metadata: metadata.clone(),
                models: state.database_models,
                query_sites: state.query_sites,
                transaction_boundaries: state.transaction_boundaries,
            }
            .normalized(),
            security_inventory: SecurityInventoryArtifact {
                metadata,
                auth_requirements: state.auth_requirements,
                hardcoded_secrets: state.hardcoded_secrets,
                unparameterized_sql_sites: state.unparameterized_sql_sites,
            }
            .normalized(),
        })
    }
}

const SKIP_DIRS: &[&str] = &[
    "__pycache__",
    ".git",
    "tests",
    "test",
    "docs",
    "site-packages",
    ".venv",
    "venv",
    "env",
    "build",
    "dist",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
];

fn collect_python_files(
    dir: &Path,
    output: &mut Vec<PathBuf>,
) -> Result<(), PythonFileEnumerationError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();

    for path in entries {
        if path.is_dir() {
            let dir_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if SKIP_DIRS.iter().any(|s| *s == dir_name) {
                continue;
            }
            collect_python_files(&path, output)?;
            continue;
        }

        let is_python = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.eq_ignore_ascii_case("py"))
            .unwrap_or(false);

        if is_python {
            output.push(path);
        }
    }

    Ok(())
}

fn normalize_relative_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn ensure_concrete_span(
    entity_id: &str,
    span: &SourceSpan,
) -> Result<(), CrossReferenceIndexError> {
    if span.file_path.trim().is_empty() || span.line == 0 || span.column == 0 {
        return Err(CrossReferenceIndexError::MissingSpan {
            entity_id: entity_id.to_owned(),
        });
    }

    Ok(())
}

fn module_id_fragment(path: &str) -> String {
    path.trim_end_matches(".py")
        .replace('/', ".")
        .replace('-', "_")
}

fn normalize_registry_entity_id(entity_id: &str) -> String {
    entity_id.replace(':', ".")
}

fn format_source_location(span: &SourceSpan) -> String {
    format!("{}:{}:{}", span.file_path, span.line, span.column)
}

fn registry_seed_entity_to_function_id(entity: &RegistrySeedRecord) -> Option<String> {
    if entity.entity_kind == RegistryEntityKind::Function
        && entity.entity_id.starts_with("entity.function.")
    {
        Some(
            entity
                .entity_id
                .replacen("entity.function.", "function:", 1),
        )
    } else {
        None
    }
}

fn is_entrypoint(relative_path: &str) -> bool {
    matches!(
        Path::new(relative_path)
            .file_name()
            .and_then(|name| name.to_str()),
        Some("main.py" | "manage.py" | "wsgi.py" | "asgi.py" | "celery.py" | "__main__.py")
    )
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{:02x}", byte));
    }
    hex
}

#[derive(Default)]
struct ExtractionState {
    classes: Vec<ClassInventoryRecord>,
    functions: Vec<FunctionInventoryRecord>,
    endpoints: Vec<EndpointInventoryRecord>,
    error_paths: Vec<ErrorPathInventoryRecord>,
    concurrency_sites: Vec<ConcurrencyInventoryRecord>,
    implicit_behavior: ImplicitBehaviorInventory,
    database_models: Vec<DatabaseModelRecord>,
    query_sites: Vec<DatabaseQuerySiteRecord>,
    transaction_boundaries: Vec<DatabaseTransactionBoundaryRecord>,
    auth_requirements: Vec<AuthRequirementRecord>,
    hardcoded_secrets: Vec<HardcodedSecretRecord>,
    unparameterized_sql_sites: Vec<String>,
}

struct AstWalker<'a> {
    file_path: &'a str,
    source: &'a str,
    module_name: &'a str,
    state: &'a mut ExtractionState,
}

impl<'a> AstWalker<'a> {
    fn walk_module(&mut self, root: Node<'_>) {
        let mut cursor = root.walk();
        for child in root.named_children(&mut cursor) {
            self.walk_statement(child, None);
        }
    }

    fn walk_statement(&mut self, node: Node<'_>, owning_class_id: Option<&str>) {
        match node.kind() {
            "class_definition" => self.extract_class(node),
            "function_definition" | "decorated_definition" => {
                self.extract_function_like(node, owning_class_id, false)
            }
            // Task 3: also scan module/class-level assignments for hardcoded secrets.
            "assignment" | "augmented_assignment" => {
                if let (Some(lhs), Some(rhs)) = (
                    child_text_by_field(node, "left", self.source),
                    child_text_by_field(node, "right", self.source),
                ) {
                    let lhs_upper = lhs.to_ascii_uppercase();
                    let is_secret_name =
                        SECRET_PATTERNS.iter().any(|pat| lhs_upper.contains(pat));
                    let is_string_literal = rhs.starts_with('"')
                        || rhs.starts_with('\'')
                        || rhs.starts_with("b\"")
                        || rhs.starts_with("b'");
                    let is_env_read = rhs.contains("os.environ")
                        || rhs.contains("os.getenv")
                        || rhs.contains("environ.get");
                    if is_secret_name && is_string_literal && !is_env_read {
                        let snippet = rhs.chars().take(20).collect::<String>();
                        self.state.hardcoded_secrets.push(HardcodedSecretRecord {
                            secret_id: format!(
                                "secret:{}:{}",
                                self.file_path,
                                node.start_position().row + 1
                            ),
                            lhs_name: lhs,
                            rhs_snippet: format!("{}…", snippet),
                            file_path: self.file_path.to_owned(),
                            line: node.start_position().row as u32 + 1,
                        });
                    }
                }
                self.walk_nested(node, owning_class_id);
            }
            _ => self.walk_nested(node, owning_class_id),
        }
    }

    fn walk_nested(&mut self, node: Node<'_>, owning_class_id: Option<&str>) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.walk_statement(child, owning_class_id);
        }
    }

    fn extract_class(&mut self, node: Node<'_>) {
        let definition = effective_definition(node);
        let name = child_text_by_field(definition, "name", self.source).unwrap_or_default();
        let qualified_name = qualify_name(self.module_name, &name);
        let class_id = format!("class:{}", qualified_name);
        let base_types =
            collect_child_expressions_by_field(definition, "superclasses", self.source);
        let decorator_names = collect_decorator_names(node, self.source);
        let body = definition;

        let mut method_ids = Vec::new();
        let mut cursor = body.walk();
        for child in body.named_children(&mut cursor) {
            if matches!(child.kind(), "function_definition" | "decorated_definition") {
                let method_name = extract_definition_name(child, self.source).unwrap_or_default();
                method_ids.push(format!(
                    "function:{}",
                    qualify_name(self.module_name, &format!("{}.{}", name, method_name))
                ));
                self.extract_function_like(child, Some(&class_id), true);
            } else {
                self.walk_statement(child, Some(&class_id));
            }
        }

        self.state.classes.push(ClassInventoryRecord {
            class_id: class_id.clone(),
            qualified_name: qualified_name.clone(),
            span: to_span(node, self.file_path),
            base_types: base_types.clone(),
            method_ids,
            decorator_names,
        });

        if let Some(orm) = detect_orm_from_bases(&base_types) {
            let (column_names, foreign_key_targets) =
                extract_orm_columns(definition, self.source);
            self.state.database_models.push(DatabaseModelRecord {
                model_id: format!("model:{}", qualified_name),
                qualified_name,
                column_names,
                foreign_key_targets,
                orm,
                span: to_span(node, self.file_path),
            });
        }
    }

    fn extract_function_like(
        &mut self,
        node: Node<'_>,
        owning_class_id: Option<&str>,
        is_method: bool,
    ) {
        let definition = effective_definition(node);
        let name = child_text_by_field(definition, "name", self.source).unwrap_or_default();
        let qualified_name = if let Some(class_id) = owning_class_id {
            let class_name = class_id.rsplit(':').next().unwrap_or(class_id);
            qualify_name(self.module_name, &format!("{}.{}", class_name, name))
        } else {
            qualify_name(self.module_name, &name)
        };
        let function_id = format!("function:{}", qualified_name);
        let decorator_names = collect_decorator_names(node, self.source);
        let is_async = definition.kind() == "function_definition"
            && self
                .source
                .get(definition.start_byte()..definition.end_byte())
                .map(|snippet| snippet.trim_start().starts_with("async def"))
                .unwrap_or(false);

        if is_async {
            self.state.concurrency_sites.push(concurrency_record(
                &function_id,
                ConcurrencyKind::AsyncFunction,
                definition,
                self.file_path,
                None,
            ));
        }

        if !decorator_names.is_empty() {
            self.state
                .implicit_behavior
                .decorated_function_ids
                .push(function_id.clone());
        }
        if decorator_names
            .iter()
            .any(|name| is_middleware_decorator(name))
        {
            self.state
                .implicit_behavior
                .middleware_function_ids
                .push(function_id.clone());
        }
        if decorator_names
            .iter()
            .any(|name| is_background_job_decorator(name))
        {
            self.state
                .implicit_behavior
                .background_job_function_ids
                .push(function_id.clone());
        }

        self.state.functions.push(FunctionInventoryRecord {
            function_id: function_id.clone(),
            qualified_name: qualified_name.clone(),
            span: to_span(node, self.file_path),
            owning_class_id: owning_class_id.map(ToOwned::to_owned),
            is_async,
            decorator_names: decorator_names.clone(),
        });

        for endpoint in derive_endpoints(
            &function_id,
            &decorator_names,
            node,
            self.file_path,
            self.source,
        ) {
            // Task 2: detect auth decorators on endpoint handlers.
            for dec in &decorator_names {
                if is_auth_decorator(dec) {
                    self.state.auth_requirements.push(AuthRequirementRecord {
                        endpoint_id: endpoint.endpoint_id.clone(),
                        auth_decorator: dec.clone(),
                        handler_function_id: function_id.clone(),
                        span: endpoint.span.clone(),
                    });
                }
            }
            self.state.endpoints.push(endpoint);
        }

        self.walk_function_body(definition, &function_id, is_method);
    }

    fn walk_function_body(&mut self, definition: Node<'_>, function_id: &str, _is_method: bool) {
        if let Some(body) = definition.child_by_field_name("body") {
            let mut cursor = body.walk();
            for child in body.named_children(&mut cursor) {
                self.walk_function_body_node(child, function_id);
            }
        }
    }

    fn walk_function_body_node(&mut self, node: Node<'_>, function_id: &str) {
        match node.kind() {
            "raise_statement" => self.state.error_paths.push(ErrorPathInventoryRecord {
                error_path_id: format!(
                    "error:{}:{}:raise",
                    function_id,
                    node.start_position().row + 1
                ),
                kind: ErrorPathKind::Raise,
                owning_function_id: Some(function_id.to_owned()),
                exception_type: first_named_child_text(node, self.source),
                span: to_span(node, self.file_path),
            }),
            "assert_statement" => self.state.error_paths.push(ErrorPathInventoryRecord {
                error_path_id: format!(
                    "error:{}:{}:assert",
                    function_id,
                    node.start_position().row + 1
                ),
                kind: ErrorPathKind::Assert,
                owning_function_id: Some(function_id.to_owned()),
                exception_type: None,
                span: to_span(node, self.file_path),
            }),
            "except_clause" => self.state.error_paths.push(ErrorPathInventoryRecord {
                error_path_id: format!(
                    "error:{}:{}:except",
                    function_id,
                    node.start_position().row + 1
                ),
                kind: ErrorPathKind::Except,
                owning_function_id: Some(function_id.to_owned()),
                exception_type: child_text_by_field(node, "value", self.source)
                    .or_else(|| child_text_by_field(node, "type", self.source)),
                span: to_span(node, self.file_path),
            }),
            "await" => self.state.concurrency_sites.push(concurrency_record(
                function_id,
                ConcurrencyKind::Await,
                node,
                self.file_path,
                first_named_child_text(node, self.source),
            )),
            "assignment" | "augmented_assignment" => {
                // Task 3: detect hardcoded secret candidates.
                // Match: LHS matches SECRET/KEY/PASSWORD/TOKEN/API_KEY and RHS is a string literal.
                if let (Some(lhs), Some(rhs)) = (
                    child_text_by_field(node, "left", self.source),
                    child_text_by_field(node, "right", self.source),
                ) {
                    let lhs_upper = lhs.to_ascii_uppercase();
                    let is_secret_name = SECRET_PATTERNS
                        .iter()
                        .any(|pat| lhs_upper.contains(pat));
                    let is_string_literal = rhs.starts_with('"')
                        || rhs.starts_with('\'')
                        || rhs.starts_with("b\"")
                        || rhs.starts_with("b'");
                    let is_env_read = rhs.contains("os.environ")
                        || rhs.contains("os.getenv")
                        || rhs.contains("environ.get");
                    if is_secret_name && is_string_literal && !is_env_read {
                        let snippet = rhs.chars().take(20).collect::<String>();
                        let secret_id = format!(
                            "secret:{}:{}",
                            self.file_path,
                            node.start_position().row + 1
                        );
                        self.state.hardcoded_secrets.push(HardcodedSecretRecord {
                            secret_id,
                            lhs_name: lhs,
                            rhs_snippet: format!("{}…", snippet),
                            file_path: self.file_path.to_owned(),
                            line: node.start_position().row as u32 + 1,
                        });
                    }
                }
                // Also walk children for nested expressions.
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.walk_function_body_node(child, function_id);
                }
            }
            "call" => {
                self.extract_db_call(node, function_id);
                // Recurse into arguments for nested db calls.
                if let Some(args) = node.child_by_field_name("arguments") {
                    let mut cursor = args.walk();
                    for child in args.named_children(&mut cursor) {
                        self.walk_function_body_node(child, function_id);
                    }
                }
            }
            _ => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.walk_function_body_node(child, function_id);
                }
            }
        }

        if node.kind() == "except_clause" {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                self.walk_function_body_node(child, function_id);
            }
        }
    }

    fn extract_db_call(&mut self, call_node: Node<'_>, function_id: &str) {
        let Some(func_node) = call_node.child_by_field_name("function") else {
            return;
        };
        let func_text = normalize_expression_text(func_node, self.source);
        let lower = func_text.to_ascii_lowercase();

        // Transaction boundary detection.
        if let Some(kind) = db_transaction_boundary_kind(&lower) {
            self.state
                .transaction_boundaries
                .push(DatabaseTransactionBoundaryRecord {
                    boundary_id: format!(
                        "txn:{}:{}:{}",
                        function_id,
                        call_node.start_position().row + 1,
                        txn_kind_tag(kind)
                    ),
                    kind,
                    owning_function_id: Some(function_id.to_owned()),
                    span: to_span(call_node, self.file_path),
                });
            return;
        }

        // Raw SQL detection: `session.execute(text(...))` or `cursor.execute("SELECT ...")`.
        if lower.ends_with(".execute") || lower.ends_with("execute") {
            if let Some(args) = call_node.child_by_field_name("arguments") {
                let first_arg = args
                    .named_children(&mut args.walk())
                    .next()
                    .map(|n| normalize_expression_text(n, self.source))
                    .unwrap_or_default();
                let is_raw = first_arg.starts_with('"')
                    || first_arg.starts_with('\'')
                    || first_arg.to_ascii_lowercase().starts_with("text(")
                    || first_arg.to_ascii_lowercase().starts_with("db.text(");
                if is_raw {
                    // Task 4: flag unparameterized SQL — string concat (`+`) or `%` formatting.
                    let is_unparameterized =
                        first_arg.contains(" + ") || first_arg.contains(" % ");
                    if is_unparameterized {
                        self.state.unparameterized_sql_sites.push(format!(
                            "{}:{}",
                            self.file_path,
                            call_node.start_position().row + 1
                        ));
                    }

                    let target = sql_target_from_raw(&first_arg);
                    self.state.query_sites.push(DatabaseQuerySiteRecord {
                        query_site_id: format!(
                            "qsite:{}:{}:raw_sql",
                            function_id,
                            call_node.start_position().row + 1
                        ),
                        kind: QuerySiteKind::RawSql,
                        owning_function_id: Some(function_id.to_owned()),
                        target_name: target,
                        span: to_span(call_node, self.file_path),
                    });
                    return;
                }
            }
        }

        // ORM query site detection.
        if is_orm_query_call(&lower) {
            let target = orm_target_from_call_text(&func_text);
            self.state.query_sites.push(DatabaseQuerySiteRecord {
                query_site_id: format!(
                    "qsite:{}:{}:orm_query",
                    function_id,
                    call_node.start_position().row + 1
                ),
                kind: QuerySiteKind::OrmQuery,
                owning_function_id: Some(function_id.to_owned()),
                target_name: target,
                span: to_span(call_node, self.file_path),
            });
        }
    }
}

impl ImplicitBehaviorInventory {
    fn normalized(mut self) -> Self {
        self.middleware_function_ids.sort();
        self.background_job_function_ids.sort();
        self.decorated_function_ids.sort();
        self
    }
}

fn module_name_for_path(path: &str) -> String {
    let path = path.trim_end_matches(".py");
    path.split('/')
        .filter(|segment| !segment.is_empty() && *segment != "__init__")
        .collect::<Vec<_>>()
        .join(".")
}

fn qualify_name(module_name: &str, local_name: &str) -> String {
    if module_name.is_empty() {
        local_name.to_owned()
    } else {
        format!("{}.{}", module_name, local_name)
    }
}

fn effective_definition<'a>(node: Node<'a>) -> Node<'a> {
    if node.kind() == "decorated_definition" {
        node.child_by_field_name("definition").unwrap_or(node)
    } else {
        node
    }
}

fn decorated_prefix(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() == "decorated_definition" {
        Some(node)
    } else {
        None
    }
}

fn extract_definition_name(node: Node<'_>, source: &str) -> Option<String> {
    child_text_by_field(effective_definition(node), "name", source)
}

fn collect_decorator_names(node: Node<'_>, source: &str) -> Vec<String> {
    let Some(decorated) = decorated_prefix(node) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let mut cursor = decorated.walk();
    for child in decorated.named_children(&mut cursor) {
        if child.kind() == "decorator" {
            if let Some(name_node) = child.named_child(0) {
                let expression = if name_node.kind() == "call" {
                    name_node
                        .child_by_field_name("function")
                        .unwrap_or(name_node)
                } else {
                    name_node
                };
                names.push(normalize_expression_text(expression, source));
            }
        }
    }
    names.sort();
    names
}

fn collect_child_expressions_by_field(node: Node<'_>, field: &str, source: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut cursor = node.walk();
    for child in node.children_by_field_name(field, &mut cursor) {
        values.push(normalize_expression_text(child, source));
    }
    values.sort();
    values
}

fn derive_endpoints(
    function_id: &str,
    decorator_names: &[String],
    node: Node<'_>,
    file_path: &str,
    source: &str,
) -> Vec<EndpointInventoryRecord> {
    let mut endpoints = Vec::new();
    for decorator_name in decorator_names {
        if let Some((framework, route_path, methods)) =
            endpoint_from_decorator_name(node, decorator_name, source)
        {
            endpoints.push(EndpointInventoryRecord {
                endpoint_id: format!(
                    "endpoint:{}:{}:{}",
                    function_id,
                    methods.join("+"),
                    route_path
                ),
                framework,
                route_path,
                http_methods: methods,
                handler_function_id: function_id.to_owned(),
                span: to_span(node, file_path),
            });
        }
    }
    endpoints
}

fn endpoint_from_decorator_name(
    node: Node<'_>,
    decorator_name: &str,
    source: &str,
) -> Option<(String, String, Vec<String>)> {
    let lower = decorator_name.to_ascii_lowercase();
    let mut methods = Vec::new();
    if lower.ends_with(".get") || lower == "get" {
        methods.push("GET".into());
    } else if lower.ends_with(".post") || lower == "post" {
        methods.push("POST".into());
    } else if lower.ends_with(".put") || lower == "put" {
        methods.push("PUT".into());
    } else if lower.ends_with(".delete") || lower == "delete" {
        methods.push("DELETE".into());
    } else if lower.ends_with(".patch") || lower == "patch" {
        methods.push("PATCH".into());
    } else if lower.ends_with(".route") || lower == "route" {
        methods = methods_from_route_decorator(node, source);
        if methods.is_empty() {
            methods.push("GET".into());
        }
    } else {
        return None;
    }

    let route_path = route_path_from_decorator(node, source)?;
    let framework = if lower.contains("fastapi") || lower.contains("router") {
        "fastapi".into()
    } else if lower.contains("flask") || lower.contains("app") || lower.contains("blueprint") {
        "flask".into()
    } else {
        "python-web".into()
    };

    methods.sort();
    methods.dedup();
    Some((framework, route_path, methods))
}

fn route_path_from_decorator(node: Node<'_>, source: &str) -> Option<String> {
    let decorated = decorated_prefix(node)?;
    let mut cursor = decorated.walk();
    for child in decorated.named_children(&mut cursor) {
        if child.kind() != "decorator" {
            continue;
        }
        if let Some(call) = child
            .named_child(0)
            .filter(|candidate| candidate.kind() == "call")
        {
            if let Some(arguments) = call.child_by_field_name("arguments") {
                let mut argument_cursor = arguments.walk();
                for argument in arguments.named_children(&mut argument_cursor) {
                    if let Some(text) = string_literal_text(argument, source) {
                        return Some(text);
                    }
                }
            }
        }
    }
    None
}

fn methods_from_route_decorator(node: Node<'_>, source: &str) -> Vec<String> {
    let mut methods = Vec::new();
    let Some(decorated) = decorated_prefix(node) else {
        return methods;
    };
    let mut cursor = decorated.walk();
    for child in decorated.named_children(&mut cursor) {
        if child.kind() != "decorator" {
            continue;
        }
        if let Some(call) = child
            .named_child(0)
            .filter(|candidate| candidate.kind() == "call")
        {
            if let Some(arguments) = call.child_by_field_name("arguments") {
                let mut argument_cursor = arguments.walk();
                for argument in arguments.named_children(&mut argument_cursor) {
                    if argument.kind() == "keyword_argument"
                        && child_text_by_field(argument, "name", source).as_deref()
                            == Some("methods")
                    {
                        if let Some(value) = argument.child_by_field_name("value") {
                            methods.extend(string_list_values(value, source));
                        }
                    }
                }
            }
        }
    }
    methods
}

fn string_list_values(node: Node<'_>, source: &str) -> Vec<String> {
    let mut values = Vec::new();
    if node.kind() == "list" || node.kind() == "tuple" {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some(text) = string_literal_text(child, source) {
                values.push(text.to_ascii_uppercase());
            }
        }
    }
    values
}

fn concurrency_record(
    function_id: &str,
    kind: ConcurrencyKind,
    node: Node<'_>,
    file_path: &str,
    target_name: Option<String>,
) -> ConcurrencyInventoryRecord {
    ConcurrencyInventoryRecord {
        concurrency_id: format!(
            "concurrency:{}:{}:{}",
            function_id,
            node.start_position().row + 1,
            kind_tag(kind)
        ),
        kind,
        owning_function_id: Some(function_id.to_owned()),
        target_name,
        span: to_span(node, file_path),
    }
}

fn kind_tag(kind: ConcurrencyKind) -> &'static str {
    match kind {
        ConcurrencyKind::AsyncFunction => "async_function",
        ConcurrencyKind::Await => "await",
        ConcurrencyKind::TaskSpawn => "task_spawn",
        ConcurrencyKind::ThreadSpawn => "thread_spawn",
        ConcurrencyKind::ProcessSpawn => "process_spawn",
    }
}

fn child_text_by_field(node: Node<'_>, field: &str, source: &str) -> Option<String> {
    node.child_by_field_name(field)
        .map(|child| normalize_expression_text(child, source))
}

fn first_named_child_text(node: Node<'_>, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    let first = node
        .named_children(&mut cursor)
        .next()
        .map(|child| normalize_expression_text(child, source));
    first
}

fn normalize_expression_text(node: Node<'_>, source: &str) -> String {
    source
        .get(node.start_byte()..node.end_byte())
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn string_literal_text(node: Node<'_>, source: &str) -> Option<String> {
    let raw = normalize_expression_text(node, source);
    if (raw.starts_with('"') && raw.ends_with('"'))
        || (raw.starts_with('\'') && raw.ends_with('\''))
    {
        Some(raw[1..raw.len().saturating_sub(1)].to_owned())
    } else {
        None
    }
}

fn is_middleware_decorator(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("middleware")
}

fn is_background_job_decorator(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("celery.task")
        || lower.contains("shared_task")
        || lower.contains("background")
        || lower.contains("job")
}

/// Task 2: Returns true when a decorator name signals an authentication requirement.
fn is_auth_decorator(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("login_required")
        || lower.contains("jwt_required")
        || lower.contains("requires_auth")
        || lower.contains("auth_required")
        || lower.contains("permission_required")
        || lower.contains("token_required")
}

/// Task 3: LHS name patterns that indicate a potential secret.
const SECRET_PATTERNS: [&str; 8] = [
    "SECRET", "KEY", "PASSWORD", "TOKEN", "API_KEY", "APIKEY", "PASSWD", "CREDENTIAL",
];

fn to_span(node: Node<'_>, file_path: &str) -> SourceSpan {
    let start = node.start_position();
    let end = node.end_position();
    SourceSpan {
        file_path: file_path.to_owned(),
        line: (start.row + 1) as u32,
        column: (start.column + 1) as u32,
        end_line: Some((end.row + 1) as u32),
        end_column: Some((end.column + 1) as u32),
    }
}

// ── Database ORM detection helpers ───────────────────────────────────────────

/// Returns `Some(OrmFramework)` if any base type matches a known ORM model pattern.
fn detect_orm_from_bases(base_types: &[String]) -> Option<OrmFramework> {
    for base in base_types {
        let lower = base.to_ascii_lowercase();
        if lower.contains("db.model")
            || lower.contains("declarativebase")
            || lower.contains("base")
            || lower == "model"
        {
            return Some(OrmFramework::SqlAlchemy);
        }
        if lower.contains("models.model") || lower.contains("django.db") {
            return Some(OrmFramework::DjangoOrm);
        }
        if lower.contains("peewee") || lower.contains("model") && lower.contains("peewee") {
            return Some(OrmFramework::Peewee);
        }
    }
    None
}

/// Walks the class body to extract column names and FK targets from SQLAlchemy-style declarations.
///
/// Recognises:
/// - `col = db.Column(...)` / `col = Column(...)`
/// - `col = db.relationship('Target', ...)` — `Target` goes into `foreign_key_targets`
/// - `col = db.ForeignKey('table.col')` directly as argument inside Column
fn extract_orm_columns(class_def: Node<'_>, source: &str) -> (Vec<String>, Vec<String>) {
    let mut column_names = Vec::new();
    let mut fk_targets = Vec::new();

    let Some(body) = class_def.child_by_field_name("body") else {
        return (column_names, fk_targets);
    };

    let mut cursor = body.walk();
    for stmt in body.named_children(&mut cursor) {
        // `assignment` or `expression_statement` wrapping an assignment.
        let assignment = if stmt.kind() == "assignment" {
            stmt
        } else if stmt.kind() == "expression_statement" {
            let Some(inner) = stmt
                .named_children(&mut stmt.walk())
                .find(|n| n.kind() == "assignment")
            else {
                continue;
            };
            inner
        } else {
            continue;
        };

        let Some(target) = assignment.child_by_field_name("left") else {
            continue;
        };
        let col_name = normalize_expression_text(target, source);
        // Skip dunder / private class vars.
        if col_name.starts_with('_') || col_name.contains('.') {
            continue;
        }

        let Some(value) = assignment.child_by_field_name("right") else {
            continue;
        };
        let value_text = normalize_expression_text(value, source);
        let value_lower = value_text.to_ascii_lowercase();

        if value_lower.contains("column(") || value_lower.contains("db.column(") {
            column_names.push(col_name);
            // Look for ForeignKey inside the Column call.
            if let Some(fk) = extract_foreign_key_target(&value_text) {
                fk_targets.push(fk);
            }
        } else if value_lower.contains("relationship(") || value_lower.contains("db.relationship(")
        {
            // relationship('ModelName', ...) → FK target.
            if let Some(target_model) = extract_relationship_target(&value_text) {
                fk_targets.push(target_model);
            }
        }
    }

    column_names.sort();
    fk_targets.sort();
    fk_targets.dedup();
    (column_names, fk_targets)
}

/// Extracts the table name from `db.ForeignKey('table.column')` text.
fn extract_foreign_key_target(column_text: &str) -> Option<String> {
    let lower = column_text.to_ascii_lowercase();
    let fk_start = lower.find("foreignkey(")?;
    let after = &column_text[fk_start + "foreignkey(".len()..];
    // Strip leading whitespace and quote.
    let after = after.trim_start();
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &after[1..];
    let end = inner.find(quote)?;
    let ref_spec = &inner[..end]; // e.g. "users.id" or "users"
    Some(ref_spec.split('.').next().unwrap_or(ref_spec).to_owned())
}

/// Extracts the model name from `db.relationship('ModelName', ...)` text.
fn extract_relationship_target(rel_text: &str) -> Option<String> {
    let lower = rel_text.to_ascii_lowercase();
    let rel_start = lower.find("relationship(")?;
    let after = &rel_text[rel_start + "relationship(".len()..];
    let after = after.trim_start();
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &after[1..];
    let end = inner.find(quote)?;
    Some(inner[..end].to_owned())
}

/// Returns the `TransactionBoundaryKind` if the call text matches a known transaction boundary.
fn db_transaction_boundary_kind(lower_call_text: &str) -> Option<TransactionBoundaryKind> {
    if lower_call_text.ends_with(".commit") || lower_call_text.ends_with("session.commit") {
        Some(TransactionBoundaryKind::Commit)
    } else if lower_call_text.ends_with(".rollback")
        || lower_call_text.ends_with("session.rollback")
    {
        Some(TransactionBoundaryKind::Rollback)
    } else if lower_call_text.ends_with(".flush") || lower_call_text.ends_with("session.flush") {
        Some(TransactionBoundaryKind::Flush)
    } else if lower_call_text.ends_with(".begin") || lower_call_text.ends_with("session.begin") {
        Some(TransactionBoundaryKind::Begin)
    } else {
        None
    }
}

fn txn_kind_tag(kind: TransactionBoundaryKind) -> &'static str {
    match kind {
        TransactionBoundaryKind::Commit => "commit",
        TransactionBoundaryKind::Rollback => "rollback",
        TransactionBoundaryKind::Begin => "begin",
        TransactionBoundaryKind::Flush => "flush",
    }
}

/// Returns `true` when the lowercased call text looks like an ORM query (not a transaction op).
fn is_orm_query_call(lower: &str) -> bool {
    // Common ORM query patterns: db.session.query(...), Model.query.filter(...),
    // db.session.get(...), session.add(...), session.delete(...)
    (lower.contains("session.query")
        || lower.contains(".query.filter")
        || lower.contains(".query.all")
        || lower.contains(".query.first")
        || lower.contains(".query.one")
        || lower.contains(".query.get")
        || lower.contains(".query.count")
        || lower.contains("session.get")
        || lower.contains("session.add")
        || lower.contains("session.delete")
        || lower.contains("session.merge")
        || lower.contains("session.bulk_save")
        || lower.contains("session.bulk_insert"))
        && !lower.ends_with(".commit")
        && !lower.ends_with(".rollback")
        && !lower.ends_with(".flush")
        && !lower.ends_with(".begin")
}

/// Heuristically extracts the model/table name from an ORM call expression text.
fn orm_target_from_call_text(func_text: &str) -> Option<String> {
    // `User.query.filter` → "User"
    // `db.session.query(User)` → caller already has the function; target from arguments
    // Best effort: take the first `.`-separated segment that starts with uppercase.
    for segment in func_text.split('.') {
        let trimmed = segment.trim();
        if !trimmed.is_empty() && trimmed.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
        {
            return Some(trimmed.to_owned());
        }
    }
    None
}

/// Tries to extract a table name from raw SQL string text.
fn sql_target_from_raw(sql_text: &str) -> Option<String> {
    let upper = sql_text.to_ascii_uppercase();
    // Look for "FROM tablename" pattern.
    if let Some(pos) = upper.find("FROM ") {
        let after = sql_text[pos + 5..].trim();
        let end = after
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ')')
            .unwrap_or(after.len());
        let name = after[..end].trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
        if !name.is_empty() {
            return Some(name.to_owned());
        }
    }
    None
}

// ── Python dependency extractor ───────────────────────────────────────────────

/// Errors from Python dependency extraction.
#[derive(Debug)]
pub enum PythonDependencyExtractionError {
    Io(std::io::Error),
}

impl std::fmt::Display for PythonDependencyExtractionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "python dependency extraction failed: {}", e),
        }
    }
}

impl std::error::Error for PythonDependencyExtractionError {}

impl From<std::io::Error> for PythonDependencyExtractionError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<PythonFileEnumerationError> for PythonDependencyExtractionError {
    fn from(value: PythonFileEnumerationError) -> Self {
        Self::Io(std::io::Error::other(value.to_string()))
    }
}

/// Inputs for Python dependency extraction.
#[derive(Debug, Clone)]
pub struct PythonDependencyExtractionInput {
    pub root_dir: PathBuf,
    pub extractor_version: String,
    pub input_hash: String,
}

/// Extracts `python_dependencies.json` by:
///
/// 1. Parsing `requirements.txt` / `pyproject.toml` for declared packages.
/// 2. Scanning all `.py` files for `import` / `from X import Y` statements.
/// 3. Correlating declaration → import aliases → usage sites.
#[derive(Debug, Default)]
pub struct PythonDependencyExtractor;

impl PythonDependencyExtractor {
    pub fn extract(
        input: &PythonDependencyExtractionInput,
    ) -> Result<PythonDependencyArtifact, PythonDependencyExtractionError> {
        let metadata = DiscoveryArtifactMetadata::new(
            input.extractor_version.clone(),
            input.input_hash.clone(),
        );

        // Step 1: collect declared packages from requirements files.
        let declared = collect_declared_packages(&input.root_dir);

        // Step 2: collect import records from all .py files.
        let mut import_records: Vec<PythonImportRecord> = Vec::new();
        let mut py_paths = Vec::new();
        collect_python_files(&input.root_dir, &mut py_paths)?;
        py_paths.sort();
        for path in &py_paths {
            let relative = path
                .strip_prefix(&input.root_dir)
                .map(|p| normalize_relative_path(p))
                .unwrap_or_else(|_| path.display().to_string());
            if let Ok(source) = fs::read_to_string(path) {
                collect_import_records(&source, &relative, &mut import_records);
            }
        }

        // Step 3: correlate packages with imports.
        let dependencies = build_dependency_records(&declared, &import_records);

        Ok(PythonDependencyArtifact { metadata, dependencies }.normalized())
    }
}

/// Parse `requirements.txt` and `pyproject.toml` (basic TOML scanning) to
/// extract `(normalised_name, optional_version)` pairs.
fn collect_declared_packages(root: &Path) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();

    // requirements.txt
    let req_path = root.join("requirements.txt");
    if let Ok(content) = fs::read_to_string(&req_path) {
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('-') {
                continue;
            }
            // strip extras: e.g. "Flask[async]>=2.0" → "Flask", "2.0"
            let (name_part, version_part) = split_requirement(line);
            out.push((normalise_package_name(&name_part), version_part));
        }
    }

    // pyproject.toml — naive line scan for `"package..."` in [project.dependencies]
    let pp_path = root.join("pyproject.toml");
    if let Ok(content) = fs::read_to_string(&pp_path) {
        let mut in_deps = false;
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed == "[project.dependencies]"
                || trimmed == "[tool.poetry.dependencies]"
            {
                in_deps = true;
                continue;
            }
            if trimmed.starts_with('[') {
                in_deps = false;
                continue;
            }
            if in_deps {
                // poetry style: flask = ">=2.0"
                if let Some((k, _)) = trimmed.split_once('=') {
                    let k = k.trim().trim_matches('"');
                    if !k.is_empty() && !k.starts_with('#') {
                        out.push((normalise_package_name(k), None));
                    }
                }
            }
            // PEP 621 inline array element: "flask>=2.0",
            if trimmed.starts_with('"') || trimmed.starts_with('\'') {
                let inner = trimmed.trim_matches(|c: char| c == '"' || c == '\'' || c == ',');
                if !inner.is_empty() {
                    let (name_part, version_part) = split_requirement(inner);
                    out.push((normalise_package_name(&name_part), version_part));
                }
            }
        }
    }

    // Deduplicate by name, keeping first version found.
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|(name, _)| seen.insert(name.clone()));
    out
}

/// Split a PEP 508 requirement string (e.g. `Flask>=2.0.3`) into
/// `("flask", Some(">=2.0.3"))`.
fn split_requirement(s: &str) -> (String, Option<String>) {
    let separators = ['>', '<', '=', '!', '~', '^', ' ', '[', ';'];
    if let Some(idx) = s.find(separators) {
        (s[..idx].to_owned(), Some(s[idx..].trim().to_owned()))
    } else {
        (s.to_owned(), None)
    }
}

/// PEP 503 canonical package name: lowercase + hyphens-to-underscores.
fn normalise_package_name(name: &str) -> String {
    name.to_lowercase().replace('-', "_")
}

/// Scan a single Python file's source for `import` and `from X import Y`
/// statements and push results into `out`.
fn collect_import_records(source: &str, file_path: &str, out: &mut Vec<PythonImportRecord>) {
    for (i, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        let lineno = (i + 1) as u32;

        if let Some(rest) = trimmed.strip_prefix("import ") {
            // "import a, b as c, d"
            for segment in rest.split(',') {
                let segment = segment.trim();
                if segment.is_empty() {
                    continue;
                }
                let (module, alias) = if let Some((m, a)) = segment.split_once(" as ") {
                    (m.trim().to_owned(), Some(a.trim().to_owned()))
                } else {
                    (segment.to_owned(), None)
                };
                let top_level = top_level_module(&module);
                out.push(PythonImportRecord {
                    module: top_level,
                    alias,
                    items: vec![],
                    file_path: file_path.to_owned(),
                    line: lineno,
                });
            }
        } else if let Some(rest) = trimmed.strip_prefix("from ") {
            // "from X import a, b as c"
            if let Some((module_part, items_part)) = rest.split_once(" import ") {
                let module_part = module_part.trim();
                // Skip relative imports (from . import …)
                if module_part.starts_with('.') {
                    continue;
                }
                let top_level = top_level_module(module_part);
                let items: Vec<String> = items_part
                    .split(',')
                    .map(|item| {
                        // strip "as alias" part from each item
                        let item = item.trim();
                        if let Some((name, _)) = item.split_once(" as ") {
                            name.trim().to_owned()
                        } else {
                            item.to_owned()
                        }
                    })
                    .filter(|s| !s.is_empty())
                    .collect();
                out.push(PythonImportRecord {
                    module: top_level,
                    alias: None,
                    items,
                    file_path: file_path.to_owned(),
                    line: lineno,
                });
            }
        }
    }
}

fn top_level_module(module: &str) -> String {
    module.split('.').next().unwrap_or(module).to_owned()
}

/// Correlate declared packages with the collected import records to produce
/// `PythonDependencyRecord` list.
fn build_dependency_records(
    declared: &[(String, Option<String>)],
    imports: &[PythonImportRecord],
) -> Vec<PythonDependencyRecord> {
    // Single pass over imports: group aliases and usage sites by normalised package name.
    let mut aliases_by_pkg: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let mut sites_by_pkg: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for r in imports {
        let norm = normalise_package_name(&r.module);
        aliases_by_pkg.entry(norm.clone()).or_default().insert(r.module.clone());
        sites_by_pkg.entry(norm).or_default().extend(r.items.iter().cloned());
    }

    declared
        .iter()
        .map(|(pkg_name, version)| PythonDependencyRecord {
            package_name: pkg_name.clone(),
            import_aliases: aliases_by_pkg
                .get(pkg_name)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default(),
            usage_sites: sites_by_pkg
                .get(pkg_name)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default(),
            version: version.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn enumerator_collects_only_python_files_in_stable_order() {
        let fixture = TempFixture::new("python-enumerator-order");
        fixture.write_file("service/main.py", "print('hello')\n");
        fixture.write_file("service/worker.py", "def work():\n    pass\n");
        fixture.write_file("service/README.md", "# ignore\n");
        fixture.write_file("service/pkg/__init__.py", "");
        fixture.write_file("service/pkg/models.py", "class User:\n    pass\n");

        let artifact = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: fixture.root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        assert_eq!(
            artifact
                .files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            vec![
                "service/main.py",
                "service/pkg/__init__.py",
                "service/pkg/models.py",
                "service/worker.py",
            ]
        );
        assert!(artifact.files[0].is_entrypoint);
        assert!(!artifact.files[1].is_entrypoint);
        assert!(artifact
            .files
            .iter()
            .all(|file| file.content_hash.starts_with("sha256:")));
    }

    #[test]
    fn enumerator_is_reproducible_for_same_fixture() {
        let fixture = TempFixture::new("python-enumerator-repro");
        fixture.write_file("app/manage.py", "print('manage')\n");
        fixture.write_file("app/api/routes.py", "@app.get('/users')\n");

        let input = PythonFileEnumerationInput {
            root_dir: fixture.root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        };

        let first = PythonFileEnumerator::enumerate(&input).unwrap();
        let second = PythonFileEnumerator::enumerate(&input).unwrap();

        assert_eq!(first, second);
    }

    #[test]
    fn enumerator_rejects_missing_root_directory() {
        let root = std::env::temp_dir().join("verigate-missing-python-root");
        let error = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap_err();

        assert!(matches!(
            error,
            PythonFileEnumerationError::InvalidRoot { path } if path == root
        ));
    }

    #[test]
    fn tree_sitter_extractor_emits_expected_python_artifacts() {
        let fixture = TempFixture::new("python-ast-extractor");
        fixture.write_file(
            "service/api.py",
            r#"
class UserHandler(BaseHandler):
    @staticmethod
    def helper():
        return "ok"

@app.route("/users", methods=["GET", "POST"])
async def list_users():
    await fetch_users()
    raise RuntimeError("boom")

@router.post("/users")
def create_user():
    assert True
    return {"ok": True}

@middleware("auth")
def attach_auth(request):
    return request

@celery.task
def sync_users():
    try:
        return run_sync()
    except RetryError:
        raise
"#,
        );

        let file_inventory = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: fixture.root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        let output = PythonAstExtractor::extract(&PythonAstExtractionInput {
            root_dir: fixture.root.clone(),
            file_inventory,
            extractor_version: "python-tree-sitter@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        assert_eq!(output.class_inventory.classes.len(), 1);
        assert_eq!(output.function_inventory.functions.len(), 5);
        assert_eq!(output.endpoint_inventory.endpoints.len(), 2);
        assert_eq!(output.error_path_inventory.error_paths.len(), 4);
        assert_eq!(output.concurrency_inventory.concurrency_sites.len(), 2);
        assert_eq!(
            output
                .function_inventory
                .functions
                .iter()
                .find(|function| function.qualified_name.ends_with("list_users"))
                .unwrap()
                .decorator_names,
            vec!["app.route"]
        );
        assert_eq!(
            output.implicit_behavior_inventory.middleware_function_ids,
            vec!["function:service.api.attach_auth"]
        );
        assert_eq!(
            output
                .implicit_behavior_inventory
                .background_job_function_ids,
            vec!["function:service.api.sync_users"]
        );
    }

    #[test]
    fn tree_sitter_extractor_detects_sqlalchemy_models_and_db_calls() {
        let fixture = TempFixture::new("python-db-extractor");
        fixture.write_file(
            "app/models.py",
            r#"
from flask_sqlalchemy import SQLAlchemy

db = SQLAlchemy()

class User(db.Model):
    id = db.Column(db.Integer, primary_key=True)
    email = db.Column(db.String(120), unique=True)
    role_id = db.Column(db.Integer, db.ForeignKey('roles.id'))
    role = db.relationship('Role', backref='users')

class Post(db.Model):
    id = db.Column(db.Integer, primary_key=True)
    body = db.Column(db.Text)
    author_id = db.Column(db.Integer, db.ForeignKey('users.id'))
"#,
        );
        fixture.write_file(
            "app/views.py",
            r#"
def get_user(user_id):
    user = db.session.query(User).filter_by(id=user_id).first()
    return user

def create_user(email):
    user = User(email=email)
    db.session.add(user)
    db.session.commit()

def delete_user(user_id):
    user = db.session.get(User, user_id)
    db.session.delete(user)
    db.session.commit()

def raw_query():
    result = db.session.execute("SELECT * FROM users WHERE active=1")
    return result.fetchall()
"#,
        );

        let file_inventory = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: fixture.root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        let output = PythonAstExtractor::extract(&PythonAstExtractionInput {
            root_dir: fixture.root.clone(),
            file_inventory,
            extractor_version: "python-tree-sitter@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        let db_inv = &output.database_inventory;

        // Two ORM models detected.
        assert_eq!(db_inv.models.len(), 2, "expected User and Post models");
        let user_model = db_inv
            .models
            .iter()
            .find(|m| m.qualified_name == "app.models.User")
            .expect("User model not found");
        assert!(user_model.column_names.contains(&"id".to_owned()));
        assert!(user_model.column_names.contains(&"email".to_owned()));
        assert!(user_model.foreign_key_targets.contains(&"roles".to_owned()));
        assert!(user_model.foreign_key_targets.contains(&"Role".to_owned()));
        assert_eq!(user_model.orm, OrmFramework::SqlAlchemy);

        // ORM query sites and transaction boundaries.
        assert!(
            !db_inv.query_sites.is_empty(),
            "expected ORM query sites from views.py"
        );
        assert!(
            !db_inv.transaction_boundaries.is_empty(),
            "expected commit boundaries from views.py"
        );
        assert!(db_inv
            .transaction_boundaries
            .iter()
            .any(|t| matches!(t.kind, TransactionBoundaryKind::Commit)));
        assert!(db_inv
            .query_sites
            .iter()
            .any(|q| matches!(q.kind, QuerySiteKind::RawSql)));
    }

    #[test]
    fn tree_sitter_extractor_rejects_parse_errors() {
        let fixture = TempFixture::new("python-ast-parse-error");
        fixture.write_file("broken.py", "def nope(:\n    pass\n");

        let file_inventory = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: fixture.root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        let error = PythonAstExtractor::extract(&PythonAstExtractionInput {
            root_dir: fixture.root.clone(),
            file_inventory,
            extractor_version: "python-tree-sitter@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap_err();

        assert!(matches!(
            error,
            PythonAstExtractionError::RootHasErrors { file_path } if file_path == "broken.py"
        ));
    }

    #[test]
    fn cross_reference_builder_indexes_every_extracted_entity() {
        let fixture = TempFixture::new("python-cross-reference");
        fixture.write_file(
            "service/api.py",
            r#"
class UserHandler:
    def helper(self):
        return "ok"

@app.get("/users")
def list_users():
    return {"ok": True}
"#,
        );

        let file_inventory = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: fixture.root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();
        let extracted = PythonAstExtractor::extract(&PythonAstExtractionInput {
            root_dir: fixture.root.clone(),
            file_inventory,
            extractor_version: "python-tree-sitter@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        let index = CrossReferenceIndexBuilder::build(&CrossReferenceIndexInput {
            class_inventory: extracted.class_inventory.clone(),
            function_inventory: extracted.function_inventory.clone(),
            endpoint_inventory: extracted.endpoint_inventory.clone(),
            extractor_version: "cross-reference@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        assert_eq!(
            index.references.len(),
            extracted.class_inventory.classes.len()
                + extracted.function_inventory.functions.len()
                + extracted.endpoint_inventory.endpoints.len()
        );
        assert!(index
            .references
            .iter()
            .any(|reference| reference.entity_kind == RegistryEntityKind::Endpoint));
        assert!(index
            .references
            .iter()
            .any(|reference| reference.entity_kind == RegistryEntityKind::Type));
        assert!(index
            .references
            .iter()
            .any(|reference| reference.entity_kind == RegistryEntityKind::Function));
        assert!(index.references.iter().all(|reference| {
            reference.span.file_path == "service/api.py"
                && reference.span.line > 0
                && reference.span.column > 0
        }));
    }

    #[test]
    fn cross_reference_builder_rejects_missing_locations() {
        let error = CrossReferenceIndexBuilder::build(&CrossReferenceIndexInput {
            class_inventory: ClassInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("extractor", "sha256:x"),
                classes: vec![ClassInventoryRecord {
                    class_id: "class:broken.User".into(),
                    qualified_name: "broken.User".into(),
                    span: SourceSpan {
                        file_path: String::new(),
                        line: 0,
                        column: 0,
                        end_line: None,
                        end_column: None,
                    },
                    base_types: vec![],
                    method_ids: vec![],
                    decorator_names: vec![],
                }],
            },
            function_inventory: FunctionInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("extractor", "sha256:x"),
                functions: vec![],
            },
            endpoint_inventory: EndpointInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("extractor", "sha256:x"),
                endpoints: vec![],
            },
            extractor_version: "cross-reference@1".into(),
            input_hash: "sha256:x".into(),
        })
        .unwrap_err();

        assert_eq!(
            error,
            CrossReferenceIndexError::MissingSpan {
                entity_id: "class:broken.User".into(),
            }
        );
    }

    #[test]
    fn registry_seed_builder_covers_all_discovery_entities() {
        let fixture = TempFixture::new("registry-seed-builder");
        fixture.write_file(
            "service/api.py",
            r#"
class UserHandler:
    def helper(self):
        return "ok"

@app.get("/users")
def list_users():
    return {"ok": True}
"#,
        );

        let file_inventory = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: fixture.root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();
        let extracted = PythonAstExtractor::extract(&PythonAstExtractionInput {
            root_dir: fixture.root.clone(),
            file_inventory: file_inventory.clone(),
            extractor_version: "python-tree-sitter@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();
        let index = CrossReferenceIndexBuilder::build(&CrossReferenceIndexInput {
            class_inventory: extracted.class_inventory.clone(),
            function_inventory: extracted.function_inventory.clone(),
            endpoint_inventory: extracted.endpoint_inventory.clone(),
            extractor_version: "cross-reference@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        let seed = RegistrySeedBuilder::build(&RegistrySeedInput {
            file_inventory: file_inventory.clone(),
            cross_reference_index: index,
            extractor_version: "registry-seed@1".into(),
            input_hash: "sha256:fixture".into(),
        })
        .unwrap();

        assert_eq!(
            seed.entities.len(),
            file_inventory.files.len()
                + extracted.class_inventory.classes.len()
                + extracted.function_inventory.functions.len()
                + extracted.endpoint_inventory.endpoints.len()
        );
        assert!(seed
            .entities
            .iter()
            .any(|entity| entity.trace_level == TraceLevel::Module));
        assert!(seed
            .entities
            .iter()
            .any(|entity| entity.trace_level == TraceLevel::Endpoint));
        assert!(seed
            .entities
            .iter()
            .all(|entity| entity.source_location.is_some()));
    }

    #[test]
    fn coverage_registry_initializer_marks_discovery_entities_pending() {
        let seed = RegistrySeedArtifact {
            metadata: DiscoveryArtifactMetadata::new("registry-seed@1", "sha256:seed"),
            entities: vec![
                RegistrySeedRecord {
                    entity_id: "entity.module.service.api".into(),
                    source_name: "service/api.py".into(),
                    entity_kind: RegistryEntityKind::Module,
                    trace_level: TraceLevel::Module,
                    source_location: Some("service/api.py".into()),
                    omission_categories: vec![],
                },
                RegistrySeedRecord {
                    entity_id: "entity.function.service.api.list_users".into(),
                    source_name: "service.api.list_users".into(),
                    entity_kind: RegistryEntityKind::Function,
                    trace_level: TraceLevel::Function,
                    source_location: Some("service/api.py:4:1".into()),
                    omission_categories: vec![],
                },
            ],
        }
        .normalized();

        let snapshot = CoverageRegistryInitializer::initialize(&seed);

        assert_eq!(snapshot.entities.len(), 2);
        assert!(snapshot
            .entities
            .iter()
            .all(|entity| entity.phase == RegistryPhase::Discovery));
        assert!(snapshot
            .entities
            .iter()
            .all(|entity| entity.status == RegistryStatus::Pending));
        assert!(snapshot.mappings.is_empty());
        assert!(snapshot.trace_links.is_empty());
    }

    #[test]
    fn dangerous_omission_classifier_labels_elevated_categories() {
        let classified = DangerousOmissionClassifier::classify(&DangerousOmissionInput {
            registry_seed: RegistrySeedArtifact {
                metadata: DiscoveryArtifactMetadata::new("registry-seed@1", "sha256:seed"),
                entities: vec![
                    RegistrySeedRecord {
                        entity_id: "entity.function.service.jobs.sync_users".into(),
                        source_name: "service.jobs.sync_users".into(),
                        entity_kind: RegistryEntityKind::Function,
                        trace_level: TraceLevel::Function,
                        source_location: Some("service/jobs.py:10:1".into()),
                        omission_categories: vec![],
                    },
                    RegistrySeedRecord {
                        entity_id: "entity.function.service.middleware.attach_auth".into(),
                        source_name: "service.middleware.attach_auth".into(),
                        entity_kind: RegistryEntityKind::Function,
                        trace_level: TraceLevel::Function,
                        source_location: Some("service/middleware.py:4:1".into()),
                        omission_categories: vec![],
                    },
                ],
            }
            .normalized(),
            error_path_inventory: ErrorPathInventoryArtifact {
                metadata: DiscoveryArtifactMetadata::new("errors@1", "sha256:seed"),
                error_paths: vec![ErrorPathInventoryRecord {
                    error_path_id: "error:function:service.jobs.sync_users:12:except".into(),
                    kind: ErrorPathKind::Except,
                    owning_function_id: Some("function:service.jobs.sync_users".into()),
                    exception_type: Some("RetryError".into()),
                    span: SourceSpan {
                        file_path: "service/jobs.py".into(),
                        line: 12,
                        column: 5,
                        end_line: Some(13),
                        end_column: Some(14),
                    },
                }],
            }
            .normalized(),
            implicit_behavior_inventory: ImplicitBehaviorInventory {
                middleware_function_ids: vec!["function:service.middleware.attach_auth".into()],
                background_job_function_ids: vec!["function:service.jobs.sync_users".into()],
                decorated_function_ids: vec![
                    "function:service.jobs.sync_users".into(),
                    "function:service.middleware.attach_auth".into(),
                ],
            }
            .normalized(),
            side_effect_inventory: Some(
                SideEffectInventoryArtifact {
                    metadata: DiscoveryArtifactMetadata::new("side-effects@1", "sha256:seed"),
                    side_effects: vec![verigate_core::SideEffectInventoryRecord {
                        side_effect_id: "side-effect:notify".into(),
                        kind: verigate_core::SideEffectKind::Notification,
                        owning_function_id: Some("function:service.jobs.sync_users".into()),
                        target_name: Some("slack".into()),
                        span: SourceSpan {
                            file_path: "service/jobs.py".into(),
                            line: 20,
                            column: 5,
                            end_line: Some(20),
                            end_column: Some(30),
                        },
                    }],
                }
                .normalized(),
            ),
        });

        let background_job = classified
            .entities
            .iter()
            .find(|entity| entity.entity_id == "entity.function.service.jobs.sync_users")
            .unwrap();
        assert!(background_job
            .omission_categories
            .contains(&OmissionCategory::BackgroundJob));
        assert!(background_job
            .omission_categories
            .contains(&OmissionCategory::ErrorHandler));
        assert!(background_job
            .omission_categories
            .contains(&OmissionCategory::ImplicitBehavior));
        assert!(background_job
            .omission_categories
            .contains(&OmissionCategory::SideEffect));

        let middleware = classified
            .entities
            .iter()
            .find(|entity| entity.entity_id == "entity.function.service.middleware.attach_auth")
            .unwrap();
        assert!(middleware
            .omission_categories
            .contains(&OmissionCategory::Middleware));
        assert!(middleware
            .omission_categories
            .contains(&OmissionCategory::ImplicitBehavior));
    }

    /// Runs the full discovery pipeline against the on-disk Python fixture project
    /// (examples/fixture_project/app/) and verifies minimum entity counts for every
    /// tracked category.  This test serves as the acceptance check for VG-030.
    #[test]
    fn fixture_project_discovery_covers_all_entity_categories() {
        let fixture_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/fixture_project/app");

        // The fixture must exist; skip gracefully if the examples directory was not
        // included in this build tree (e.g. on a minimal CI clone).
        if !fixture_root.exists() {
            eprintln!("SKIP: fixture project not found at {}", fixture_root.display());
            return;
        }

        // --- Phase 1: file enumeration ---
        let file_inventory = PythonFileEnumerator::enumerate(&PythonFileEnumerationInput {
            root_dir: fixture_root.clone(),
            extractor_version: "python-enumerator@1".into(),
            input_hash: "sha256:fixture-project".into(),
        })
        .expect("file enumeration should succeed on the fixture project");

        assert!(
            file_inventory.files.len() >= 10,
            "expected at least 10 Python files, got {}",
            file_inventory.files.len()
        );
        assert!(
            file_inventory.files.iter().all(|f| f.content_hash.starts_with("sha256:")),
            "every file should have a sha256 content hash"
        );

        // --- Phase 2: AST extraction ---
        let extracted = PythonAstExtractor::extract(&PythonAstExtractionInput {
            root_dir: fixture_root.clone(),
            file_inventory: file_inventory.clone(),
            extractor_version: "python-tree-sitter@1".into(),
            input_hash: "sha256:fixture-project".into(),
        })
        .expect("AST extraction should succeed on the fixture project");

        // Functions (sync + async)
        assert!(
            extracted.function_inventory.functions.len() >= 20,
            "expected ≥20 functions, got {}",
            extracted.function_inventory.functions.len()
        );

        // Classes
        assert!(
            extracted.class_inventory.classes.len() >= 5,
            "expected ≥5 classes, got {}",
            extracted.class_inventory.classes.len()
        );

        // Endpoints (FastAPI @router.get/post/put/delete + supplement)
        assert!(
            extracted.endpoint_inventory.endpoints.len() >= 5,
            "expected ≥5 endpoints, got {}",
            extracted.endpoint_inventory.endpoints.len()
        );

        // Async functions + await sites
        assert!(
            extracted.concurrency_inventory.concurrency_sites.len() >= 5,
            "expected ≥5 concurrency sites, got {}",
            extracted.concurrency_inventory.concurrency_sites.len()
        );

        // Error paths (raise / except / assert)
        assert!(
            extracted.error_path_inventory.error_paths.len() >= 5,
            "expected ≥5 error paths, got {}",
            extracted.error_path_inventory.error_paths.len()
        );

        // Implicit behavior: background jobs and middleware (from workers/tasks.py)
        assert!(
            !extracted.implicit_behavior_inventory.background_job_function_ids.is_empty(),
            "expected at least one background job function"
        );
        assert!(
            !extracted.implicit_behavior_inventory.decorated_function_ids.is_empty(),
            "expected at least one decorated function"
        );

        // --- Phase 3: cross-reference index ---
        let index = CrossReferenceIndexBuilder::build(&CrossReferenceIndexInput {
            class_inventory: extracted.class_inventory.clone(),
            function_inventory: extracted.function_inventory.clone(),
            endpoint_inventory: extracted.endpoint_inventory.clone(),
            extractor_version: "cross-reference@1".into(),
            input_hash: "sha256:fixture-project".into(),
        })
        .expect("cross-reference build should succeed");

        let expected_refs = extracted.class_inventory.classes.len()
            + extracted.function_inventory.functions.len()
            + extracted.endpoint_inventory.endpoints.len();
        assert_eq!(
            index.references.len(),
            expected_refs,
            "cross-reference index should cover every extracted entity"
        );

        // --- Phase 4: registry seed ---
        let seed = RegistrySeedBuilder::build(&RegistrySeedInput {
            file_inventory: file_inventory.clone(),
            cross_reference_index: index.clone(),
            extractor_version: "registry-seed@1".into(),
            input_hash: "sha256:fixture-project".into(),
        })
        .expect("registry seed build should succeed");

        assert!(
            seed.entities.len() >= 30,
            "expected ≥30 registry entities, got {}",
            seed.entities.len()
        );
        // --- Phase 5: registry initialization ---
        let registry = CoverageRegistryInitializer::initialize(&seed);
        assert_eq!(
            registry.entities.len(),
            seed.entities.len(),
            "registry entity count should match the seed"
        );
        assert!(
            registry.entities.iter().all(|e| e.phase == RegistryPhase::Discovery),
            "all initialized entities should start in the Discovery phase"
        );
        assert!(
            registry.entities.iter().all(|e| e.status == RegistryStatus::Pending),
            "all initialized entities should start as Pending"
        );
    }

    struct TempFixture {
        root: PathBuf,
    }

    impl TempFixture {
        fn new(prefix: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!("{}-{}", prefix, unique));
            fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn write_file(&self, relative_path: &str, contents: &str) {
            let path = self.root.join(relative_path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, contents).unwrap();
        }
    }

    impl Drop for TempFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}
