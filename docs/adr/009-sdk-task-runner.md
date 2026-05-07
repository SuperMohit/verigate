# ADR-009: SdkTaskRunner — replace blob injection with tool-enabled Claude sessions

**Status:** Accepted  
**Decided:** Milestone 8 (VG-049)

## Context

Milestone 7 introduced real Claude agents via `RealClaudeRunner`, which invoked `claude -p`
and injected the full discovery manifest as a prompt blob.  This had three concrete problems:

1. **Size.** The Flask discovery manifest was 154 KB.  Injecting it into every agent call
   consumed the majority of the context window before the agent had written a single line.

2. **Output cap.** The `claude -p` invocation used `--max-tokens 8192`.  Agents were
   expected to produce entire Go source files as a single JSON blob in their reply.  Files
   longer than ~6,000 tokens were silently truncated.

3. **No tool access.** Agents could only read what was injected and could only write by
   returning a JSON blob.  They could not read individual files, write files incrementally,
   or run `go build` to verify their output.

## Decision

Introduce `SdkTaskRunner` in `crates/engine/src/agent.rs`, implementing the `SubprocessRunner`
trait.  `SdkTaskRunner` invokes `claude` with:

```
claude -p <prompt> \
  --output-format json \
  --model <model> \
  --allowedTools Read,Write,Bash \
  --max-turns 30
```

Key differences from `RealClaudeRunner`:

| Property | RealClaudeRunner | SdkTaskRunner |
|---|---|---|
| Prompt content | Full manifest blob (154 KB) | Single line pointing at a task file (<100 B) |
| Tool access | None | `Read`, `Write`, `Bash` |
| Output format | JSON blob in reply text | Files written to disk via `Write` tool |
| Max output | 8,192 tokens | Unlimited (tool-native) |
| Max turns | 1 | 30 (self-correction loop) |
| Output cap | Yes | No |

`SdkTaskRunner::phase_tools()` is the canonical constructor used by all phase functions:

```rust
SdkTaskRunner {
    allowed_tools: vec!["Read".into(), "Write".into(), "Bash".into()],
    max_turns: 30,
}
```

## Reasons

1. **Prompt size is now O(1).** The prompt is always one sentence: "Read and complete the
   task described in: /path/to/task.md".  The task file itself is under 2 KB.  Neither
   the manifest nor any artifact content is ever injected.

2. **Agents can read only what they need.** A mapping agent reads `class_inventory.json`
   and `function_inventory.json` directly via the `Read` tool, not a 154 KB aggregate.

3. **Agents write outputs natively.** `pattern_map.json`, skeleton `.go` files, and
   `parity_report.json` are all written to disk by the agent via the `Write` tool.  The
   Rust executor reads them from disk after the session completes.

4. **Self-correction via Bash.** Agents run `go build ./...` and `go vet ./...` themselves
   and iterate on errors within the 30-turn session.  This eliminates the class of bugs
   where the agent returned syntactically valid JSON but the Go code inside it did not
   compile.

5. **`--max-turns 30` bounds cost.** A hard turn limit prevents runaway sessions while
   still giving the agent enough room to fix 2–3 rounds of compile errors.

## Scope of permission grant

`Read`, `Write`, and `Bash` are granted for all phase agents.  They are not scoped to
specific paths at the tool level.  The task file constrains the agent by instruction
(specifying which paths to read and where to write outputs), not by sandbox enforcement.
Path-level sandboxing is deferred until the trust model is clearer.

## Trade-offs accepted

- Removing `--max-tokens` means output length is unbounded.  In practice Claude produces
  concise tool calls; extremely large outputs would require a very large Flask project.
- `--max-turns 30` is a static constant.  Different phases may need different budgets
  (parity gate runs two test suites and may need more turns).  Per-phase turn limits are
  deferred.
- The `--output-format json` flag is retained so the runner can detect non-zero exits and
  parse any top-level error envelope returned by the SDK.

## Alternatives rejected

- **Chunked blob injection.** Split the manifest into multiple prompts and merge results.
  Adds complexity and still hits the output cap; does not solve the no-tool-access problem.
- **File paths in the prompt, no task file.** Pass `--input` flags or append file content
  inline.  Still bloats the prompt; harder to audit than a named task file.
- **MCP server for file access.** Correct long-term direction but requires running a
  separate MCP daemon.  The `Read`/`Write`/`Bash` tool grants are sufficient for the
  current phase structure.
