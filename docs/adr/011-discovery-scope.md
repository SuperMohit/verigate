# ADR-011: Discovery scope — exclude non-source directories

**Status:** Accepted  
**Decided:** Milestone 8 (VG-048)

## Context

`PythonFileEnumerator::collect_python_files` walked the entire directory tree rooted at
the source path and collected every `.py` file it found.  When run against Flask's
repository root, it enumerated test files, documentation examples, build artifacts,
virtual environment packages, and cache directories in addition to the actual Flask
source files.

The consequences were:

1. **Inflated entity counts.** Test helpers, fixture classes, and vendored dependencies
   appeared in `class_inventory.json` and `function_inventory.json`.  Mapping agents
   tried to translate test scaffolding into Go.
2. **Large manifests.** Test and site-package files pushed the discovery manifest to
   154 KB, exceeding the practical prompt-injection limit.
3. **Wrong gate baselines.** `gate.mapping.forward_coverage` was evaluated against a
   count that included test entities, making it impossible to achieve 100% coverage on
   the real Flask API surface.

## Decision

Add a `SKIP_DIRS` constant to `PythonFileEnumerator` listing directories that should
never be traversed:

```rust
const SKIP_DIRS: &[&str] = &[
    "__pycache__", ".git", "tests", "test", "docs",
    "site-packages", ".venv", "venv", "env",
    "build", "dist", ".tox", ".mypy_cache", ".pytest_cache",
];
```

During recursive directory traversal, any entry whose final path component exactly matches
a name in `SKIP_DIRS` is skipped entirely (no descent into the directory, no files from
it collected):

```rust
let dir_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
if SKIP_DIRS.iter().any(|s| *s == dir_name) {
    continue;
}
```

## Scope of the exclusion

The exclusion is **name-based, not path-based**.  A directory named `tests` anywhere in
the tree is excluded — both `src/tests/` and `app/tests/`.  This is intentional: test
directories at any nesting level should not contribute to the entity inventory.

## Reasons

1. **The agent should translate production code, not test scaffolding.** Test helpers,
   fixtures, and mock objects have no direct Go equivalent in the output package.
   Including them inflates the mapping burden without producing useful output.

2. **Virtual environment and build directories contain third-party code.** `venv/` and
   `site-packages/` may contain hundreds of Python files from dependencies.  Flask's
   own test suite imports from several such packages.  Mapping them would produce Go
   stubs for Flask's dependencies, not Flask itself.

3. **Smaller manifests.** Excluding non-source directories reduces the discovery manifest
   to a size that accurately represents the production codebase.  For Flask, this drops
   the file count from ~300+ to the ~20 core source files.

## Trade-offs accepted

- Projects that deliberately place source files inside a directory named `tests` or
  `build` will have those files excluded.  This is an edge case; the names in `SKIP_DIRS`
  are conventional non-source names in the Python ecosystem.
- The list is static.  There is no per-project configuration to add or remove exclusions.
  Adding configuration is deferred; the static list covers the common cases.
- `docs` is excluded.  Some projects keep executable example scripts in `docs/`.  These
  are excluded.  If a project has source-level documentation scripts that must be
  translated, the `SKIP_DIRS` list can be extended.

## Alternatives rejected

- **Include-list instead of exclude-list.** Only traverse directories named `src`,
  `lib`, `app`, etc.  Too restrictive; Flask's source lives directly in `src/flask/`,
  but other projects use flat layouts.
- **Configurable per-pipeline.** Correct long-term; deferred because it requires a
  config schema change and the static list covers the common cases.
- **Post-filter:** collect everything, then remove test entities.  Wastes AST extraction
  time on files that will be discarded and does not reduce manifest size.
