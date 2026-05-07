# Merkle Hashing

The execution layer uses Merkle-style node hashes to decide when downstream work must be invalidated.

Current hash inputs:

- node ID
- parent node hashes
- artifact ID
- artifact hash
- node version

The hash is deterministic:

- parent hashes are sorted before hashing
- the same inputs always produce the same output
- any change in parent hashes, artifact hash, or node version changes the node hash

Why this matters:

- if an upstream node changes, downstream hashes change automatically
- if an artifact changes but the workflow graph does not, the affected node still invalidates
- if the implementation of a node changes, bumping the node version invalidates cached results

Python-to-Go migration example:

- if `node.discovery` emits a different `discovery_manifest.json`, its artifact hash changes
- that changes the hash for `node.discovery`
- any downstream node that includes `node.discovery` in its parent hash set also changes
- that means `pattern_mapping`, `dependency_mapping`, and later dependent steps can be re-run selectively
