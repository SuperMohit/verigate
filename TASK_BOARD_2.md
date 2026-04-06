# VeriGate Task Board 2 — Milestone 8: Real Execution, HITL, and TUI

Continues from [TASK_BOARD.md](./TASK_BOARD.md) (Milestones 1–7, VG-001 through VG-044).

Status legend: `TODO`, `IN_PROGRESS`, `BLOCKED`, `DONE`

---

## Context

Milestone 7 wired up real Claude agents but left three fundamental gaps:

1. **Gate enforcement is missing** — gate results are recorded in SQLite but never used to block downstream nodes. A failed `ERROR`-severity gate on the mapping phase does not stop restructure from running with bad input.
2. **Agent input is naïve** — every agent receives the full 154 KB discovery manifest injected into the prompt via `claude -p` (no tool access, 8 K token output cap). Agents cannot read files, write files, compile code, or iterate on errors.
3. **Human has no surface** — the HITL queue is in-memory only and disappears on process exit. There is no UI, no persistence, and no way for a human to approve, retry, or reject a queued item.

Milestone 8 fixes all three gaps and adds a TUI as the human interaction layer.

---

## Milestone 8 Board

| ID | Status | Track | Task | Deliverable | Acceptance Criteria |
|---|---|---|---|---|---|
| VG-045 | DONE | Execution | Fix gate enforcement in executor loop | After evaluating gates for each node, check `ERROR`-severity failures; mark all remaining nodes `Skipped` and stop the loop | A failing `gate.mapping.forward_coverage` prevents restructure from running; `verigate inspect` shows downstream nodes as `Skipped` |
| VG-046 | DONE | HITL | Persist HITL queue to SQLite | Add `hitl_queue` table (item ID, reason JSON, status, decision, rationale, created\_at); write on `enqueue` and `resolve`; survive process restart | A HITL item enqueued in run N is visible in `verigate hitl list` after the process exits and restarts |
| VG-047 | DONE | UX | Add `hitl` subcommands to CLI | `verigate hitl list [--run-id]` and `verigate hitl resolve <item-id> <approve\|retry\|reject> [--rationale "…"]` | Human can view pending items and record decisions from the terminal; decisions persist to SQLite |
| VG-048 | DONE | Discovery | Fix discovery scope — exclude non-source directories | Skip `__pycache__`, `.git`, `tests`, `docs`, `site-packages`, `.venv`, `venv`, `build`, `dist` in `PythonFileEnumerator::collect_python_files` | Re-running discovery on the Flask repo produces only Flask source files; test directories are not counted |
| VG-049 | DONE | Infrastructure | Add `claude-sdk-rs` runner — replace `claude -p` with SDK-based tool session | New `SdkTaskRunner` in `crates/engine/src/agent.rs` using `claude-sdk-rs`; grants scoped `Read`, `Write`, and `Bash` tool permissions per phase; removes `max_tokens` output cap | Agent session can read artifact files via `Read` tool and write Go files via `Write` tool without returning a JSON blob |
| VG-050 | DONE | Infrastructure | Task board file pattern — write per-phase task files instead of prompt blob injection | Before each phase, Rust writes a compact markdown task file (`tasks/<phase>_task.md`) describing inputs to read, outputs to write, and constraints; agent reads the task via `Read` tool | Mapping phase prompt is under 2 KB; agent reads only the artifact files it needs; discovery manifest is never injected into a prompt |
| VG-051 | DONE | Phase 2 | Mapping agent: read compact entity list, write `pattern_map.json` via tool | Agent reads `class_inventory.json` + `function_inventory.json` (entity names only), writes `pattern_map.json` directly using `Write` tool | `pattern_map.json` is written to disk by the agent; `gate.mapping.forward_coverage` passes; no blob injection |
| VG-052 | DONE | Phase 3 | Restructure agent: write Go skeleton files directly via tool, run `go build` | Agent reads mapping output, writes `.go` skeleton files using `Write` tool, runs `go build ./...` via `Bash`, fixes errors iteratively | Skeleton compiles (`go build` exits 0); agent self-corrects compile errors without human intervention |
| VG-053 | DONE | Phase 4 | Module transform agent: fill Go stubs, verify with `go vet` | Agent reads skeleton files, fills function bodies, writes implementations, runs `go vet ./...` | No `TODO` markers remain; `go vet` passes; `gate.module_transform.completeness` passes |
| VG-054 | DONE | Phase 5 | Integration agent: wire `go.mod` and `main.go`, run `go build` | Agent reads implemented modules, writes `go.mod` and `main.go`, runs final `go build ./...` | `gate.integration.wiring` passes; `main.go` and `go.mod` exist and compile |
| VG-055 | DONE | Phase 6 | Parity gate agent: run both test suites, produce `parity_report.json` | Agent runs `python -m pytest` and `go test ./...` via `Bash`, writes `parity_report.json` with `passed`, `violations`, `elevated_omissions` | `gate.parity.completeness` and `gate.parity.reverse_trace` evaluated against real test output |
| VG-056 | DONE | TUI | Add `ratatui` + `crossterm` to CLI dependencies | `ratatui`, `crossterm` in `crates/cli/Cargo.toml`; feature-flagged behind `--tui` flag or `verigate watch` subcommand | Crate compiles; `cargo check` passes |
| VG-057 | DONE | TUI | DAG status panel — live node execution state | Scrollable list of nodes with phase, status (Pending / Running / Succeeded / Failed / Skipped), and elapsed time | Panel updates in real time as nodes execute; colors: green = Succeeded, red = Failed, yellow = Running, grey = Skipped |
| VG-058 | DONE | TUI | Gate results panel — per-node gate outcomes | Table of gate ID, severity, status, and message for the selected node | Selecting a node in the DAG panel updates the gate panel; ERROR gates are highlighted red, WARNING yellow |
| VG-059 | DONE | TUI | HITL queue panel — interactive approve/retry/reject | List of pending HITL items with reason, node ID, and gate ID; keyboard bindings: `a` approve, `r` retry, `x` reject, `n` add rationale | Pressing `a` on a pending item calls `HitlReviewQueue::resolve`, persists to SQLite, and removes item from the list |
| VG-060 | DONE | TUI | Artifact browser panel — list and view written files | Tree view of `artifacts/` and `go_src/` directories; pressing Enter opens file content in a scrollable pane | Generated Go files are viewable without leaving the TUI |
| VG-061 | DONE | TUI | Log/event stream panel — live output from agent sessions | Tail of agent stdout/stderr lines with phase label prefix | Agent `go build` errors and tool calls are visible as they happen |
| VG-062 | DONE | Testing | End-to-end test: full pipeline with tool-enabled agents against Flask fixture | Test in `crates/engine/tests/` that runs all 6 phases with real SDK agents on `/tmp/flask/src/flask`; asserts Go files exist, `go build` passes, `parity_report.passed = true` | CI green; no blob injection; gate results in SQLite match expected pass/fail |

---

## Critical Path

```
VG-045 (gate enforcement)
  └─▶ VG-046 (HITL SQLite) ──▶ VG-047 (hitl CLI commands)
        │
VG-048 (discovery scope fix)          [independent, do first]
        │
VG-049 (claude-sdk-rs runner)
  └─▶ VG-050 (task board files)
        ├─▶ VG-051 (mapping agent)
        ├─▶ VG-052 (restructure agent)
        ├─▶ VG-053 (module transform agent)
        ├─▶ VG-054 (integration agent)
        └─▶ VG-055 (parity gate agent)
                    │
VG-056 (ratatui deps)
  └─▶ VG-057 (DAG panel)
        └─▶ VG-058 (gate panel)
              └─▶ VG-059 (HITL panel)  ← needs VG-046
                    └─▶ VG-060 (artifact browser)
                          └─▶ VG-061 (log stream)
                                └─▶ VG-062 (e2e test)
```

---

## Delivery Order

### Phase A — Correctness fixes (no new dependencies)
- `VG-045` Fix gate enforcement
- `VG-048` Fix discovery scope

### Phase B — HITL persistence and CLI
- `VG-046` Persist HITL queue to SQLite
- `VG-047` Add `hitl` subcommands

### Phase C — Agent architecture overhaul
- `VG-049` `claude-sdk-rs` runner
- `VG-050` Task board file pattern
- `VG-051` Mapping agent (tool-enabled)
- `VG-052` Restructure agent (tool-enabled)
- `VG-053` Module transform agent
- `VG-054` Integration agent
- `VG-055` Parity gate agent

### Phase D — TUI
- `VG-056` Add `ratatui` + `crossterm`
- `VG-057` DAG status panel
- `VG-058` Gate results panel
- `VG-059` HITL queue panel
- `VG-060` Artifact browser panel
- `VG-061` Log/event stream panel

### Phase E — Validation
- `VG-062` End-to-end test

---

## Exit Criteria for Milestone 8

- A failed `ERROR`-severity gate halts the pipeline; downstream nodes show `Skipped` in SQLite
- HITL items survive process restart and are actionable from `verigate hitl list`
- No agent prompt exceeds 5 KB; agents read artifacts via `Read` tool, write Go via `Write` tool
- Agents self-correct compile errors via `go build` feedback loop without human intervention
- `verigate watch` launches TUI showing live DAG progress, gate results, HITL queue, and artifact browser
- HITL approval/rejection is possible from within the TUI without leaving the terminal
- `go build ./...` passes on generated Flask Go port
- All 146 existing unit tests remain green
