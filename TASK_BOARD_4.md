# VeriGate Task Board 4 — Security & Static Analysis

## Security Discovery (Python source)

| # | Task | Status |
|---|------|--------|
| 1 | Add `AuthRequirementRecord`, `HardcodedSecretRecord`, `SecurityInventoryArtifact` to `crates/core/src/discovery.rs` | `done` |
| 2 | Extend tree-sitter extractor to detect auth decorators (`@login_required`, `@jwt_required`, `@requires_auth`, etc.) on endpoints and populate `auth_requirements` | `done` |
| 3 | Detect hardcoded secret candidates — assignments where LHS matches `SECRET`, `KEY`, `PASSWORD`, `TOKEN`, `API_KEY` and RHS is a string literal (not `os.environ`) | `done` |
| 4 | Flag unparameterized raw SQL — raw SQL sites where the SQL text contains string concat (`+` operator or `%` formatting without bound params) | `done` |
| 5 | Write `security_inventory.json` to disk in `phase_discovery` and include it in discovery manifest | `done` |

## Static Analysis Types & Runners

| # | Task | Status |
|---|------|--------|
| 6  | Add `FindingSeverity`, `StaticAnalysisFinding`, `StaticAnalysisReport` types to `crates/core/src/discovery.rs` | `done` |
| 7  | Implement `run_bandit(source_dir) -> StaticAnalysisReport` in `phase_agents.rs` — runs `bandit -r . -f json`, parses findings | `done` |
| 8  | Implement `run_mypy(source_dir) -> StaticAnalysisReport` in `phase_agents.rs` — runs `mypy . --ignore-missing-imports`, captures type coverage % | `done` |
| 9  | Implement `run_gosec(go_src_dir) -> StaticAnalysisReport` in `phase_agents.rs` — runs `gosec -fmt json ./...`, parses severity | `done` |
| 10 | Implement `run_staticcheck(go_src_dir) -> StaticAnalysisReport` in `phase_agents.rs` — runs `staticcheck -f json ./...` | `done` |
| 11 | Implement `run_errcheck(go_src_dir) -> StaticAnalysisReport` in `phase_agents.rs` — runs `errcheck ./...`, flags unhandled errors in `repo/` and `handlers/` | `done` |
| 12 | Export all new runner functions and types from `crates/engine/src/lib.rs` | `done` |

## Security & Static Analysis Gates

| # | Task | Status |
|---|------|--------|
| 13 | Add `StaticAnalysisGate` to `gates.rs` — generic gate that fails when any finding meets or exceeds a configurable `blocking_severity` threshold | `done` |
| 14 | Add `AuthCoverageGate` to `gates.rs` — payload `{ "required_auth_endpoints": [...], "go_middleware_wired": [...] }`, fails if any auth-required endpoint has no Go middleware match | `done` |
| 15 | Add `SecretLeakGate` to `gates.rs` — greps generated Go files for known secret patterns (`SECRET_KEY`, `PASSWORD`, `API_KEY` as string literals), fails on any match | `done` |
| 16 | Add `ErrorHandlingCoverageGate` to `gates.rs` — fails if `errcheck` reports unhandled errors in `internal/repo/` or `internal/handlers/` packages | `done` |

## New Pipeline Phase: SECURITY_AUDIT

| # | Task | Status |
|---|------|--------|
| 17 | Add `SecurityAudit` variant to `WorkflowPhase` enum in `crates/core/src/model.rs` (serializes as `"SECURITY_AUDIT"`) | `done` |
| 18 | Implement `phase_security_audit` in CLI — runs `gosec` + `staticcheck` + `errcheck` on `go_src/`, writes `security_audit_report.json` | `done` |
| 19 | Add `SecurityAudit` match arm in `cmd_run_real_impl` executor loop | `done` |
| 20 | Add `WorkflowPhase::SecurityAudit` match arm in TUI node renderer (if applicable) | `done` |

## Pipeline JSON & Examples

| # | Task | Status |
|---|------|--------|
| 21 | Insert `node.security_audit` into `flask_pipeline.json` DAG between `INTEGRATION` and `PARITY_GATE` with gates: `gate.security_audit.gosec`, `gate.security_audit.staticcheck`, `gate.security_audit.errcheck` | `done` |
| 22 | Insert `node.security_audit` into `flask_mongo_pipeline.json` DAG (same position, same gates) | `done` |
| 23 | Add `gate.discovery.auth_coverage_seed` to discovery node in both pipelines — records auth-required endpoint count so downstream gate has a baseline | `done` |
| 24 | Add agent config for `node.security_audit` in both pipeline JSONs — prompt instructs Claude to review `security_audit_report.json` and produce remediation suggestions | `done` |

## Severity Policy

| # | Task | Status |
|---|------|--------|
| 25 | Document severity disposition table in `docs/execution/security-audit.md`: gosec HIGH/CRITICAL → BLOCK, gosec MEDIUM → WARNING, staticcheck SA* → BLOCK, staticcheck S* → WARNING, errcheck in repo/handlers → BLOCK, bandit HIGH → BLOCK, mypy coverage < 60% → WARNING | `done` |
| 26 | Update `docs/README.md` to reference `execution/security-audit.md` | `done` |
