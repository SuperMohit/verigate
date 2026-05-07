# VeriGate Sprints & Milestones

This directory contains all sprint boards and milestone planning for the VeriGate project.

## Sprint Overview

VeriGate is organized into sequential milestones, each building upon the previous. Below is the complete roadmap.

### Core Milestones

| Sprint | Title | Status | Tasks | Key Focus |
|--------|-------|--------|-------|-----------|
| [Sprint 0-7](./TASK_BOARD.md) | Foundation & Core Pipeline | - | VG-001 to VG-044 | Graph storage, discovery, canonical artifacts, registry lifecycle, tracing, failure handling, gate enforcement |
| [Sprint 8](./TASK_BOARD_2.md) | Real Execution, HITL, and TUI | - | VG-045 to VG-050+ | Gate enforcement, HITL persistence, CLI commands, SDK integration, task file pattern |
| [Sprint 9](./TASK_BOARD_3.md) | Security & Observability | - | - | - |
| [Sprint 10](./TASK_BOARD_4.md) | Scaling & Performance | - | - | - |
| [Sprint 11](./TASK_BOARD_5.md) | Analytics & Reporting | - | - | - |
| [Sprint 12](./TASK_BOARD_6.md) | Integration & Extensibility | - | - | - |
| [Sprint 13](./TASK_BOARD_7.md) | Advanced Features | - | - | - |
| [Sprint 14](./TASK_BOARD_8.md) | Deployment & Operations | - | - | - |
| [Sprint 15](./TASK_BOARD_9.md) | Maintenance & Optimization | - | - | - |
| [Sprint 16](./TASK_BOARD_10.md) | Upgrades & Migration Tools | - | - | - |
| [Sprint 17](./TASK_BOARD_11.md) | Feature Gaps & Expansion | - | - | Pluggable phases, new features |

## Canonical Workflow Shape

The overall workflow follows these top-level phases:

1. **Codebase Discovery** — Scan and identify software components
2. **Pattern & Dependency Mapping** — Extract relationships and patterns
3. **Restructure** — Refactor components into target architecture
4. **Module Transform** — Apply transformations to individual modules
5. **Integration Assembly** — Wire components together
6. **Parity Gate** — Verify equivalence with original

### Registry Lifecycle

Each artifact moves through: `PENDING → MAPPED → STRUCTURED → IMPLEMENTED → WIRED → VERIFIED`

## Cross-Cutting Concerns

- **Merkle Hashing** — Content-addressed verification
- **Information-Theoretic Bounds** — Completeness guarantees
- **Curry-Howard Proof Structure** — Formal verification

## Document Navigation

- Each sprint board is a separate markdown file with detailed task tables, context, and acceptance criteria
- Start with [TASK_BOARD.md](./TASK_BOARD.md) for foundational concepts
- Use Ctrl+F to search for specific task IDs (e.g., "VG-045")

## Quick Links

- [Project README](../Readme.md)
- [Architecture Decision Records](../docs/adr/)
- [Execution Documentation](../docs/execution/)
