# Python AST Extraction

The Python AST extraction node in `verigate-engine` uses `tree-sitter` with the Python grammar to derive deterministic discovery artifacts from the enumerated source files.

Current outputs:

- `class_inventory.json`
- `function_inventory.json`
- `endpoint_inventory.json`
- `database_inventory.json`
- `error_path_inventory.json`
- `concurrency_inventory.json`
- `security_inventory.json`

Current extraction behavior:

- collects classes with base types, methods, decorators, and source spans
- collects functions and methods with qualified names, decorators, async flags, and source spans
- detects endpoint decorators such as `.route`, `.get`, `.post`, `.put`, `.patch`, and `.delete`
- records error paths for `raise`, `assert`, and `except` constructs
- records concurrency sites for async function definitions and `await` expressions
- detects SQLAlchemy-style models, columns, relationships, query sites, and
  transaction boundaries for `database_inventory.json`
- records security-relevant findings such as hardcoded secret candidates for
  `security_inventory.json`

Implicit-behavior signals:

- tracks decorated functions as implicit behavior candidates
- flags middleware-like decorators by name
- flags background-job decorators such as `celery.task` and `shared_task`

Determinism rules:

- parses files in the stable order provided by `file_inventory.json`
- emits normalized artifact records using the canonical discovery schemas from `verigate-core`
- fails fast on parse errors instead of emitting partial or ambiguous artifacts

Scope note:

- this task covers AST-derived extraction for functions, classes, decorators, async usage, endpoints, and error paths
- dependency declaration/import extraction is handled separately by
  `PythonDependencyExtractor` and emits `python_dependencies.json`
- cross-reference index building, registry seeding, and omission-category projection now build on these outputs in later discovery steps
