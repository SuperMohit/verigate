# ADR-010: Task-file pattern for agent input

**Status:** Accepted  
**Decided:** Milestone 8 (VG-050)

## Context

With `SdkTaskRunner` (ADR-009) agents now have `Read`, `Write`, and `Bash` tool access.
The remaining question is: what does the agent receive as its starting instruction?

Two options were considered:

1. **Prompt contains the task specification inline.** The Rust executor builds a long
   multi-paragraph string and passes it as the `-p` argument to `claude`.
2. **Rust writes a markdown file; the prompt is a single line pointing at it.**

Option 1 means task content lives in Rust string literals, is invisible to tooling, and
must be re-read from source to understand what an agent is being asked to do.  It also
couples the task specification tightly to the executor code.

## Decision

Before each phase the executor writes a **task file** — a compact markdown document — to
`<output_dir>/tasks/<phase>_task.md`.  The prompt passed to `SdkTaskRunner` is always:

```
Read and complete the task described in: /path/to/<phase>_task.md
```

Task files follow a fixed structure:

```markdown
# <Phase> Task

## Goal
One-paragraph description of what the agent must produce.

## Inputs (read these files)
- List of artifact paths the agent should read, with field hints.

## Steps
Numbered list of concrete actions, including which Bash commands to run.

## Output
Exact JSON schema the agent must write to a specific path.

## Constraints
Hard requirements (e.g. "go build ./... must exit 0").
```

Each task file is written fresh before every phase execution.  The file is preserved on
disk after the run for inspection and debugging.

## Size budget

Task files must stay under **2 KB** (enforced by the VG-062 e2e test, which asserts all
files in the `tasks/` directory are under 5 KB).  This ensures the combined prompt —
task file content plus the single-sentence invocation — fits comfortably within any
model's context window, leaving the full window available for tool calls and outputs.

## Reasons

1. **Auditability.** After a run, `tasks/mapping_task.md` is a human-readable record of
   exactly what the mapping agent was asked to do.  Debugging "why did the agent produce
   this output?" starts with reading the task file, not searching through Rust source.

2. **Separation of concerns.** Task content (what to do) is separate from executor logic
   (how to schedule it).  Changing a task specification does not require modifying the
   executor dispatch code.

3. **Agent can cross-reference the task during execution.** Because the task file is a
   real file on disk, the agent can re-read it mid-session if it needs to check the
   output schema or a constraint.  An inline prompt string is not accessible to the
   agent after the first message.

4. **Consistent prompt length.** Every phase receives a prompt of identical structure
   and length (~100 bytes).  There are no phases with accidentally large prompts due to
   a large manifest being inserted.

5. **Testable.** The VG-062 e2e test asserts `tasks/*.md` files are under 5 KB.
   This is a machine-checkable proxy for "no blob injection occurred".

## Task file inventory

| File | Written by phase | Read by agent |
|---|---|---|
| `tasks/mapping_task.md` | Discovery → Mapping | Mapping agent |
| `tasks/restructure_task.md` | Mapping → Restructure | Restructure agent |
| `tasks/module_transform_task.md` | Restructure → Module Transform | Module Transform agent |
| `tasks/integration_task.md` | Module Transform → Integration | Integration agent |
| `tasks/parity_task.md` | Integration → Parity | Parity gate agent |

Discovery has no task file — it is a pure-Rust operation (no Claude involved).

## Trade-offs accepted

- Task files are static per-phase.  They do not adapt to the specific entity count or
  complexity of the source project being translated.  An agent working on a 500-function
  project receives the same task file as one working on a 5-function project.  This is
  intentional: the agent learns the structure from the artifact files it reads, not from
  the task specification.
- The `tasks/` directory is not cleaned up between runs.  Files are overwritten on each
  run.  This is acceptable; they are diagnostics, not inputs.

## Alternatives rejected

- **Embed task content in Rust `const` strings.** Mixes specification with implementation;
  makes the task invisible to non-Rust tooling.
- **Use a template engine (Handlebars, Tera) with per-project dynamic substitution.**
  Over-engineered for the current requirements; static task files with a small number of
  path substitutions (`format!`) are sufficient.
- **Pass task content via stdin to `claude`.** The `claude` CLI does not support reading
  task specifications from stdin in a way that the agent can re-read during the session.
