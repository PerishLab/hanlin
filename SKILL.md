---
name: hanlin
description: Operate Hanlin, the PerishLab harness-agnostic specialist seat and live-session coordination control plane.
---

# Hanlin

Hanlin lets a coordinating agent delegate bounded whole-problem tasks through
capability templates across resident single-session coding harnesses without
relying on vendor-native multi-agent features. Its responsibility, core objects
and invariants are owned by [AGENTS.md](AGENTS.md).

## Entry

Inspect the installed CLI surface with:

```bash
hanlin --help
hanlin --version
```

The current repository baseline provides only the verified workspace skeleton
and identity check; coordination ledger and adaptor commands land in subsequent
Issues under `PerishLab/hanlin`.

## Minimal routine flow

1. Confirm current repository charter and active gaps in [AGENTS.md](AGENTS.md)
   and live Issues on `PerishLab/hanlin`.
2. Invoke `hanlin --help` as new subcommands ship rather than assuming
   undocumented flags or calling disabled vendor swarm tools.

## Routing

- CLI grammar: `hanlin --help`
- Charter, core objects, invariants and gaps: [AGENTS.md](AGENTS.md)
- Delivery and Issue governance: [PerishLab GOVERNANCE.md](https://github.com/PerishLab/.github/blob/main/GOVERNANCE.md)
