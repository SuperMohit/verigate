# VeriGate Task Board 11 — Feature Gaps & Expansion

## Context

35 concepts identified as absent from VeriGate's current implementation. This board converts
every one into a concrete task. Concept numbers in parentheses map back to the gap analysis
table at the bottom of this file.

Dependencies flow top-to-bottom. Milestone 0 is a prerequisite for everything — without it
every new phase is mandatory and cannot be opted out.

---

## Milestone 0 — Pluggable Phase System
*Prerequisite for all new phases. Without this, every phase added from this board is
hardcoded and cannot be disabled.*

### Task 0.1 — Phase Enable/Disable Configuration

**Files:** `crates/engine/src/pipeline_config.rs`, `crates/core/src/model.rs`,
`crates/engine/src/gates.rs`

**Problem:** `WorkflowPhase` is a hardcoded enum. There is no way to say "run SecurityAudit
but skip FinOps" without manually omitting nodes from the `GraphSnapshot` JSON.

**Solution:** add an `enabled_phases` allowlist to `PipelineConfig`. Any phase not in the
list is skipped before execution begins — the node stays in the DAG but is marked `Skipped`,
so downstream skip-propagation (already implemented in the failure policy) handles the rest.

```toml
# verigate.toml
[phases]
enabled = [
    "SECURITY_AUDIT",
    "PRIVACY_AUDIT",
    "BEHAVIORAL_TEST",
    "SPEC_DRIFT",
]
# phases not listed are skipped; omitting [phases] entirely runs all phases
```

Rust side:

```rust
// PipelineConfig gains:
pub phases: PhaseConfig,

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PhaseConfig {
    /// Explicit allowlist. `None` means all phases are enabled.
    pub enabled: Option<Vec<WorkflowPhase>>,
}

impl PhaseConfig {
    pub fn is_enabled(&self, phase: WorkflowPhase) -> bool {
        match &self.enabled {
            None => true,
            Some(list) => list.contains(&phase),
        }
    }
}
```

Executor change: before invoking any agent node, call `phase_config.is_enabled(node.phase)`.
If `false`, record `NodeRunState::Skipped` and continue — no agent is spawned.

`verigate audit` gains check #15: warn if any security-critical phase
(`SecurityAudit`, `SecretScan`, `PrivacyAudit`) is explicitly disabled.

**Acceptance:**
- Pipeline with `enabled = ["SECURITY_AUDIT"]` runs only that phase; all others are
  `Skipped` in the run store
- Omitting `[phases]` runs all phases (no regression)
- `verigate audit` warns when `SecretScan` is not in the enabled list

---

## Milestone 1 — Shared Infrastructure
*Must land before any gate or phase can emit citations, notes, or structured findings.*

### Task 1.1 — Standards Reference Taxonomy (#23)
**File:** `crates/core/src/standards.rs`

Define an enum covering the curated standards used across all phases:

```rust
pub enum Standard {
    OwaspTop10,           // tag: "OWASP"
    CisKubernetes,        // tag: "CIS:K8s"
    CisBenchmark,         // tag: "CIS"
    NistPrivacy,          // tag: "NIST-PF"
    Iso27701,             // tag: "ISO-27701"
    Gdpr,                 // tag: "GDPR"
    Hipaa,                // tag: "HIPAA"
    Ccpa,                 // tag: "CCPA"
    GoogleSre,            // tag: "Google-SRE"
    GoogleEngPractices,   // tag: "Google-EP"
    AwsWellArchitected,   // tag: "AWS-WAF"
    GcpWellArchitected,   // tag: "GCP-WAF"
    AzureWellArchitected, // tag: "Azure-WAF"
    CleanArchitecture,    // tag: "Clean-Arch"
    CleanCode,            // tag: "Clean-Code"
    Solid,                // tag: "SOLID"
    HexagonalArch,        // tag: "Hex-Arch"
    Ddd,                  // tag: "DDD"
    Bdd,                  // tag: "BDD"
    Tdd,                  // tag: "TDD"
    Invest,               // tag: "INVEST"
    Spdx,                 // tag: "SPDX"      — license identifiers
    Dora,                 // tag: "DORA"      — deployment metrics
    DamaDmbok,            // tag: "DAMA"      — data governance
}

impl Standard {
    pub fn tag(&self) -> &'static str { ... }
    pub fn authority(&self) -> &'static str { ... }
    pub fn url(&self) -> &'static str { ... }
}
```

**Acceptance:** all variants compile; `tag()` returns unique strings; unit test covers every
variant.

---

### Task 1.2 — Structured Citations in Gate Output (#6)
**Files:** `crates/core/src/model.rs`, existing gate result structs

Add `Citation` and `Finding` to the core model:

```rust
pub struct Citation {
    pub standard: Standard,
    pub reference: String,  // e.g. "A01:2021", "§164.312(a)", "Art. 25"
}

pub struct Finding {
    pub severity: Severity,         // Error | Warning | Info
    pub message: String,
    pub location: Option<String>,   // "src/auth/token.rs:42"
    pub citations: Vec<Citation>,
}
```

Update all existing gate result types (SecurityAudit, DependencyResolution, Parity) to embed
`Vec<Finding>` in place of plain `String` error fields.

**Acceptance:** serde round-trip test; SecurityAudit gate emits at least one `Finding` with
an `OWASP` citation.

---

### Task 1.3 — Per-phase Notes Files (#24)
**Files:** `crates/engine/src/notes.rs`, `agents/notes/<phase>.notes.md` (seeded empty)

```rust
pub struct NotesStore {
    dir: PathBuf,  // $VERIGATE_AGENTS_DIR/notes/
}

impl NotesStore {
    pub fn load(&self, phase: WorkflowPhase) -> String { ... }
    pub fn append(&self, phase: WorkflowPhase, note: &str) -> Result<()> { ... }
    pub fn list(&self, phase: WorkflowPhase) -> Vec<String> { ... }
    pub fn count(&self, phase: WorkflowPhase) -> usize { ... }
}
```

Rules:
- Notes are append-only; existing content is never overwritten
- Soft limit of 20 items per phase; `append` returns `Err(NotesAtLimit)` when exceeded
- Seed empty `*.notes.md` files for every `WorkflowPhase` variant

**Acceptance:** append/load/count round-trip test; soft-limit test; missing file returns
empty string without error.

---

### Task 1.4 — Immutable Audit Log (#33)
**File:** `crates/engine/src/audit_log.rs`

Append-only log of every significant event in a pipeline run:

```rust
pub enum AuditEvent {
    AgentInvoked  { phase: WorkflowPhase, model: String, run_id: String },
    FindingEmitted { phase: WorkflowPhase, severity: Severity, message_hash: String },
    GateResult    { gate_id: String, verdict: GateVerdict },
    HitlCreated   { item_id: String, reason: String },
    HitlResolved  { item_id: String, decision: HitlDecision, actor: String },
    NoteApproved  { target_phase: WorkflowPhase, message_hash: String },
}
```

- Written to `audit_log(id, run_id, event_type, payload_json, created_at)` in SQLite
- No UPDATE or DELETE ever issued against this table (enforced by the API — no `delete` method)
- `AuditLog::query(run_id) -> Vec<AuditEvent>` for inspection
- Exposed in `verigate inspect --audit <run_id>`

**Acceptance:** write 5 events; verify no API can delete them; query returns them in order.

---

## Milestone 2 — Run Store Extensions
*Enables cross-run intelligence and digest output.*

### Task 2.1 — Cross-run Pattern Detection (#3)
**File:** `crates/engine/src/run_store.rs`

Add to `RunStore`:

```rust
pub struct RecurringFailure {
    pub node_id: String,
    pub gate_id: String,
    pub finding_message_pattern: String,
    pub occurrence_count: u32,
    pub run_ids: Vec<String>,
}

fn recurring_failures(&self, window: u32, min_occurrences: u32) -> Vec<RecurringFailure>;
// Returns gate findings that appeared in >= min_occurrences of the last `window` runs,
// grouped by (node_id, finding message prefix).
```

New SQLite table: `finding_occurrences(run_id, node_id, gate_id, message_hash, message, created_at)`

**Acceptance:** test with 5 synthetic runs — 3 with matching failures → `recurring_failures(5, 2)`
returns that pattern; unrelated failures excluded.

---

### Task 2.2 — Post-run Digest Artifact (#12)
**File:** `crates/engine/src/digest.rs`

After each completed pipeline run, write `run_digest.json` to the run output directory:

```json
{
  "run_id": "...",
  "completed_at": "...",
  "overall_verdict": "Pass | Fail | NeedsReview",
  "phases": [
    {
      "phase": "SECURITY_AUDIT",
      "verdict": "Pass",
      "finding_counts": { "error": 0, "warning": 2, "info": 5 },
      "citations": ["OWASP:A01", "OWASP:A03"]
    }
  ],
  "hitl_decisions": [
    { "item_id": "...", "decision": "Approved", "resolved_at": "..." }
  ],
  "recurring_failures": [],
  "notes_proposals": []
}
```

Also write `archive/<run_id>.md` — human-readable summary of the same data.

**Acceptance:** digest is written for both passing and failing runs; JSON is valid; archive
file exists and contains phase verdicts.

---

### Task 2.3 — Coverage Trend Tracking (#32)
**File:** `crates/engine/src/run_store.rs` (extension)

After each run, record a coverage snapshot:

```rust
pub struct CoverageSnapshot {
    pub run_id: String,
    pub captured_at: DateTime<Utc>,
    pub registry_completeness_pct: f32,   // 0.0–100.0
    pub entity_count: u32,
    pub covered_count: u32,
    pub excluded_count: u32,
}
```

New SQLite table: `coverage_snapshots(run_id, captured_at, completeness_pct, entity_count, covered_count, excluded_count)`

`RunStore::coverage_trend(last_n: u32) -> Vec<CoverageSnapshot>` — ordered by `captured_at`.

Exposed in `verigate inspect --trend` as a sparkline in the TUI and a JSON array in
`--output json` mode.

**Acceptance:** 5 synthetic snapshots inserted; trend query returns them in order; TUI panel
renders without panic.

---

## Milestone 3 — Gate Enhancements
*New gate types and capabilities on top of the existing gate framework.*

### Task 3.1 — Spec Drift Detection (#1)
**File:** `crates/engine/src/gates/spec_drift.rs`

A gate that fires after implementation nodes and diffs the current codebase against
`specs/{feature}/spec.md`:

- Extracts interface contracts and acceptance criteria from the spec (section headers +
  bullet lists)
- For each acceptance criterion, checks whether a corresponding test or implementation
  symbol exists in the discovery artifacts
- Missing coverage → `Finding { severity: Warning, citations: [CleanArchitecture "Component Boundary"] }`
- Changed public interfaces not reflected in spec → `Finding { severity: Error }`

Gate result: `Pass` | `Drift(Vec<Finding>)` | `NoSpec` (treated as `Warning`)

**Acceptance:** test with a spec that has 3 acceptance criteria and a codebase missing one →
gate returns `Drift` with one finding.

---

### Task 3.2 — Burn-rate Alerting / SLO Gate (#21)
**File:** `crates/engine/src/gates/slo.rs`

A delivery-phase gate that checks whether SLI/SLO definitions exist and are well-formed:

- Looks for `slo.yaml` or equivalent in the repo (configurable path)
- Validates: each SLO has an error budget, burn-rate alert thresholds, and an on-call routing
  target
- Missing file → `Finding { severity: Warning, citations: [GoogleSre "Ch. 5"] }`
- Malformed alert thresholds → `Finding { severity: Error }`

**Acceptance:** test with a valid and invalid `slo.yaml`; missing file produces `Warning`.

---

### Task 3.3 — UI / Browser Testing Gate (#22)
**File:** `crates/engine/src/gates/browser_test.rs`

A QA-phase gate that verifies front-end behavioral tests exist and are linked to acceptance
criteria:

- Detects test framework: Playwright (`playwright.config.*`), Cypress (`cypress.config.*`),
  or none
- If detected: checks that at least one test file references each acceptance criterion ID
  from the spec
- If not detected and the project has a `package.json` with a UI framework → `Finding
  { severity: Warning }`
- No UI framework detected → gate skips gracefully

**Acceptance:** test with Playwright config present and one uncovered criterion → one Warning
finding.

---

### Task 3.4 — Chaos / Fuzz / Load Testing Gate (#10)
**File:** `crates/engine/src/gates/resilience_test.rs`

A delivery-phase gate that checks resilience test coverage:

- Chaos: looks for `chaos/` directory or `chaostoolkit.json` / `litmus` manifests
- Fuzz: looks for `fuzz/` targets or `cargo-fuzz` / `atheris` config
- Load: looks for `k6/`, `locust/`, or `gatling/` scripts
- Each absent category → `Finding { severity: Info }` (advisory, not blocking)
- Gate always returns `Pass`; findings are advisory for HITL awareness

**Acceptance:** test with none of the above present → 3 `Info` findings; with all present →
0 findings.

---

### Task 3.5 — API Contract Validation Gate (#28)
**File:** `crates/engine/src/gates/api_contract.rs`

Validates that the implementation matches its declared API contract:

- Detects contract format: OpenAPI (`openapi.yaml`/`swagger.json`), gRPC (`.proto` files),
  AsyncAPI (`asyncapi.yaml`)
- For OpenAPI: runs `vacuum` or `spectral` lint via `Bash` tool to check schema validity;
  compares declared routes against routes found in discovery artifacts
- For proto: checks that generated code matches the committed `.proto` definitions
- Undeclared route in implementation → `Finding { severity: Warning }`
- Route in spec with no implementation → `Finding { severity: Error }`
- No contract file detected → gate skips

**Acceptance:** OpenAPI spec with one undeclared route → Warning; missing implementation
route → Error; no spec file → skip.

---

### Task 3.6 — Breaking Change Detection Gate (#29)
**File:** `crates/engine/src/gates/breaking_change.rs`

Detects semver-violating changes to public APIs between runs:

- Compares the public symbol set in the current discovery artifacts against the previous
  run's artifacts stored in `RunStore`
- Removed public function/type → `Finding { severity: Error, citations: [Solid "Open/Closed"] }`
- Changed function signature → `Finding { severity: Error }`
- New public symbol → `Finding { severity: Info }` (additive, not breaking)
- First run (no prior artifacts) → gate skips

**Acceptance:** test with two artifact snapshots — one removes a public function → Error
finding; one adds a function → Info finding.

---

## Milestone 4 — New Phases
*Each task is a new `WorkflowPhase` variant plus the agent that executes it.*

### Task 4.1 — Spec Generation Phase (#14)
**Files:** `crates/core/src/model.rs` (new variant), `crates/engine/src/agents/spec.rs`

New phase: `WorkflowPhase::SpecGeneration`

Agent behavior:
- Input: free-text feature description (from pipeline config or CLI flag)
- Output: `specs/{feature}/spec.md` with sections: Title, Context, Interface Contracts,
  Acceptance Criteria, Out-of-Scope, Open Questions
- Findings flag: any required section missing from the produced spec
- Citations: INVEST, DDD, Hexagonal Architecture

CLI: `verigate spec "Add OAuth2 login"` — runs only this phase.

**Acceptance:** agent produces a spec file; spec has all required sections; missing-section
finding test.

---

### Task 4.2 — QA / Behavioral Test Phase (#11)
**Files:** new `WorkflowPhase::BehavioralTest`, `crates/engine/src/agents/qa.rs`

Agent behavior:
- Input: `spec.md`, source files (via `Read` tool)
- Output: test files written to `tests/behavioral/`
- Each acceptance criterion in the spec gets a corresponding test skeleton
- Coverage gap analysis: criteria with no test → `Finding { severity: Warning }`
- Tests use the project's existing test framework (detected from config files)
- Citations: BDD, TDD, Google Testing Blog

**Acceptance:** agent produces at least one test file per acceptance criterion; gap finding
fires for an unmatched criterion.

---

### Task 4.3 — Privacy / PII / PHI Audit Phase (#4)
**Files:** new `WorkflowPhase::PrivacyAudit`, `crates/engine/src/agents/privacy.rs`

Agent behavior:
- Input: source files, schema artifacts, `discovery_artifacts`
- Scans for PII field names: `email`, `ssn`, `dob`, `phone`, `address`, `ip_address`,
  `passport`, `credit_card`, and configurable patterns
- Scans for PHI: all PII patterns + `diagnosis`, `medication`, `mrn`, `npi`
- Checks: fields stored unencrypted, transmitted over HTTP, logged in plaintext,
  shared with third-party endpoints without annotation
- Severity: PHI finding → `Error` (HIPAA mandatory); PII without encryption → `Warning`
- Citations: GDPR Art. 25 & Art. 32, HIPAA §164.312, CCPA §1798.100, NIST-PF, ISO-27701

Constitution seed: PII/PHI pattern lists, escalation rules, safe-harbor annotations
(`#[verigate::pii::ok]`).

**Acceptance:** test file with an unencrypted `email` field → Warning; file with `mrn` field
→ Error.

---

### Task 4.4 — Platform / Infrastructure Phase (#8)
**Files:** new `WorkflowPhase::PlatformAudit`, `crates/engine/src/agents/platform.rs`

Agent behavior:
- Input: IaC files (Helm charts, Terraform, k8s manifests), detected via glob
- If no IaC files found → phase skips with `Info` finding
- Runs via `Bash` tool: `kube-score`, `polaris`, `trivy` on manifests (each wrapped in
  availability check — skips tool gracefully if not installed)
- Checks: missing RBAC, no pod security context, no network policy, TLS not enforced,
  privileged containers, root containers
- Citations: CIS Kubernetes Benchmark, NSA/CISA K8s Hardening Guide, AWS/GCP/Azure WAF

**Acceptance:** test with a k8s manifest missing `securityContext` → Warning finding; no IaC
files → phase skips cleanly.

---

### Task 4.5 — Delivery / Operations Phase (#9)
**Files:** new `WorkflowPhase::DeliveryAudit`, `crates/engine/src/agents/delivery.rs`

Agent behavior:
- Input: CI config files (`.github/workflows/`, `.gitlab-ci.yml`), deployment manifests
- Checks deployment strategy: blue-green / canary / A/B defined? No strategy → Warning
- Checks CI pipeline: build, test, lint, security scan steps present?
- Checks observability: Prometheus scrape config, Grafana dashboard, structured logging
- Checks rollback: rollback step or Argo Rollout defined?
- Citations: Google SRE, DORA metrics, CNCF Observability Whitepaper

Sub-tasks (can be built in parallel after phase scaffolding lands):
- **4.5a** — CI/CD audit checks
- **4.5b** — Observability checks
- **4.5c** — Deployment strategy checks

**Acceptance:** CI config with no test step → Warning; no deployment manifest → Info.

---

### Task 4.6 — Incident Response & Post-mortems (#20)
*Sub-task of Delivery phase, can ship separately.*

**File:** `crates/engine/src/agents/incident_response.rs`

- Checks for `runbooks/` directory or `incident-response.md`
- Checks for post-mortem template: `postmortem-template.md`
- Missing → `Finding { severity: Info, citations: [GoogleSre "Ch. 14"] }`
- On `Error`-severity findings in the run history, prompts generation of a post-mortem
  draft via the agent

**Acceptance:** no runbooks dir → Info finding; agent generates a post-mortem stub.

---

### Task 4.7 — Data Governance Phase (#18)
**Files:** new `WorkflowPhase::DataGovernance`, `crates/engine/src/agents/data_governance.rs`

Distinct from cross-DB migration. Focuses on:
- Schema versioning: is there a migration tool? (`alembic`, `flyway`, `liquibase`, `goose`)
- Data quality: are there validation rules / constraints defined in the schema?
- Data lineage: does the schema reference source systems? Is lineage tracked in the discovery
  artifacts?
- Findings: no migration tool → Warning; no constraints on nullable FK columns → Info
- Citations: DAMA-DMBOK, GDPR Art. 30 (records of processing)

**Acceptance:** project with no migration tool → Warning; project with Alembic → Pass.

---

### Task 4.8 — Documentation Phase (#15)
**Files:** new `WorkflowPhase::Documentation`, `crates/engine/src/agents/documentation.rs`

- Checks: `CHANGELOG.md` exists and has an entry for the current version tag
- Checks: public API functions have docstrings (Rust: `///`, Python: `"""`, Go: `//`)
- Checks: `README.md` has Getting Started, Configuration, and API sections
- Generates stubs for missing sections via the agent
- Citations: Google Engineering Practices

**Acceptance:** file with undocumented public function → Warning; missing CHANGELOG → Info.

---

### Task 4.9 — FinOps Phase (#16)
**Files:** new `WorkflowPhase::FinOps`, `crates/engine/src/agents/finops.rs`

- Input: Terraform / CloudFormation / Pulumi files, k8s resource manifests
- Checks: resource requests/limits defined on all containers
- Checks: no over-provisioned instance types (configurable allowlist)
- Checks: no untagged cloud resources (cost attribution tags missing)
- If no IaC → phase skips
- Citations: AWS Well-Architected Cost Pillar, GCP Cost Optimization, Azure Cost Management

**Acceptance:** k8s deployment with no resource limits → Warning; no IaC → phase skips.

---

### Task 4.10 — Accessibility Audit Phase (#17)
**Files:** new `WorkflowPhase::AccessibilityAudit`, `crates/engine/src/agents/accessibility.rs`

- If no UI framework detected → phase skips with Info
- Checks: `axe-core` or `pa11y` config present
- Checks: `aria-label` attributes on interactive elements (static analysis of HTML/JSX/TSX)
- Checks: color contrast annotations or design token definitions
- Checks: keyboard navigation tests in the behavioral test suite
- Citations: WCAG 2.2 (W3C), Section 508

**Acceptance:** JSX file with `<button>` missing `aria-label` → Warning; no UI → skip.

---

### Task 4.11 — License Compliance Phase (#25)
**Files:** new `WorkflowPhase::LicenseCompliance`, `crates/engine/src/agents/license.rs`

- Scans dependency manifests (`Cargo.toml`, `requirements.txt`, `package.json`, `go.mod`)
- For each dependency, resolves its SPDX license identifier using `cargo-deny`, `pip-licenses`,
  `license-checker`, or `go-licenses` (whichever is available)
- Checks configured allowlist/blocklist (e.g. GPL-3.0 blocked for proprietary projects)
- Dependency with unknown license → `Finding { severity: Warning }`
- Dependency with blocked license → `Finding { severity: Error }`
- Citations: SPDX standard

Configurable via `verigate.toml`:
```toml
[license]
allow = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC"]
block = ["GPL-3.0", "AGPL-3.0"]
```

**Acceptance:** project with an MIT dependency → Pass; project with a GPL-3.0 dependency
and block rule → Error finding.

---

### Task 4.12 — Secret / Credential Scanning Phase (#26)
**Files:** new `WorkflowPhase::SecretScan`, `crates/engine/src/agents/secret_scan.rs`

Dedicated phase for credential detection — distinct from the SecurityAudit static analysis
phase which focuses on code patterns.

- Runs `gitleaks` in path-scan mode (not git history mode) + `trufflehog` filesystem scan
- Also runs a built-in regex pass for patterns not covered by tools: JWT tokens, base64-encoded
  PEM keys, `.env` file values committed, private key headers
- Any confirmed secret → `Finding { severity: Error }` — always blocks the pipeline
- Potential secret (high entropy string in config) → `Finding { severity: Warning }`
- Citations: OWASP A02:2021, CIS

**Acceptance:** file containing a hardcoded AWS access key pattern → Error; file with a
random high-entropy string → Warning.

---

## Milestone 5 — Architecture

### Task 5.1 — Side-notes Improvement Cycle (#13)
**Files:** `crates/engine/src/notes.rs` (extends Task 1.3), `crates/engine/src/run_store.rs`

Flow:
1. Any agent can include `notes_proposals: Vec<NoteProposal>` in its output
2. `NoteProposal { target_phase: WorkflowPhase, body: String }` is persisted to
   `note_proposals(run_id, source_phase, target_phase, body, message_hash)` in SQLite
3. A proposal is surfaced as a HITL item only after the same `(target_phase, message_hash)`
   appears in ≥ 2 distinct runs
4. On HITL approval: `NotesStore::append(target_phase, body)` is called
5. Constitution loader merges `<phase>.md` + `<phase>.notes.md` at agent startup
6. Soft limit: `NotesStore::count` checked before append; rejected with `NotesAtLimit` if ≥ 20

**Acceptance:** end-to-end test — insert 2 matching proposals → HITL item created → approve
→ notes file updated → next agent load includes the note; 21st proposal rejected.

---

### Task 5.2 — Auto-delegation / Intent Routing (#19)
**File:** `crates/engine/src/router.rs`

A lightweight classifier that maps free-text or structured input to a `WorkflowPhase`:

```rust
pub fn route(input: &str) -> Vec<WorkflowPhase>;
// Examples:
//   "add OAuth2 login"          → [SpecGeneration, BehavioralTest, SecurityAudit, SecretScan]
//   "check kubernetes security" → [PlatformAudit]
//   "audit PII in user model"   → [PrivacyAudit]
//   "deploy to production"      → [PlatformAudit, DeliveryAudit, SloGate]
//   "check licenses"            → [LicenseCompliance]
```

Implementation: keyword matching first (fast path); fall back to a one-shot Claude
classification call with a small prompt if no keyword matches.

CLI: `verigate run --intent "add OAuth2 login"` — resolves phases then executes them.

**Acceptance:** keyword tests for all phases; Claude fallback path tested with mock runner.

---

### Task 5.3 — Multi-provider Consensus (#5)
**File:** `crates/engine/src/fuzzy.rs` (extends existing `ConsensusNode`)

Extend `FuzzyJudge` to support calling two different model configurations on the same input
and treating disagreement as a signal:

```rust
pub struct MultiProviderPanel {
    pub primary: AgentConfig,    // e.g. claude-opus-4-7
    pub secondary: AgentConfig,  // e.g. claude-sonnet-4-6 with different system prompt
    pub strategy: ConsensusStrategy,
}
```

- Both calls are made concurrently (spawn two threads)
- If both agree → result is returned
- If they disagree on verdict → `ConsensusResult::Disputed(findings_a, findings_b)`
- `Disputed` on a critical gate → auto-escalate to HITL with both finding sets shown

**Acceptance:** test with two mock runners returning different verdicts → `Disputed`; HITL
item created.

---

### Task 5.4 — Policy-as-Code Gate Configuration (#30)
**File:** `crates/engine/src/policy.rs`, `verigate.toml` schema extension

Allow users to define custom gates in `verigate.toml` without writing Rust:

```toml
[[gate]]
id = "no-todo-in-prod"
phase = "SECURITY_AUDIT"
severity = "Warning"
condition = "grep -r 'TODO' src/ --include='*.rs' | wc -l | awk '{exit ($1 > 0)}'"
message = "TODO comments found in production code"
citations = [{ standard = "Clean-Code", reference = "Ch. 4" }]

[[gate]]
id = "min-test-coverage"
phase = "BEHAVIORAL_TEST"
severity = "Error"
condition = "cargo tarpaulin --print-summary 2>&1 | grep -E '[0-9]+\\.[0-9]+%' | awk -F'%' '{exit ($1 < 80)}'"
message = "Test coverage below 80%"
```

- Gates defined in `verigate.toml` are loaded at pipeline start and merged with built-in gates
- `condition` is a shell command; exit 0 = pass, non-zero = fail
- `PolicyGate` wraps the command with the same `SubprocessRunner` used by agents

**Acceptance:** custom gate defined in TOML fires correctly; failing condition produces a
finding with the configured message and citations.

---

### Task 5.5 — Constitution Version History (#35)
**File:** `crates/engine/src/constitution.rs`

Track changes to constitution files so prompt drift is auditable:

- On agent startup, compute SHA-256 of the loaded constitution (base + notes merged)
- Record `constitution_versions(phase, content_hash, loaded_at, run_id)` in SQLite
- `ConstitutionStore::diff(phase, run_id_a, run_id_b) -> Option<String>` — returns a unified
  diff of the two constitutions used in those runs
- `verigate inspect --constitution <phase>` shows the version history table

**Acceptance:** two runs with different notes content → different hashes recorded; `diff`
returns non-empty string; same constitution → same hash.

---

## Milestone 6 — CLI & Integration

### Task 6.1 — Health Audit Command (#7)
**File:** `crates/cli/src/commands/audit.rs`

`verigate audit` prints a structured pass/warn/fail table:

| # | Check | Status |
|---|-------|--------|
| 1 | All phase constitution files exist and are non-empty | |
| 2 | Notes files exist for all phases | |
| 3 | Notes count below soft limit (20) for all phases | |
| 4 | Registry completeness ≥ 80% | |
| 5 | No unresolved HITL items older than 7 days | |
| 6 | All artifacts fresher than last run timestamp | |
| 7 | DAG has no cycles | |
| 8 | DAG has no isolated nodes | |
| 9 | Last run had zero Error-severity findings | |
| 10 | Run store reachable and not locked | |
| 11 | Recurring failures: none in last 5 runs | |
| 12 | Post-run digest exists for last run | |
| 13 | Coverage trend not declining over last 3 runs | |
| 14 | No secret scan Error findings in last run | |

Exit code: 0 = all pass; 1 = any warn; 2 = any fail.

**Acceptance:** all 14 checks implemented; test with a seeded run store covering pass and
fail scenarios for each.

---

### Task 6.2 — Brownfield Bootstrap (#2)
**File:** `crates/cli/src/commands/bootstrap.rs`

`verigate bootstrap [--dir <path>]`

Steps:
1. Run discovery on existing codebase → canonical discovery artifacts
2. Run Spec Generation agent in "infer" mode — reads artifacts and produces `spec.md`
   annotated with `[INFERRED]` on each section
3. Seed coverage registry from discovery artifacts
4. Run `verigate audit` and display the health table
5. Print a summary: what was inferred, what needs human review

**Acceptance:** bootstrap on the existing Python fixture project produces a `spec.md` and a
seeded registry; health audit shows no `Fail` items immediately after bootstrap.

---

### Task 6.3 — Agent Dry-run Mode (#31)
**File:** `crates/cli/src/commands/dryrun.rs`, `crates/engine/src/agent.rs`

`verigate run --dry-run` — executes the full pipeline planning and agent prompt rendering
without invoking Claude or writing any files:

- Plans the DAG as normal
- For each agent node, renders the final prompt template with all variables substituted
- Prints the rendered prompt, model, allowed tools, and estimated token count
- Does not call `SubprocessRunner::run`
- Gate evaluations are skipped; all nodes report `DryRun` status in the TUI

Use case: verify what an agent will be sent before spending tokens.

**Acceptance:** `--dry-run` on a valid pipeline prints rendered prompts for all agent nodes;
no files are written; no Claude subprocess is spawned.

---

### Task 6.4 — SARIF / CI Report Export (#27)
**File:** `crates/cli/src/commands/report.rs` (extension)

Extend `verigate report` with export formats consumable by CI systems:

- `--format sarif` → SARIF 2.1.0 JSON; findings map to `result` objects with `ruleId`
  (from `Citation.standard.tag() + ":" + Citation.reference`), `level`, and `locations`
- `--format junit` → JUnit XML; each gate is a `<testsuite>`, each finding is a
  `<testcase>` with `<failure>` on Error severity
- `--format html` → self-contained HTML report with finding table, trend chart, and
  HITL decision history

CI integration note: add a `verigate-action` GitHub Actions example to `docs/`.

**Acceptance:** SARIF output validates against the SARIF 2.1.0 schema; JUnit output is
parsed by a standard JUnit reader without error; HTML is valid and self-contained.

---

### Task 6.5 — Notification / Webhook Integration (#34)
**File:** `crates/engine/src/notify.rs`

Fire notifications on pipeline events:

```rust
pub enum NotifyTrigger {
    GateFailed,
    HitlCreated,
    HitlStale { older_than_days: u32 },
    RunCompleted,
    RecurringFailureDetected,
}

pub struct NotifyConfig {
    pub trigger: NotifyTrigger,
    pub channel: NotifyChannel,
}

pub enum NotifyChannel {
    Webhook { url: String, headers: BTreeMap<String, String> },
    SlackWebhook { url: String },
    Email { to: String, smtp: SmtpConfig },
}
```

Configured in `verigate.toml`:
```toml
[[notify]]
trigger = "GateFailed"
channel = "webhook"
url = "https://hooks.example.com/verigate"
```

- Notifications are best-effort (failure to notify does not fail the run)
- Payload is the relevant section of `run_digest.json`

**Acceptance:** webhook channel fires on `GateFailed`; test with an HTTP mock server;
notification failure does not affect run exit code.

---

## Task order summary

```
0.1 Pluggable Phase System     (prerequisite for all new phases)
        ↓
1.1 Standards Taxonomy
1.2 Structured Citations      (needs 1.1)
1.3 Per-phase Notes Files
1.4 Immutable Audit Log
        ↓
2.1 Cross-run Pattern Detection
2.2 Post-run Digest            (needs 2.1)
2.3 Coverage Trend Tracking
        ↓
3.1 Spec Drift Gate            (needs 1.2)
3.2 SLO Gate                   (needs 1.2)
3.3 Browser Test Gate          (needs 1.2)
3.4 Chaos/Fuzz/Load Gate       (needs 1.2)
3.5 API Contract Gate          (needs 1.2)
3.6 Breaking Change Gate       (needs 1.2, 2.1)
        ↓
4.1  Spec Generation Phase     (needs 1.2)
4.2  QA / Behavioral Phase     (needs 4.1)
4.3  Privacy / PII Phase       (needs 1.2)
4.4  Platform / Infra Phase    (needs 1.2)
4.5  Delivery / Ops Phase      (needs 1.2)
4.6  Incident Response         (needs 4.5)
4.7  Data Governance Phase     (needs 1.2)
4.8  Documentation Phase       (needs 1.2)
4.9  FinOps Phase              (needs 1.2)
4.10 Accessibility Phase       (needs 1.2)
4.11 License Compliance Phase  (needs 1.2)
4.12 Secret Scan Phase         (needs 1.2)
        ↓
5.1 Side-notes Cycle           (needs 1.3, 2.1, all phase agents)
5.2 Auto-delegation Router     (needs all phases defined)
5.3 Multi-provider Consensus   (needs 1.2)
5.4 Policy-as-Code Gates       (needs 1.2)
5.5 Constitution Version History (needs 1.3, 1.4)
        ↓
6.1 Health Audit Command       (needs 2.1, 2.2, 2.3, 1.3)
6.2 Brownfield Bootstrap       (needs 4.1, discovery)
6.3 Agent Dry-run Mode         (independent)
6.4 SARIF / CI Report Export   (needs 2.2)
6.5 Notification / Webhook     (needs 2.2)
```

---

## Concept coverage map

| # | Concept | Category | Task |
|---|---------|----------|------|
| 1 | Spec Drift Detection | Gate | 3.1 |
| 2 | Brownfield Bootstrap | CLI | 6.2 |
| 3 | Cross-run Pattern Detection | Run Store | 2.1 |
| 4 | Privacy / PII / PHI Audit Phase | Phase | 4.3 |
| 5 | Multi-provider Consensus | Verification | 5.3 |
| 6 | Structured Citations in Gate Output | Gate Output | 1.2 |
| 7 | Health Audit Command | CLI | 6.1 |
| 8 | Platform / Infrastructure Phase | Phase | 4.4 |
| 9 | Delivery / Operations Phase | Phase | 4.5 |
| 10 | Chaos / Fuzz / Load Testing Gates | Gate | 3.4 |
| 11 | QA / Behavioral Test Phase | Phase | 4.2 |
| 12 | Post-run Digest Artifact | Output | 2.2 |
| 13 | Side-notes Improvement Cycle | Architecture | 5.1 |
| 14 | Spec Generation Phase | Phase | 4.1 |
| 15 | Documentation Phase | Phase | 4.8 |
| 16 | FinOps Phase | Phase | 4.9 |
| 17 | Accessibility Audit Phase | Phase | 4.10 |
| 18 | Data Governance Phase | Phase | 4.7 |
| 19 | Auto-delegation / Intent Routing | Architecture | 5.2 |
| 20 | Incident Response & Post-mortems | Phase | 4.6 |
| 21 | Burn-rate Alerting / SLO Gate | Gate | 3.2 |
| 22 | UI / Browser Testing Gate | Gate | 3.3 |
| 23 | Standards Reference Taxonomy | Output | 1.1 |
| 24 | Per-phase Notes Files | Architecture | 1.3 |
| 25 | License Compliance Scanning | Phase | 4.11 |
| 26 | Secret / Credential Scanning | Phase | 4.12 |
| 27 | SARIF / CI Report Export | CLI | 6.4 |
| 28 | API Contract Validation | Gate | 3.5 |
| 29 | Breaking Change Detection | Gate | 3.6 |
| 30 | Policy-as-Code Gate Configuration | Architecture | 5.4 |
| 31 | Agent Dry-run Mode | CLI | 6.3 |
| 32 | Coverage Trend Tracking | Run Store | 2.3 |
| 33 | Immutable Audit Log | Infrastructure | 1.4 |
| 34 | Notification / Webhook Integration | CLI | 6.5 |
| 35 | Constitution Version History | Architecture | 5.5 |
