# VeriGate Task Board 10 — Agent Layer

## Context

VeriGate has execution plumbing (`ClaudeCodeAgent`, `SdkTaskRunner`, `AgentConfig`) but no
agent-level abstraction: no named roles, no enforcement domains, no per-agent constitutions,
no structured output schema. This board builds the agent layer from scratch — a `VgAgent`
trait on top of the existing runner infrastructure, then eight concrete agents each owning a
specific SDLC phase, plus the cross-cutting concerns that make them useful together.

Agents are ordered by dependency: the foundation must land first, then agents can be built in
any order, then orchestration and cross-cutting on top.

---

## Milestone 1 — Agent Foundation

These tasks establish the shared abstraction that all concrete agents will implement.

### Task 1.1 — `VgAgent` trait

Define the trait in `crates/engine/src/agent_trait.rs`:

```rust
pub trait VgAgent: Send + Sync {
    fn role(&self) -> AgentRole;
    fn allowed_tools(&self) -> &[&str];
    fn system_prompt(&self) -> &str;       // loaded from constitution file
    fn run(&self, ctx: AgentContext) -> Result<AgentReport, AgentError>;
}
```

- `AgentRole` — enum with one variant per agent (Spec, Developer, QA, Security, Privacy,
  CodeReview, Platform, Delivery, Operator)
- `AgentContext` — input bag: phase artifacts JSON, prior run digest, notes file contents
- `AgentReport` — structured output: `verdict` (Pass/Fail/NeedsReview), `findings` (vec of
  `Finding`), `notes_proposals` (advisory notes for upstream agents)

**Acceptance:** trait compiles; `AgentRole`, `AgentContext`, `AgentReport`, `Finding` are
`Serialize`/`Deserialize`; unit test constructs a mock agent and calls `run`.

---

### Task 1.2 — `Finding` with structured citations

Add to `crates/core/src/model.rs`:

```rust
pub struct Finding {
    pub severity: Severity,           // Error | Warning | Info
    pub message: String,
    pub location: Option<String>,     // file:line if applicable
    pub citations: Vec<Citation>,
}

pub struct Citation {
    pub standard: String,   // e.g. "OWASP", "CIS", "GDPR", "Google SRE"
    pub reference: String,  // e.g. "A01:2021", "Benchmark v1.8 §5.2", "Art. 25"
}
```

All existing gate result structs should embed `Vec<Finding>` rather than plain strings.

**Acceptance:** serde round-trip test; at least one existing gate (SecurityAudit) updated to
emit `Finding` with a citation.

---

### Task 1.3 — Constitution loader

Each agent loads its system prompt from a file at startup rather than hardcoding it.

- Convention: `agents/constitutions/<role>.md` (e.g. `agents/constitutions/security.md`)
- `ConstitutionLoader::load(role: AgentRole) -> Result<String>` reads from that path,
  relative to the binary's working directory or a `VERIGATE_AGENTS_DIR` env var
- Missing file → `AgentError::MissingConstitution`
- Seed empty constitution files for all eight roles as part of this task

**Acceptance:** loader test with a temp file; `VERIGATE_AGENTS_DIR` override works.

---

### Task 1.4 — `AgentReport` → run store

Extend `RunStore` to persist `AgentReport` per node per run:

- New table: `agent_reports(run_id, node_id, role, verdict, report_json, created_at)`
- `RunStore::save_agent_report(run_id, node_id, report: &AgentReport)`
- `RunStore::load_agent_report(run_id, node_id) -> Option<AgentReport>`

**Acceptance:** round-trip test; existing run store tests still pass.

---

## Milestone 2 — Concrete Agents

Each agent lives in its own file under `crates/engine/src/agents/`. Every agent:
- Implements `VgAgent`
- Loads its constitution from the loader (Task 1.3)
- Returns `AgentReport` with at least one `Finding` + `Citation`
- Has a mock-runner unit test

Agents can be built in any order after Milestone 1 is complete.

---

### Task 2.1 — Spec Agent

**File:** `crates/engine/src/agents/spec.rs`

**Role:** Given a feature description or existing codebase, produce a formal spec.

**Inputs (AgentContext):**
- `feature_description` — free text intent
- `discovery_artifacts` — optional; present for brownfield bootstrap

**Outputs (AgentReport):**
- `spec.md` written to `specs/{feature}/spec.md`
- Findings flag missing: acceptance criteria, interface contracts, component boundaries
- Citations: INVEST, DDD (Evans), Hexagonal Architecture

**Constitution seeds:** role, output format, required spec sections (title, context, interface
contracts, acceptance criteria, out-of-scope, open questions).

---

### Task 2.2 — Developer Agent

**File:** `crates/engine/src/agents/developer.rs`

**Role:** Implement from spec using TDD and ports-and-adapters.

**Inputs:** `spec.md`, `discovery_artifacts`

**Outputs:**
- Implementation files written to disk via `SdkTaskRunner` with `Read/Write/Bash` tools
- Findings flag: cross-component imports, missing interface definitions, no tests written
- Citations: SOLID (Martin), Clean Architecture (Martin), TDD (Beck)

---

### Task 2.3 — QA Agent

**File:** `crates/engine/src/agents/qa.rs`

**Role:** Generate behavioral tests traceable to acceptance criteria in the spec.

**Inputs:** `spec.md`, implementation files (via `Read` tool)

**Outputs:**
- Test files written to disk
- Findings flag: uncovered acceptance criteria, missing integration tests, no E2E path
- Citations: BDD (North), Google Testing Blog

---

### Task 2.4 — Security Agent

**File:** `crates/engine/src/agents/security.rs`

Wraps the existing `SecurityAuditPhase` logic but lifts it into the `VgAgent` interface.

**Inputs:** source files, `discovery_artifacts`

**Outputs:**
- Runs gosec / staticcheck / bandit / semgrep (already wired) via `Bash` tool
- Findings → `Finding` structs with OWASP citations
- All existing severity disposition logic preserved

**This task is mostly a refactor** — move existing `SecurityAudit` output into `AgentReport`.

---

### Task 2.5 — Privacy Agent

**File:** `crates/engine/src/agents/privacy.rs`

**Role:** Detect PII/PHI in code, schemas, and data flows; flag regulatory violations.

**Inputs:** source files, schema artifacts, `discovery_artifacts`

**Outputs:**
- Findings: PII field names in models, unencrypted transmission paths, third-party data
  sharing without consent surface
- Severity escalation: any PHI finding → `Error` (HIPAA)
- Citations: GDPR (Art. 25, Art. 32), HIPAA (§164.312), CCPA, NIST Privacy Framework,
  ISO-27701

**Constitution seeds:** definition of PII vs PHI, escalation rules, safe-harbor patterns.

---

### Task 2.6 — Code Review Agent

**File:** `crates/engine/src/agents/code_review.rs`

**Role:** Multi-model review across 8 domains; detect spec drift.

**Inputs:** diff or file list, `spec.md`, `discovery_artifacts`

**Review domains:**
1. Correctness
2. Test coverage
3. SOLID / Clean Architecture
4. Security (surface only — Security Agent owns the deep scan)
5. Performance
6. API contract stability
7. Dependency direction
8. **Spec Drift** — does the implementation match `spec.md`?

**Multi-model:** runs two `ClaudeCodeAgent` calls with different temperatures or system
prompts; merges findings; disagreements on Domain 8 auto-escalate to HITL.

**Citations:** Clean Code (Martin), Google Engineering Practices, SOLID.

---

### Task 2.7 — Platform Agent

**File:** `crates/engine/src/agents/platform.rs`

**Role:** Infrastructure and Kubernetes security validation.

**Inputs:** IaC files (Helm, Terraform, k8s manifests), `discovery_artifacts`

**Outputs:**
- Runs kube-score / polaris / trivy on manifests via `Bash` tool if present; skips
  gracefully if no IaC files detected
- Findings: missing RBAC, missing pod security context, no network policy, TLS not enforced
- Citations: CIS Kubernetes Benchmark, NSA/CISA Kubernetes Hardening Guide, cloud
  Well-Architected Frameworks (AWS/GCP/Azure)

---

### Task 2.8 — Delivery Agent

**File:** `crates/engine/src/agents/delivery.rs`

**Role:** Deployment strategy, CI/CD, and observability readiness.

**Inputs:** CI config files (`.github/workflows`, `.gitlab-ci.yml`), deployment manifests,
`discovery_artifacts`

**Outputs:**
- Findings: no deployment strategy defined, missing health checks, no SLI/SLO definitions,
  no rollback mechanism, observability gaps (missing metrics/tracing/logging)
- Citations: Google SRE (Beyer et al.), DORA metrics, CNCF observability whitepaper

---

### Task 2.9 — Operator Agent

**File:** `crates/engine/src/agents/operator.rs`

**Role:** Background bookkeeping — not a phase agent, runs after pipeline completion.

**Responsibilities:**
- Generate `run_digest.json` combining all `AgentReport`s from the run
- Write human-readable `archive/{run_id}.md` summarising phase verdicts, findings count,
  HITL decisions, and overall pass/fail
- Health checks: HITL queue age, artifact freshness, registry completeness

**Does not block the pipeline** — runs asynchronously after the Pre-Merge gate closes.

---

## Milestone 3 — Workflow Gates

Wire agents into VeriGate's gate framework (`gates.rs`) as named, sequenced checkpoints.

### Task 3.1 — Pre-Implementation gate

Gate fires before any phase node executes. Checks:
- `spec.md` exists for the feature under test → if missing, invoke Spec Agent automatically
- Spec has required sections (acceptance criteria, interface contracts)

Result: `Pass` continues pipeline; `Fail` halts with `MissingSpec` reason.

---

### Task 3.2 — Post-Implementation gate (parallel)

After implementation nodes complete, run QA + Security + Privacy + Code Review agents in
parallel (use `rayon` or `tokio::join`). Collect all four `AgentReport`s.

- Any `Error`-severity finding in any report → gate `Fail`
- All `Warning` → gate `NeedsReview` → HITL queue
- All `Pass` → gate `Pass`

---

### Task 3.3 — Pre-Merge gate

Aggregates Post-Implementation gate results + user HITL decisions. Presents a summary to
the user via `hitl list`. Gate passes only when:
- No unresolved HITL items remain
- No `Error`-severity findings across all agent reports

---

### Task 3.4 — Pre-Deployment gate

Runs Platform Agent + Delivery Agent. Same pass/fail logic as Post-Implementation gate.
Only fires when IaC or CI config files are present in the change set.

---

## Milestone 4 — Cross-cutting

### Task 4.1 — Side-notes improvement cycle

- Each `AgentReport` includes `notes_proposals: Vec<NoteProposal>`
- `NoteProposal { target_agent: AgentRole, body: String, evidence_run_ids: Vec<String> }`
- `RunStore` tracks proposals; a proposal is surfaced to HITL only after it appears in 2+
  distinct runs
- On approval, the note is appended to `agents/constitutions/<role>.notes.md`
- Constitution loader merges `<role>.md` + `<role>.notes.md` at startup

**Acceptance:** end-to-end test: insert two matching proposals into run store → HITL item
created → approve → notes file updated → next agent load includes the note.

---

### Task 4.2 — Cross-run pattern detection

Extend `RunStore` with a query:

```rust
fn recurring_failures(&self, window: u32) -> Vec<RecurringFailure>
// Returns gate failures that appeared in >= 2 of the last `window` runs,
// grouped by node_id + finding message pattern.
```

Surfaced in `verigate inspect` output and fed into side-notes proposals.

---

### Task 4.3 — Brownfield bootstrap

New CLI subcommand: `verigate bootstrap`

- Runs Spec Agent in "bootstrap mode" (flag in `AgentContext`)
- Agent reads existing source files via `Read` tool, infers intent, produces `spec.md`
- Runs discovery to produce canonical artifacts
- Seeds coverage registry from those artifacts
- Writes a summary of what was inferred and what needs human review

---

### Task 4.4 — `verigate audit` health command

New CLI subcommand: `verigate audit`

Runs a structured 10-item health check and prints a pass/warn/fail table:

| Check | Status |
|-------|--------|
| All phases have a constitution file | |
| Registry completeness ≥ 80% | |
| No HITL items older than 7 days | |
| All artifacts fresher than last run | |
| DAG has no cycles | |
| DAG has no isolated nodes | |
| Last run had zero Error-severity findings | |
| Side-notes proposals are below soft limit (20) | |
| Constitution files are non-empty | |
| Run store is reachable and not locked | |

---

### Task 4.5 — Standards reference taxonomy

Add `crates/core/src/standards.rs`:

```rust
pub enum Standard {
    Owasp,
    CisKubernetes,
    Gdpr,
    Hipaa,
    Ccpa,
    NistPrivacy,
    Iso27701,
    GoogleSre,
    GoogleEngPractices,
    CleanArchitecture,
    Solid,
    Bdd,
    Tdd,
    Invest,
    Ddd,
    // ...
}

impl Standard {
    pub fn authority(&self) -> &str { ... }
    pub fn tag(&self) -> &str { ... }     // e.g. "OWASP", "CIS", "GDPR"
}
```

All `Citation` structs in agent output should use `Standard::tag()` values for consistency.

---

## Task order summary

```
1.1 VgAgent trait
1.2 Finding + Citation
1.3 Constitution loader
1.4 AgentReport → run store
        ↓
2.1–2.9  Concrete agents (parallel, any order)
        ↓
3.1–3.4  Workflow gates
        ↓
4.1–4.5  Cross-cutting (parallel, any order)
```

---

## What is explicitly out of scope

| Area | Reason |
|------|--------|
| FinOps (cloud cost, right-sizing) | No cloud billing API access |
| Accessibility audit (WCAG) | No UI in current scope |
| Documentation generation | Separate concern, lower priority |
| External model providers (GPT, Gemini) | Multi-model in Task 2.6 uses two Claude calls with different params; true cross-provider is a later milestone |
