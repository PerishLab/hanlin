---
name: hanlin
description: Operate Hanlin, the PerishLab harness-agnostic specialist seat and live-session coordination control plane.
---

# Hanlin

Hanlin lets a coordinating agent delegate bounded whole-problem tasks through
orthogonal domain x tier capability templates across resident single-session
coding harnesses (`agy`, `codex` and `grok`) without relying on vendor-native
multi-agent features. Its responsibility, core objects and invariants are owned
by [AGENTS.md](AGENTS.md).

## Entry

Select an explicit or default state home (`--home` or `HANLIN_HOME`, defaulting
to `plumb::config::data("hanlin")`: `~/.hanlin` on Linux/macOS and
`%LOCALAPPDATA%\hanlin` on Windows):

```bash
hanlin template set --name systems --tier standard --supply agy:gemini-4-argon-medium --supply codex:gpt-6.2-sol@medium --json
hanlin template set --name systems --tier heavy --supply grok:grok-5@high --supply codex:gpt-6.2-sol@xhigh --supply agy:gemini-4-hydrogen-high --json
hanlin commission --formation <ID> --goal "<GOAL>" --cwd <PATH> --template systems --tier heavy --verify --distinct --summary "<TASK>" --json
# Supply & pin format: `<vendor>:<model>[@<effort>]` (`low|medium|high|xhigh`; vendors: `agy`, `codex`, `grok`, `claude`).
# Optional strictness: `--verify --distinct` requires >=2 healthy vendors; `--policy inherit` omits skip-permission flags.
# Inside agy sessions (`--caller auto`), end your turn after `commission` to be woken natively.
# For non-callback scripts or raw TUIs, wait explicitly:
hanlin wait --formation <ID> --settled --timeout 600 --json
hanlin status --formation <ID> --json
```

## Minimal routine flow

1. Ensure steady-state domain capability templates exist (`hanlin template list` /
   `set --name <DOMAIN> [--tier <light|standard|heavy>] --supply <vendor>:<model>[@<effort>]`,
   preserving sibling tiers and existing `--policy` when omitted; new templates
   default to `--policy autonomous`, or pass `--policy inherit` to keep harness
   approval prompts).
2. Delegate a bounded whole-problem task with `hanlin commission --template <DOMAIN> [--tier <light|standard|heavy>]`
   (omitting `--tier` reuses the seat's saved tier or defaults to `standard`; add
   `--verify` to bind an independent verifier seat preferring a distinct vendor
   when available, or `--verify --distinct` to enforce strict cross-vendor
   supply, and pass `--seat <SEAT>` to run parallel seats inside one open
   formation under the wave barrier before verification), steer a running seat
   when needed via `hanlin post ... --mention <seat>`, and add `--reply`
   (`hanlin post ... --mention <seat> --reply [--tier <light|standard|heavy>]`)
   to assign a `Decide` obligation that steers a busy seat or wakes an idle seat
   on an open formation (supplying `--cwd`, `--template` and optional `--tier`
   if the seat has none saved) to answer on the board and settle the `Decide`
   obligation without re-commissioning.
3. Inside an `agy` coordinator session, `commission` (`--caller auto` by
   default, override with `--caller agy:<ID>` or `--caller none`) binds your
   session automatically via `ANTIGRAVITY_CONVERSATION_ID` and returns
   immediately: end your turn without calling `hanlin wait` and Hanlin's
   `Caller Adaptor` (`agentapi send-message`) will wake you natively on
   `@coordinator` mentions, quiescent settlement, or abnormal `unknown`/failure
   halts. In scripts or raw TUIs without callback binding, block without model
   polling via `hanlin wait --formation <ID> --settled --json`.
4. Inspect `reviews`, `awaiting`, `closable`, `caller.error` and `unknowns` in
   `hanlin status --formation <ID> --json` (or the wake message / `wait` view).
   If commissioned without `--verify`, run `hanlin obligation judge` on
   `awaiting` IDs until `closable` is `true`. On an unresolved failure, recover
   with `hanlin seat revoke` plus `hanlin serve` (or `commission`), verify any
   remaining host gates, and close the formation
   (`hanlin formation close --id <ID>`).

### Citing and re-reading board posts

Every `hanlin post` receipt and `hanlin inbox` item exposes both the formation
board `sequence` (e.g. `2`) and collaborator `reference` (`"#2"`). Collaborators
always cite `#<sequence>` (never internal `post.id`). Once `inbox --ack`
advances a reader cursor, re-read any historical post `#<seq>` strictly
read-only (without advancing cursors, mutating revision, or waking workers) via
`hanlin read`:

```bash
# 1. Post receipt / inbox exposes `"sequence": 2, "reference": "#2"` — cite `#2`
hanlin post --formation <ID> --author coordinator --key p-2 --body "see #1" --json
hanlin inbox --formation <ID> --reader coordinator --ack --json

# 2. Re-read an already-acknowledged post read-only (`"#2"` or `2`)
hanlin read --formation <ID> --sequence "#2" --json
hanlin read --formation <ID> --sequence 2 --json
```

## Routing

- CLI grammar: `hanlin --help`
- Charter, core objects, invariants and gaps: [AGENTS.md](AGENTS.md)
- Delivery and Issue governance: [PerishLab GOVERNANCE.md](https://github.com/PerishLab/.github/blob/main/GOVERNANCE.md)
