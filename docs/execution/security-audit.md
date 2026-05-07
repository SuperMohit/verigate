# Security Audit Phase

The `SecurityAudit` phase runs static analysis and Python AST-derived security checks against the generated Go codebase immediately after integration tests pass and before parity verification.  It is a `WorkflowPhase::SecurityAudit` node in the pipeline graph.

## Purpose

The discovery phase seeds a `SecurityInventoryArtifact` derived from the Python AST (auth decorators, hardcoded secrets, unparameterized SQL patterns).  The security audit phase verifies that the generated Go code:

1. Carries no HIGH or CRITICAL security findings according to `gosec`
2. Has no SA-class (correctness) issues according to `staticcheck`
3. Does not silently discard errors in critical packages per `errcheck`

A Claude SDK agent reviews the combined findings and proposes remediation.  A human reviewer may intercept the report before parity runs.

## Static Analysis Tools

| Tool | Language | What it checks | Blocking severity |
|---|---|---|---|
| `gosec` | Go | Security anti-patterns (SQL injection, hardcoded credentials, unsafe calls) | HIGH, CRITICAL |
| `staticcheck` | Go | Correctness issues (SA\* rule class) | ERROR |
| `errcheck` | Go | Unhandled error return values | ERROR (in `internal/repo`, `internal/handlers` only) |
| `bandit` | Python | Python source security issues (informational; run on the Flask source) | WARNING only |
| `mypy` | Python | Type correctness of Python source | WARNING only |

`bandit` and `mypy` run against the **source** Flask project during discovery.  `gosec`, `staticcheck`, and `errcheck` run against the **generated** Go project during the security audit phase.

## Artifact: `security_audit_report.json`

The phase writes a single artifact that merges all tool outputs:

```json
{
  "gosec":        { "tool": "gosec",        "success": true, "findings": [...] },
  "staticcheck":  { "tool": "staticcheck",  "success": true, "findings": [...] },
  "errcheck":     { "tool": "errcheck",     "success": true, "findings": [...] },
  "agent_summary": "..."
}
```

Each `StaticAnalysisReport` has the shape:

```json
{
  "tool": "<name>",
  "success": true,
  "findings": [
    {
      "rule":      "G401",
      "message":   "Use of weak cryptographic primitive",
      "severity":  "High",
      "file_path": "internal/handlers/auth.go",
      "line":      42
    }
  ],
  "type_coverage_pct": null
}
```

`FindingSeverity` variants (in ascending order): `Info` → `Warning` → `Medium` → `High` → `Critical`.

## Discovery Seed: `security_inventory.json`

The Python AST extractor populates a `SecurityInventoryArtifact` during the discovery phase:

```json
{
  "metadata": { ... },
  "auth_requirements": [
    {
      "endpoint_id":        "endpoint.get_profile",
      "auth_decorator":     "login_required",
      "handler_function_id": "fn.get_profile",
      "span":               { "start_byte": 120, "end_byte": 145 }
    }
  ],
  "hardcoded_secrets": [
    {
      "secret_id":   "secret.0",
      "lhs_name":    "SECRET_KEY",
      "rhs_snippet": "\"hunter2\"",
      "file_path":   "app/config.py",
      "line":        7
    }
  ],
  "unparameterized_sql_sites": ["raw_query.py:34"]
}
```

The `gate.discovery.auth_coverage_seed` gate reads this artifact and emits a WARNING when it is missing; the count is used as a baseline for the auth coverage check that runs post-generation.

## Gates

### `gate.discovery.auth_coverage_seed`

- **Node**: `node.discovery`
- **Severity**: WARNING
- **Logic**: Reads `security_inventory.json`.  Passes if the file exists and `auth_requirements` is non-empty; emits a warning if the file is absent (tool unavailable or no auth decorators found).
- **Gate type**: `evaluate_gate()` branch in the CLI executor (reads `materialized` artifacts directly).

### `gate.security_audit.gosec`

- **Node**: `node.security_audit`
- **Severity**: ERROR (blocks pipeline)
- **Logic**: Reads `security_audit_report.json`, inspects the `gosec` sub-report.  Fails if any finding has severity `High` or `Critical`.
- **Gate type**: `StaticAnalysisGate { blocking_severity: "High" }` — implemented as a `DeterministicGate`.

### `gate.security_audit.staticcheck`

- **Node**: `node.security_audit`
- **Severity**: ERROR (blocks pipeline)
- **Logic**: Reads `security_audit_report.json`, inspects the `staticcheck` sub-report.  Fails if any finding rule starts with `SA` (correctness class).
- **Gate type**: `StaticAnalysisGate { blocking_severity: "Error" }`.

### `gate.security_audit.errcheck`

- **Node**: `node.security_audit`
- **Severity**: ERROR (blocks pipeline)
- **Logic**: Reads `security_audit_report.json`, inspects the `errcheck` sub-report.  Fails if any finding's `file_path` contains `internal/repo` or `internal/handlers`.  Findings in other packages are tolerated (WARNING).
- **Gate type**: `ErrorHandlingCoverageGate` — implemented as a `DeterministicGate`.

## Agent Role

The SDK agent receives a task file containing:

- The combined tool JSON (gosec + staticcheck + errcheck findings)
- A directive to propose remediation for each HIGH/CRITICAL/ERROR finding
- Constraints: must not propose changing the Go module path, must not suppress linter rules with `//nolint` without justification

The agent writes its response to a file that is merged into `security_audit_report.json` under the `agent_summary` key.  If the agent call fails or the output file is missing, the raw tool output is stored without a summary — the gate evaluation proceeds regardless.

## HITL Flow

If any ERROR gate in `node.security_audit` fails, the failure policy (`docs/execution/failure-policy.md`) routes the run to `HoldForReview`.  The reviewer sees:

1. The full `security_audit_report.json` artifact
2. The agent's remediation summary (if present)
3. The specific gate(s) that failed and their finding counts

The reviewer can:

- **Approve** — accept the findings as tolerable and proceed to parity
- **Reject** — halt the run; the Go generation node is re-queued after the source is fixed
- **Retry** — re-run `node.security_audit` (useful when a tool was temporarily unavailable)

## Severity Disposition Table

| Tool | Finding severity | Default disposition |
|---|---|---|
| gosec | CRITICAL | BLOCK (ERROR gate) |
| gosec | HIGH | BLOCK (ERROR gate) |
| gosec | MEDIUM | WARNING (logged, does not block) |
| gosec | LOW / INFO | Ignored |
| staticcheck | SA\* (correctness) | BLOCK (ERROR gate) |
| staticcheck | S1\*, ST1\* | WARNING |
| errcheck | `internal/repo`, `internal/handlers` | BLOCK (ERROR gate) |
| errcheck | other packages | WARNING |
| bandit | any | WARNING (discovery phase only) |
| mypy | any | WARNING (discovery phase only) |

## Tool Availability

All five tools are optional at runtime.  If a tool binary is not found (`which gosec` fails), the runner returns a single `Warning` finding with the message `TOOL_UNAVAILABLE: <tool>`.  The corresponding gate treats a TOOL_UNAVAILABLE finding as a WARNING rather than a blocking failure, allowing pipelines to run on machines where not all tools are installed.

Set `VERIGATE_REQUIRE_SECURITY_TOOLS=1` to promote tool-unavailability to an ERROR.
