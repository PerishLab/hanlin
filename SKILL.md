---
name: hanlin
description: Operate Hanlin, the PerishLab harness-agnostic specialist seat and live-session coordination control plane.
---

# Hanlin

Hanlin lets a coordinating agent delegate bounded whole-problem tasks through
capability templates across resident single-session coding harnesses (`agy` and
`codex`) without relying on vendor-native multi-agent features. Its
responsibility, core objects and invariants are owned by [AGENTS.md](AGENTS.md).

## Entry

Select an explicit or default state home (`--home` or `HANLIN_HOME`, defaulting
to `~/.local/share/hanlin`):

```bash
hanlin template set --name scholar --supply agy:gemini-4-hydrogen-high --supply codex:gpt-6.2-sol --json
hanlin commission --formation <ID> --goal "<GOAL>" --cwd <PATH> --template scholar --verify --summary "<TASK>" --json
hanlin wait --formation <ID> --settled --timeout 600 --json
hanlin status --formation <ID> --json
```

## Minimal routine flow

1. Ensure steady-state capability templates exist (`hanlin template list` /
   `set`).
2. Delegate a bounded whole-problem task with `hanlin commission` (add
   `--verify` when independent cross-vendor verification is required, and pass
   `--seat <SEAT>` to run parallel seats inside one open formation under the
   wave barrier before verification) and steer a running seat when needed via
   `hanlin post ... --mention <seat>`.
3. Block without model polling via `hanlin wait --formation <ID> --settled
   --json` (run asynchronously so your session wakes automatically once all
   obligations settle and active seats return to `idle`, or an unresolved
   `unknown`/error observation halts).
4. Inspect `reviews` and `unknowns` in the returned view. On an unresolved
   failure, recover with `hanlin seat revoke` plus `hanlin serve` (or
   `commission`), verify any remaining host gates, and close the formation
   (`hanlin formation close --id <ID>`).

## Routing

- CLI grammar: `hanlin --help`
- Charter, core objects, invariants and gaps: [AGENTS.md](AGENTS.md)
- Delivery and Issue governance: [PerishLab GOVERNANCE.md](https://github.com/PerishLab/.github/blob/main/GOVERNANCE.md)
