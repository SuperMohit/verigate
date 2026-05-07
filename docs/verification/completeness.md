# Completeness Checks

The completeness checker in `verigate-engine` compares expected and actual entity sets at each reverse-trace level.

Supported levels:

- `MODULE`
- `TYPE`
- `FUNCTION`
- `ENDPOINT`
- `BRANCH`
- `SIDE_EFFECT`

What it detects:

- omitted entities: present in the expected set but missing from the actual set
- hallucinated entities: present in the actual set but missing from the expected set

Severity policy:

- `MODULE`, `TYPE`, `FUNCTION`: `ERROR`
- `ENDPOINT`, `BRANCH`, `SIDE_EFFECT`: `CRITICAL`

Why this matters:

- omission and hallucination are both completeness failures
- endpoint, branch, and side-effect misses are higher risk in migration work
- the checker is deterministic because it uses set comparison rather than model judgment

Python-to-Go migration example:

- if Python has endpoints `POST /users` and `DELETE /users/:id`
- but the generated Go service only includes `POST /users`
- the endpoint-level completeness check reports `DELETE /users/:id` as omitted

If the Go output adds a made-up endpoint that never existed in Python, the same checker reports it as hallucinated.
