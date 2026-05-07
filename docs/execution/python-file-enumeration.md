# Python File Enumeration

The Python file enumeration node in `verigate-engine` walks a source tree and emits the canonical `file_inventory.json` artifact.

Current behavior:

- recursively walks the configured root directory
- includes only files with the `.py` extension
- sorts paths deterministically before materializing records
- records relative file paths, content hashes, language, and a simple entrypoint flag

Determinism rules:

- paths are normalized relative to the enumeration root
- output order is stable across reruns for the same tree contents
- each file record includes a SHA-256 content hash so later manifest and Merkle logic can detect changes without re-reading unrelated files

Current entrypoint heuristic:

- flags `main.py`, `manage.py`, `wsgi.py`, `asgi.py`, `celery.py`, and `__main__.py` as entrypoints

Scope note:

- this task only covers filesystem enumeration and stable `file_inventory` emission
- AST extraction for functions, classes, endpoints, and other discovery artifacts is handled by later tickets
