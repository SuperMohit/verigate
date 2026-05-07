# Dangerous Omission Categories

The dangerous omission classifier in `verigate-engine` annotates discovery-time registry seed rows with omission-prone categories before transformation begins.

Current inputs:

- `registry_seed.json`
- `error_path_inventory.json`
- implicit-behavior signals from Python AST extraction
- optional `side_effect_inventory.json`

Current categories detected:

- `BACKGROUND_JOB`
- `ERROR_HANDLER`
- `MIDDLEWARE`
- `IMPLICIT_BEHAVIOR`
- `SIDE_EFFECT`

Current behavior:

- background-job decorators mark their owning function entities as `BACKGROUND_JOB`
- middleware-like decorators mark their owning function entities as `MIDDLEWARE`
- decorated functions are marked as `IMPLICIT_BEHAVIOR`
- functions that own `raise` or `except` paths are marked as `ERROR_HANDLER`
- functions that own side-effect records are marked as `SIDE_EFFECT`

Why this matters:

- omission-prone entities are labeled before mapping and transformation work starts
- later verification and HITL policy can escalate these entities without rediscovering the same risk signals
- the registry becomes the canonical place to carry elevated-scrutiny labels through the pipeline
