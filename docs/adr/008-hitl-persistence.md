# ADR-008: HITL queue persisted to SQLite

**Status:** Accepted  
**Decided:** Milestone 8 (VG-046, VG-047)

## Context

The HITL (Human-In-The-Loop) review queue was implemented in Milestone 7 as an in-memory
`HitlReviewQueue` struct.  Items enqueued during a run disappeared when the process exited.
There was no way to list pending items, record decisions, or resume review after a restart.

Human reviewers need to be able to:

1. See all pending items after the pipeline process exits (or while it is running)
2. Record approve / retry / reject decisions with an optional rationale
3. Have decisions survive process restarts

## Decision

Add a `hitl_queue` table to the existing SQLite run store (`SqliteRunStore`) and expose three
new methods:

| Method | Description |
|---|---|
| `enqueue_hitl_item(item_id, run_id, reason)` | Insert a new Pending item |
| `resolve_hitl_item(item_id, decision, rationale)` | Mark item Resolved with a recorded decision |
| `list_hitl_items(run_id)` | Return all items for a run (or all runs if `None`) |

Add `verigate hitl list [--run-id] [--all]` and `verigate hitl resolve <id> <decision> [--rationale]`
CLI subcommands that delegate to these methods.

### Schema

```sql
CREATE TABLE IF NOT EXISTS hitl_queue (
    item_id    TEXT PRIMARY KEY,
    run_id     TEXT,
    reason     TEXT NOT NULL,   -- JSON-serialized ReviewReason
    status     TEXT NOT NULL DEFAULT 'Pending',
    decision   TEXT,            -- JSON-serialized ReviewDecision, NULL until resolved
    rationale  TEXT,
    created_at TEXT NOT NULL    -- UNIX epoch seconds as string
);
```

`ReviewReason` and `ReviewDecision` are serialized as JSON strings rather than being
normalized into separate columns.  Both are Rust enums with multiple variants and nested
data; column-per-field normalization would require a separate table per variant and complex
JOIN queries just to read a single item.

`ReviewReason` and `ReviewDecision` (and `ExecutionAction`, which is embedded in
`ReviewReason::GateFailure`) derive `serde::Serialize` and `serde::Deserialize` so they
can round-trip through the `TEXT` column.

## Reasons

1. **Survives process restart.** A HITL item enqueued at 14:00 is still visible at 14:30
   after the pipeline process exits.  This was the primary gap in the Milestone 7
   implementation.

2. **Queryable without loading the full run snapshot.** `list_hitl_items` can be called
   by `verigate hitl list` without reconstructing the entire pipeline graph.

3. **JSON serialization for polymorphic reason/decision fields.** The alternative — a
   discriminator column plus nullable payload columns per variant — would require schema
   migration every time a new `ReviewReason` variant is added.  JSON is schema-free and
   keeps the table stable.

4. **Reuses the existing SQLite file.** No new infrastructure is needed.  The same
   `--db` flag used by `verigate run` and `verigate inspect` is used by `verigate hitl`.

## CLI commands

```
verigate hitl list [--db <path>] [--run-id <id>] [--all]
verigate hitl resolve <item-id> <approve|retry|reject> [--db <path>] [--rationale "…"]
```

`--all` includes Resolved items; by default only Pending items are shown.

## Trade-offs accepted

- `created_at` is stored as a UNIX epoch integer string (no `chrono` dependency).  Display
  formatting is human-unfriendly; this is acceptable for the current CLI.
- `INSERT OR IGNORE` is used for `enqueue_hitl_item` so that re-running a pipeline does not
  duplicate items if the same `item_id` is generated twice.
- Decisions recorded via `verigate hitl resolve` do not currently trigger any in-process
  action (the running pipeline does not poll the DB).  Full integration — where the executor
  re-schedules a blocked node after approval — is deferred.

## Alternatives rejected

- **Persist to a separate JSON file per item.** File-per-item makes atomic status updates
  (Pending → Resolved) harder and complicates listing.
- **Keep in-memory, crash-safe via a write-ahead log.** Adds a dependency and still
  requires the process to be running for items to be visible.
- **Separate SQLite database.** No benefit; the run store already provides the connection
  and `initialize()` pattern.
