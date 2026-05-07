# Python Fixture Project

`examples/fixture_project/` is a real-world Python application used as the reference input for VeriGate's discovery pipeline.  Every entity category the AST extractor tracks is present in the fixture, so discovery tests can make concrete count assertions rather than relying on synthetic inline snippets.

## Source

The `app/` directory (excluding `app/workers/`) is a verbatim copy of [nsidnev/fastapi-realworld-example-app](https://github.com/nsidnev/fastapi-realworld-example-app) — a minimal FastAPI implementation of the RealWorld spec.  Using a real project provides:

- Authentic entity density and naming conventions.
- Patterns the extractor must handle in practice (pydantic models, dependency injection, async repository methods).
- A stable, versioned snapshot that does not change unless we explicitly update it.

`app/workers/tasks.py` is a hand-written supplement that adds patterns absent from the base project.

## Entity coverage

| Category | Where | Why the base project alone is insufficient |
|---|---|---|
| Classes and inheritance | `models/domain/`, `db/repositories/` | Present |
| Sync and async functions | All modules | Present |
| FastAPI route decorators (`@router.get/post/put/delete`) | `api/routes/` | Present |
| `await` expressions | `db/repositories/`, `services/` | Present |
| `raise` / `except` / `assert` error paths | `db/repositories/`, `services/` | Present |
| Celery `@shared_task` / `@celery_app.task` | `workers/tasks.py` | Base project has no background jobs |
| `asyncio.create_task` | `workers/tasks.py` | Base project does not spawn tasks |
| `threading.Thread` subclass | `workers/tasks.py` | Base project has no thread workers |
| `subprocess.Popen` | `workers/tasks.py` | Base project has no subprocess calls |
| `BaseHTTPMiddleware` subclass | `workers/tasks.py` | Base project adds middleware via `add_middleware`, not a decorator |
| `atexit.register` implicit behavior | `workers/tasks.py` | Base project has none |

## Acceptance test

`discovery::tests::fixture_project_discovery_covers_all_entity_categories` in `crates/engine/src/discovery.rs` runs the full five-step pipeline against the fixture and asserts minimum entity counts:

- ≥ 10 Python files enumerated with stable SHA-256 hashes
- ≥ 20 functions extracted
- ≥ 5 classes extracted
- ≥ 5 HTTP endpoints extracted
- ≥ 5 concurrency sites (async functions + await expressions)
- ≥ 5 error paths (raise / except / assert)
- At least one background job function
- At least one decorated function in the implicit behavior inventory
- Cross-reference index covers every extracted entity
- Registry seed has ≥ 30 entities, all PENDING in the Discovery phase

The test skips gracefully when `examples/fixture_project/` is absent (e.g. on minimal CI clones that only check out `crates/`).

## Updating the fixture

To refresh the base project snapshot:

```sh
git clone --depth=1 https://github.com/nsidnev/fastapi-realworld-example-app.git /tmp/rw
rsync -av --exclude='__pycache__' --exclude='tests' --exclude='migrations' \
  /tmp/rw/app/ examples/fixture_project/app/
```

Do not overwrite `app/workers/` — it is local to this repo.  After refreshing, re-run the acceptance test and adjust the minimum-count assertions if the new snapshot has a materially different entity count.
