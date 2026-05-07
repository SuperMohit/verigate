# Verification Tier Assignment

The verification-tier analysis in `verigate-engine` assigns a deterministic verification tier to each workflow node.

Current tier inputs:

- dominance reach, measured as how many downstream nodes a node dominates
- critical-path membership, measured from the longest path through the DAG
- explicit side-effect annotations for nodes with irreversible behavior

Current tier mapping:

- `TIER0` for structurally isolated nodes with no critical-path role and no side effects
- `TIER1` for nodes with some structural importance, but not enough to justify moderate-cost review
- `TIER2` for critical-path nodes and side-effecting nodes that deserve stronger scrutiny
- `TIER3` for nodes that dominate many downstream nodes, especially when they also sit on the critical path

Heuristic details:

- every node starts at score `0`
- dominating at least one downstream node adds `1`
- being on the critical path adds `1`
- having side effects adds `1`
- dominating at least half of the other nodes adds another `1`
- side-effecting nodes are clamped to at least `TIER2` because irreversible behavior is too risky for structural-only or provenance-only review

Why this matters:

- dominator nodes can poison large parts of the pipeline when they are wrong
- critical-path nodes gate end-to-end progress and deserve stronger confidence
- side-effecting nodes can create irreversible external impact even when they dominate nothing

Refactoring example:

- `discovery -> mapping -> restructure -> module_transform -> integration -> parity_gate`
- if `discovery` and `mapping` dominate most downstream work, they end up in `TIER3`
- if `integration` sits on the main path but dominates only `parity_gate`, it lands in `TIER2`
- if `notify_slack` emits an external notification off a side branch, it still lands in at least `TIER2` because the side effect is irreversible
