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

Inspect the CLI surface and select an explicit or default state home (`--home`
or `HANLIN_HOME`, defaulting to `~/.local/share/hanlin`):

```bash
hanlin --help
hanlin template --help
hanlin formation --help
hanlin seat --help
hanlin obligation --help
hanlin status --formation <ID> --json
hanlin wait --formation <ID> --since <REV> --timeout 300 --json
```

## Minimal routine flow

1. Register or inspect capability templates (`hanlin template set` / `list`).
2. Open a bounded formation with named seats (`hanlin formation create`), bind
   worker seats from templates (`hanlin seat bind`), and assign whole-problem
   obligations (`hanlin obligation assign`).
3. Workers read unread board context via `hanlin inbox --ack`, publish updates
   with idempotent keys (`hanlin post`), and submit deliverables or verdicts
   (`hanlin obligation submit` / `judge`).
4. Coordinating agents block without model polling via `hanlin wait --json` to
   resume automatically when new revisions, submissions, verdicts or `unknown`
   delivery observations arrive.

## Routing

- CLI grammar: `hanlin --help`
- Charter, core objects, invariants and gaps: [AGENTS.md](AGENTS.md)
- Delivery and Issue governance: [PerishLab GOVERNANCE.md](https://github.com/PerishLab/.github/blob/main/GOVERNANCE.md)
