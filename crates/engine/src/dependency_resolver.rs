//! Static tier-classification tables for Python → Go dependency mapping.
//!
//! # Tiers
//! - **Tier 1** (`STDLIB_REPLACEMENTS`): direct stdlib swap, auto-resolved.
//! - **Tier 2** (`TIER2_OPTIONS`): multiple viable Go options; agent recommends,
//!   human confirms.
//! - **Tier 3** (`TIER3_PACKAGES`): architectural redesign required; human must
//!   actively choose — no default pre-selected.

use verigate_core::{
    DependencyAnalysis, DependencyCategory, DependencyResolutionArtifact, DependencyTier,
    GoPackageOption, HitlStatus, PythonDependencyArtifact, PythonDependencyRecord,
    ResolvedDependency,
};

// ── Tier 1: direct stdlib replacements ───────────────────────────────────────

/// Tier 1 mappings: Python package → `(go_module, go_import_path, rationale)`.
///
/// These are auto-resolved with no human input required.
pub static STDLIB_REPLACEMENTS: &[(&str, &str, &str, &str)] = &[
    (
        "requests",
        "stdlib",
        "net/http",
        "Go's net/http covers all standard HTTP client patterns",
    ),
    (
        "json",
        "stdlib",
        "encoding/json",
        "Direct stdlib equivalent",
    ),
    ("re", "stdlib", "regexp", "Direct stdlib equivalent"),
    ("datetime", "stdlib", "time", "Direct stdlib equivalent"),
    ("os", "stdlib", "os", "Direct stdlib equivalent"),
    (
        "pathlib",
        "stdlib",
        "path/filepath",
        "Direct stdlib equivalent",
    ),
    (
        "hashlib",
        "stdlib",
        "crypto/*",
        "Go crypto/* packages cover all common hash algorithms",
    ),
    (
        "base64",
        "stdlib",
        "encoding/base64",
        "Direct stdlib equivalent",
    ),
    (
        "urllib",
        "stdlib",
        "net/url",
        "net/url covers URL parsing; net/http covers fetching",
    ),
    (
        "threading",
        "stdlib",
        "sync+goroutines",
        "Go goroutines + sync primitives replace threading",
    ),
    (
        "logging",
        "stdlib",
        "log/slog",
        "log/slog (Go 1.21+) is the idiomatic structured logger",
    ),
    (
        "uuid",
        "github.com/google/uuid",
        "github.com/google/uuid",
        "Thin wrapper; nearly 1:1 with Python uuid",
    ),
    ("math", "stdlib", "math", "Direct stdlib equivalent"),
    (
        "random",
        "stdlib",
        "math/rand/v2",
        "math/rand/v2 (Go 1.22+) replaces the Python random module",
    ),
    (
        "itertools",
        "stdlib",
        "slices+iter",
        "Go slices/iter packages (1.23+) cover common itertools patterns",
    ),
    (
        "functools",
        "stdlib",
        "sync.Once+closures",
        "Idiomatic Go closures replace most functools patterns",
    ),
    (
        "abc",
        "stdlib",
        "interfaces",
        "Go interfaces replace Python ABCs",
    ),
    (
        "typing",
        "stdlib",
        "generics",
        "Go generics (1.18+) replace typing annotations",
    ),
    (
        "copy",
        "stdlib",
        "clone patterns",
        "Idiomatic Go value semantics replace copy.deepcopy",
    ),
    ("io", "stdlib", "io", "Direct stdlib equivalent"),
    (
        "sys",
        "stdlib",
        "os+runtime",
        "os and runtime packages cover sys use-cases",
    ),
    ("time", "stdlib", "time", "Direct stdlib equivalent"),
    (
        "collections",
        "stdlib",
        "maps+slices",
        "maps/slices (Go 1.21+) cover common collections patterns",
    ),
    (
        "enum",
        "stdlib",
        "iota+const",
        "Go iota const blocks replace Python enums",
    ),
    (
        "dataclasses",
        "stdlib",
        "structs",
        "Go structs with tags replace dataclasses",
    ),
];

// ── Tier 3: always require human choice ──────────────────────────────────────

/// Packages that always require a human decision with no agent-supplied default.
pub static TIER3_PACKAGES: &[&str] = &[
    "celery",
    "dramatiq",
    "rq",
    "flask_login",
    "flask_principal",
    "flask_migrate",
    "alembic",
    "flask_admin",
    "flask_mail",
    "flask_socketio",
    "wtforms",
    "flask_wtf",
    "django",
    "fastapi", // only if the *source* app uses FastAPI and target is different
    "starlette",
];

// ── Tier 2: agent recommends, human confirms ──────────────────────────────────

/// `(python_package, category, vec_of_options, recommended_idx)`
///
/// `recommended_idx` is the index into the options slice that the agent will
/// pre-select as the default for Tier 2 human confirmation.
pub static TIER2_OPTIONS: &[(&str, DependencyCategory, &[GoPackageOption2], usize)] = &[
    (
        "sqlalchemy",
        DependencyCategory::Orm,
        &[
            GoPackageOption2 {
                go_module: "gorm.io/gorm",
                import_path: "gorm.io/gorm",
                description: "Full-featured ORM with associations, hooks, migrations",
                tradeoffs: "Closest to SQLAlchemy's session/model pattern; heavier runtime",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "github.com/jmoiern/sqlx",
                import_path: "github.com/jmoiern/sqlx",
                description: "Lightweight extensions to database/sql",
                tradeoffs: "More control, less magic; requires hand-written SQL",
                closest_semantics: false,
            },
            GoPackageOption2 {
                go_module: "entgo.io/ent",
                import_path: "entgo.io/ent",
                description: "Code-generated type-safe ORM",
                tradeoffs: "Excellent type safety; requires code-gen step",
                closest_semantics: false,
            },
            GoPackageOption2 {
                go_module: "github.com/jackc/pgx/v5",
                import_path: "github.com/jackc/pgx/v5",
                description: "PostgreSQL-specific driver with native protocol",
                tradeoffs: "Best performance for PostgreSQL; not portable",
                closest_semantics: false,
            },
        ],
        0, // recommend gorm
    ),
    (
        "marshmallow",
        DependencyCategory::Serialization,
        &[
            GoPackageOption2 {
                go_module: "stdlib+github.com/go-playground/validator/v10",
                import_path: "encoding/json",
                description: "encoding/json + struct tags + validator",
                tradeoffs: "Idiomatic Go; less dynamic than marshmallow schemas",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "github.com/go-playground/validator/v10",
                import_path: "github.com/go-playground/validator/v10",
                description: "Struct validation library",
                tradeoffs: "Pairs well with encoding/json; no schema-class concept",
                closest_semantics: false,
            },
        ],
        0,
    ),
    (
        "pydantic",
        DependencyCategory::Validation,
        &[GoPackageOption2 {
            go_module: "stdlib+github.com/go-playground/validator/v10",
            import_path: "encoding/json",
            description: "encoding/json struct tags + validator",
            tradeoffs: "Closest parity for request validation patterns",
            closest_semantics: true,
        }],
        0,
    ),
    (
        "redis",
        DependencyCategory::Caching,
        &[
            GoPackageOption2 {
                go_module: "github.com/redis/go-redis/v9",
                import_path: "github.com/redis/go-redis/v9",
                description: "Official Redis client for Go",
                tradeoffs: "Most widely used; full Redis command coverage",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "github.com/rueian/rueidis",
                import_path: "github.com/rueian/rueidis",
                description: "High-performance Redis client",
                tradeoffs: "Lower latency via pipelining; smaller API surface",
                closest_semantics: false,
            },
        ],
        0,
    ),
    (
        "pyjwt",
        DependencyCategory::Auth,
        &[
            GoPackageOption2 {
                go_module: "github.com/golang-jwt/jwt/v5",
                import_path: "github.com/golang-jwt/jwt/v5",
                description: "Most-used JWT library for Go",
                tradeoffs: "1:1 parity with PyJWT API shape; actively maintained",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "github.com/lestrrat-go/jwx/v2",
                import_path: "github.com/lestrrat-go/jwx/v2",
                description: "Full JWx suite (JWT+JWK+JWE+JWS)",
                tradeoffs: "More comprehensive; heavier dependency",
                closest_semantics: false,
            },
        ],
        0,
    ),
    (
        "boto3",
        DependencyCategory::Unknown, // AWS SDK is a platform SDK, not a clean category
        &[GoPackageOption2 {
            go_module: "github.com/aws/aws-sdk-go-v2",
            import_path: "github.com/aws/aws-sdk-go-v2",
            description: "Official AWS SDK for Go v2",
            tradeoffs:
                "Direct equivalent; service-specific sub-packages mirror boto3's service clients",
            closest_semantics: true,
        }],
        0,
    ),
    (
        "psycopg2",
        DependencyCategory::Orm,
        &[
            GoPackageOption2 {
                go_module: "github.com/jackc/pgx/v5",
                import_path: "github.com/jackc/pgx/v5",
                description: "High-performance pure-Go PostgreSQL driver",
                tradeoffs: "Closest equivalent to psycopg2; native protocol support",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "stdlib database/sql",
                import_path: "database/sql",
                description: "Standard database/sql with pq driver",
                tradeoffs: "More portable; lower performance than pgx",
                closest_semantics: false,
            },
        ],
        0,
    ),
    (
        "pymongo",
        DependencyCategory::Orm,
        &[GoPackageOption2 {
            go_module: "go.mongodb.org/mongo-driver/v2",
            import_path: "go.mongodb.org/mongo-driver/v2",
            description: "Official MongoDB Go driver",
            tradeoffs: "Direct equivalent; nearly identical collection/filter API shape",
            closest_semantics: true,
        }],
        0,
    ),
    (
        "httpx",
        DependencyCategory::HttpClient,
        &[
            GoPackageOption2 {
                go_module: "stdlib",
                import_path: "net/http",
                description: "Go standard library HTTP client",
                tradeoffs: "Covers all httpx patterns; no async/sync distinction in Go",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "github.com/go-resty/resty/v2",
                import_path: "github.com/go-resty/resty/v2",
                description: "Fluent HTTP client",
                tradeoffs: "Closer to httpx's method-chaining style",
                closest_semantics: false,
            },
        ],
        0,
    ),
    (
        "click",
        DependencyCategory::Cli,
        &[
            GoPackageOption2 {
                go_module: "github.com/spf13/cobra",
                import_path: "github.com/spf13/cobra",
                description: "Most popular Go CLI framework",
                tradeoffs: "Closest to Click's command/subcommand model",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "github.com/urfave/cli/v2",
                import_path: "github.com/urfave/cli/v2",
                description: "Lightweight CLI framework",
                tradeoffs: "Simpler; lacks some Click decorator-style niceties",
                closest_semantics: false,
            },
        ],
        0,
    ),
    (
        "pytest",
        DependencyCategory::Testing,
        &[
            GoPackageOption2 {
                go_module: "stdlib",
                import_path: "testing",
                description: "Go stdlib testing package",
                tradeoffs: "Idiomatic Go; table-driven tests replace pytest parametrize",
                closest_semantics: true,
            },
            GoPackageOption2 {
                go_module: "github.com/stretchr/testify",
                import_path: "github.com/stretchr/testify",
                description: "Assertion and mock library",
                tradeoffs: "Adds pytest-like assertions; widely used",
                closest_semantics: false,
            },
        ],
        0,
    ),
    (
        "prometheus_client",
        DependencyCategory::Observability,
        &[GoPackageOption2 {
            go_module: "github.com/prometheus/client_golang",
            import_path: "github.com/prometheus/client_golang/prometheus",
            description: "Official Prometheus Go client",
            tradeoffs: "Direct equivalent; API mirrors the Python client closely",
            closest_semantics: true,
        }],
        0,
    ),
];

// ── Helper type for static option tables ─────────────────────────────────────

/// Compile-time version of [`GoPackageOption`] usable in `const`/`static` context.
pub struct GoPackageOption2 {
    pub go_module: &'static str,
    pub import_path: &'static str,
    pub description: &'static str,
    pub tradeoffs: &'static str,
    pub closest_semantics: bool,
}

impl GoPackageOption2 {
    fn to_option(&self) -> GoPackageOption {
        GoPackageOption {
            go_module: self.go_module.to_owned(),
            import_path: self.import_path.to_owned(),
            description: self.description.to_owned(),
            tradeoffs: self.tradeoffs.to_owned(),
            closest_semantics: self.closest_semantics,
        }
    }
}

// ── Tier classifier ───────────────────────────────────────────────────────────

/// Classifies a normalised package name into its tier.
pub enum TierClassification<'a> {
    /// Tier 1 — `(go_module, go_import_path, rationale)`.
    AutoResolved {
        go_module: &'a str,
        go_import_path: &'a str,
        rationale: &'a str,
    },
    /// Tier 2 — options slice + recommended index.
    HumanConfirmed {
        category: DependencyCategory,
        options: &'a [GoPackageOption2],
        recommended_idx: usize,
    },
    /// Tier 3 — human must choose, no default.
    HumanChosen,
}

pub fn classify(pkg: &str) -> TierClassification<'_> {
    // Tier 1
    for &(name, go_module, go_import, rationale) in STDLIB_REPLACEMENTS {
        if name == pkg {
            return TierClassification::AutoResolved {
                go_module,
                go_import_path: go_import,
                rationale,
            };
        }
    }
    // Tier 3
    for &name in TIER3_PACKAGES {
        if name == pkg {
            return TierClassification::HumanChosen;
        }
    }
    // Tier 2
    for &(name, category, options, recommended_idx) in TIER2_OPTIONS {
        if name == pkg {
            return TierClassification::HumanConfirmed {
                category,
                options,
                recommended_idx,
            };
        }
    }
    // Default — unknown package, treat as Tier 2 with no options pre-filled.
    TierClassification::HumanConfirmed {
        category: DependencyCategory::Unknown,
        options: &[],
        recommended_idx: 0,
    }
}

// ── Phase runner ──────────────────────────────────────────────────────────────

/// Runs tier classification over `python_dependencies` and produces the initial
/// `DependencyResolutionArtifact` with Tier 1 entries auto-resolved and Tier 2/3
/// entries placed in `pending_human_review`.
pub fn classify_dependencies(
    python_dependencies: &PythonDependencyArtifact,
) -> DependencyResolutionArtifact {
    let mut auto_resolved: Vec<ResolvedDependency> = Vec::new();
    let mut pending_human_review: Vec<DependencyAnalysis> = Vec::new();

    for dep in &python_dependencies.dependencies {
        match classify(&dep.package_name) {
            TierClassification::AutoResolved {
                go_module,
                go_import_path,
                rationale,
            } => {
                auto_resolved.push(ResolvedDependency {
                    python_package: dep.package_name.clone(),
                    go_module: go_module.to_owned(),
                    go_import_path: go_import_path.to_owned(),
                    tier: DependencyTier::AutoResolved,
                    rationale: rationale.to_owned(),
                    hitl_item_id: None,
                });
            }
            TierClassification::HumanConfirmed {
                category,
                options,
                recommended_idx,
            } => {
                let go_options: Vec<GoPackageOption> =
                    options.iter().map(|o| o.to_option()).collect();
                let recommended_option =
                    go_options.get(recommended_idx).map(|o| o.go_module.clone());
                pending_human_review.push(DependencyAnalysis {
                    python_package: dep.package_name.clone(),
                    category,
                    usage_summary: build_usage_summary(dep),
                    options: go_options,
                    recommended_option,
                    consequences: String::new(),
                    hitl_status: HitlStatus::Pending,
                });
            }
            TierClassification::HumanChosen => {
                let consequences = tier3_consequences(&dep.package_name);
                pending_human_review.push(DependencyAnalysis {
                    python_package: dep.package_name.clone(),
                    category: DependencyCategory::Unknown,
                    usage_summary: build_usage_summary(dep),
                    options: vec![],
                    recommended_option: None,
                    consequences,
                    hitl_status: HitlStatus::Pending,
                });
            }
        }
    }

    auto_resolved.sort_by(|a, b| a.python_package.cmp(&b.python_package));
    pending_human_review.sort_by(|a, b| a.python_package.cmp(&b.python_package));

    DependencyResolutionArtifact {
        auto_resolved,
        pending_human_review,
        resolved: vec![],
    }
}

fn build_usage_summary(dep: &PythonDependencyRecord) -> String {
    if dep.import_aliases.is_empty() && dep.usage_sites.is_empty() {
        return format!(
            "'{}' is declared in requirements but not imported in the analysed source.",
            dep.package_name
        );
    }
    let aliases = if dep.import_aliases.is_empty() {
        String::new()
    } else {
        format!(" Imported as: {}.", dep.import_aliases.join(", "))
    };
    let sites = if dep.usage_sites.is_empty() {
        String::new()
    } else {
        format!(" Call sites observed: {}.", dep.usage_sites.join(", "))
    };
    format!(
        "'{}' is used in the source.{}{}",
        dep.package_name, aliases, sites
    )
}

fn tier3_consequences(pkg: &str) -> String {
    match pkg {
        "celery" | "dramatiq" | "rq" => {
            "Full deployment topology change required: Celery workers, broker (Redis/RabbitMQ), \
             and beat scheduler must be replaced. Options include asynq (Redis-backed), \
             machinery, or pure goroutine-based background workers. This is an architectural \
             decision, not a library swap."
                .into()
        }
        "flask_login" | "flask_principal" => {
            "Authentication state is coupled to Flask's request context. In Go, auth state is \
             typically carried in context.Context or JWT middleware. Migrating requires choosing \
             a session/JWT middleware and re-wiring all @login_required guards."
                .into()
        }
        "flask_migrate" | "alembic" => {
            "Alembic/Flask-Migrate manages a schema version history with Python migration \
             scripts. There is no Go equivalent that can replay existing migration history. \
             This should be flagged as a manual post-migration task: run the final migration \
             against the target DB before cutover, then use a Go-native migration tool \
             (golang-migrate, atlas) for future changes."
                .into()
        }
        "flask_admin" => {
            "Flask-Admin auto-generates an admin UI from SQLAlchemy models. There is no \
             Go equivalent. Options: (1) drop the admin UI and use a standalone tool like \
             pgAdmin/Adminer, (2) manually build admin endpoints, (3) use a headless CMS. \
             Flag as a manual post-migration task."
                .into()
        }
        "flask_socketio" => {
            "Flask-SocketIO uses a different concurrency model (gevent/eventlet) that maps \
             poorly to Go. In Go, WebSockets are handled with gorilla/websocket or \
             nhooyr/websocket — one goroutine per connection. The event handler pattern must \
             be rewritten as goroutine dispatch."
                .into()
        }
        "wtforms" | "flask_wtf" => {
            "WTForms performs server-side HTML form rendering and validation. If the migration \
             targets a JSON API, WTForms can be dropped entirely. If server-side HTML rendering \
             is retained, a Go template + validation approach is needed. Please confirm whether \
             the target is a JSON API (forms can be dropped) or retains server-side rendering."
                .into()
        }
        _ => {
            format!(
                "'{}' requires an architectural decision. Please review the usage context and \
                 choose a Go equivalent or flag as a manual post-migration task.",
                pkg
            )
        }
    }
}

// ── HITL resolution ───────────────────────────────────────────────────────────

/// Apply a human-chosen `go_module` to a pending [`DependencyAnalysis`] item
/// and produce a [`ResolvedDependency`].
///
/// `recommended_accepted` is `true` when the human confirmed the pre-selected
/// default (Tier 2 fast-path), `false` when they overrode it (or for Tier 3).
pub fn resolve_dependency(
    analysis: &DependencyAnalysis,
    go_module: &str,
    hitl_item_id: &str,
    recommended_accepted: bool,
) -> ResolvedDependency {
    let go_import_path = analysis
        .options
        .iter()
        .find(|o| o.go_module == go_module)
        .map(|o| o.import_path.clone())
        .unwrap_or_else(|| go_module.to_owned());

    let tier = match analysis.recommended_option {
        Some(_) => DependencyTier::HumanConfirmed {
            recommended: recommended_accepted,
        },
        None => DependencyTier::HumanChosen,
    };

    let rationale = analysis
        .options
        .iter()
        .find(|o| o.go_module == go_module)
        .map(|o| o.tradeoffs.clone())
        .unwrap_or_else(|| {
            format!(
                "Human selected '{}' for '{}'",
                go_module, analysis.python_package
            )
        });

    ResolvedDependency {
        python_package: analysis.python_package.clone(),
        go_module: go_module.to_owned(),
        go_import_path,
        tier,
        rationale,
        hitl_item_id: Some(hitl_item_id.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use verigate_core::{
        DiscoveryArtifactMetadata, PythonDependencyArtifact, PythonDependencyRecord,
    };

    fn make_artifact(pkgs: &[(&str, &str)]) -> PythonDependencyArtifact {
        PythonDependencyArtifact {
            metadata: DiscoveryArtifactMetadata::new("test", "sha256:test"),
            dependencies: pkgs
                .iter()
                .map(|(name, version)| PythonDependencyRecord {
                    package_name: name.to_string(),
                    import_aliases: vec![name.to_string()],
                    usage_sites: vec![],
                    version: Some(version.to_string()),
                })
                .collect(),
        }
    }

    #[test]
    fn tier1_packages_are_auto_resolved() {
        let artifact = make_artifact(&[("requests", "2.31.0"), ("json", ""), ("re", "")]);
        let result = classify_dependencies(&artifact);
        assert_eq!(result.auto_resolved.len(), 3);
        assert!(result.pending_human_review.is_empty());
        assert_eq!(result.auto_resolved[0].python_package, "json");
        assert_eq!(result.auto_resolved[0].tier, DependencyTier::AutoResolved);
    }

    #[test]
    fn tier2_sqlalchemy_gets_recommended_gorm() {
        let artifact = make_artifact(&[("sqlalchemy", "2.0")]);
        let result = classify_dependencies(&artifact);
        assert!(result.auto_resolved.is_empty());
        assert_eq!(result.pending_human_review.len(), 1);
        let analysis = &result.pending_human_review[0];
        assert!(analysis.recommended_option.is_some());
        assert!(analysis
            .recommended_option
            .as_ref()
            .unwrap()
            .contains("gorm"));
        assert!(!analysis.options.is_empty());
    }

    #[test]
    fn tier3_celery_has_no_recommended_option() {
        let artifact = make_artifact(&[("celery", "5.3")]);
        let result = classify_dependencies(&artifact);
        assert!(result.auto_resolved.is_empty());
        assert_eq!(result.pending_human_review.len(), 1);
        let analysis = &result.pending_human_review[0];
        assert!(analysis.recommended_option.is_none());
        assert!(!analysis.consequences.is_empty());
    }

    #[test]
    fn mixed_tiers_are_separated_correctly() {
        let artifact = make_artifact(&[
            ("requests", "2.31"),  // Tier 1
            ("sqlalchemy", "2.0"), // Tier 2
            ("celery", "5.3"),     // Tier 3
        ]);
        let result = classify_dependencies(&artifact);
        assert_eq!(result.auto_resolved.len(), 1);
        assert_eq!(result.pending_human_review.len(), 2);
    }

    #[test]
    fn resolve_dependency_tier2_accepted() {
        let artifact = make_artifact(&[("sqlalchemy", "2.0")]);
        let mut result = classify_dependencies(&artifact);
        let analysis = result.pending_human_review.remove(0);
        let resolved = resolve_dependency(&analysis, "gorm.io/gorm", "review-000001", true);
        assert_eq!(resolved.go_module, "gorm.io/gorm");
        assert_eq!(
            resolved.tier,
            DependencyTier::HumanConfirmed { recommended: true }
        );
        assert_eq!(resolved.hitl_item_id.as_deref(), Some("review-000001"));
    }

    #[test]
    fn classify_unknown_package_becomes_tier2_with_empty_options() {
        let artifact = make_artifact(&[("some_obscure_lib", "1.0")]);
        let result = classify_dependencies(&artifact);
        assert!(result.auto_resolved.is_empty());
        let analysis = &result.pending_human_review[0];
        assert!(analysis.recommended_option.is_none());
        assert!(analysis.options.is_empty());
        assert_eq!(analysis.category, DependencyCategory::Unknown);
    }
}
