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
hanlin template list --json
hanlin commission --formation <ID> --goal "<GOAL>" --cwd <PATH> --template craft --verify --distinct --summary "<TASK>" --json
# Explicit complexity tier (`light` | `standard` default sweet-spot | `heavy`):
hanlin commission --formation <ID> --goal "<GOAL>" --cwd <PATH> --template kernel --tier heavy --verify --distinct --summary "<TASK>" --json
# Read-only single-repo reconnaissance on light tier:
hanlin commission --formation <ID> --goal "<GOAL>" --cwd <PATH> --template scout --tier light --summary "<TASK>" --json
# Supply & pin format: `<vendor>:<model>[@<effort>]` (`low|medium|high|xhigh`; vendors: `agy`, `codex`, `grok`, `claude`).
# In an agy session, run commission directly. Child scripts inherit the caller environment.
# Let the script inherit ANTIGRAVITY_CONVERSATION_ID and omit --caller. End your turn after dispatch.
# To wake a different conversation intentionally, pass --caller agy:<target-id>.
# For non-callback scripts or raw TUIs, wait explicitly:
hanlin wait --formation <ID> --settled --timeout 600 --json
hanlin status --formation <ID> --json
```

## Resident domain x tier routing

1. **Domain selects the problem type.** Fixed tiers (`light`, `standard`, `heavy`) select complexity headroom. Candidates in each (domain, tier) pool are equally qualified for authoring and verification, and selection rotates through the pool using its round-robin cursor.
   - **`craft`** covers bounded multi-file feature delivery, CLI/service control planes, workflow wiring, and UI/frontend work. Use `light` for `<= 3`-file local fixes/config sync, default `standard` for clear multi-module features, and `heavy` for cross-subsystem refactors. Keep reviewer reasoning effort `>=` author effort to avoid multi-round piecemeal rejections.
   - **`kernel`** covers compiler type/borrow fixed points, concurrency/lock invariants, security/auth boundaries, binary ABI/relocation layouts, and standalone deep code audits. Route invariant-dense work directly to this domain.
   - **`scout`** covers read-only codebase reconnaissance, AST/line-budget mapping, cross-repo dependency surveys, and build/ops log forensics. Explicitly pass `--tier light` for single-repo scouting, `standard` for cross-repo tracing, and `heavy` for estate-wide root-cause analysis.
2. **Actionable `summary` cards**: When defining steady-state templates with `hanlin template set --summary "..."`, write decision criteria (target problem traits, `light`/`standard`/`heavy` cutoffs, and escalation boundary to sibling domains) rather than generic slogans so cold-start coordinators pick the right cell on the first try.

## Minimal routine flow

1. Inspect steady-state domain templates (`hanlin template list --json`) or configure/update tiers via `hanlin template set --name <DOMAIN> [--tier <light|standard|heavy>] --supply <vendor>:<model>[@<effort>]` (preserving sibling tiers and existing `--policy` when omitted; new templates default to `--policy autonomous`, or pass `--policy inherit` to keep harness approval prompts).
2. Delegate a bounded whole-problem task with `hanlin commission --template <DOMAIN> [--tier <light|standard|heavy>]` (omitting `--tier` reuses the seat's saved tier or defaults to `standard`; add `--verify` to bind an independent verifier seat preferring a distinct vendor when available, or `--verify --distinct` to enforce strict cross-vendor supply, and pass `--seat <SEAT>` to run parallel seats inside one open formation under the wave barrier before verification). Steer a running seat when needed via `hanlin post ... --mention <seat>`, and add `--reply` (`hanlin post ... --mention <seat> --reply [--tier <light|standard|heavy>]`) to assign a `Decide` obligation that steers a busy seat or wakes an idle seat on an open formation.
3. Inside an `agy` coordinator session, `commission` (`--caller auto` by default, override with `--caller agy:<ID>` or `--caller none`) binds your session automatically via `ANTIGRAVITY_CONVERSATION_ID` and returns immediately: end your turn without calling `hanlin wait` and Hanlin's `Caller Adaptor` (`agentapi send-message`) will wake you natively on `@coordinator` mentions, quiescent settlement, or abnormal `unknown`/failure halts. In scripts or raw TUIs without callback binding, block without model polling via `hanlin wait --formation <ID> --settled --json`.
4. Inspect `reviews`, `awaiting`, `closable`, `caller.error` and `unknowns` in `hanlin status --formation <ID> --json` (or the wake message / `wait` view). If commissioned without `--verify`, run `hanlin obligation judge` on `awaiting` IDs until `closable` is `true`. On an unresolved failure, recover with `hanlin seat revoke` plus `hanlin serve` (or `commission`), verify any remaining host gates, and close the formation (`hanlin formation close --id <ID>`).

Set standing worker guidance with `hanlin template set --charter <TEXT>`.
With `--tier`, the guidance applies to that tier and an empty value clears it.
Omit `--supply` when the matching tier already has supply.

Only the root coordinator delegates. Inside a worker seat, post findings to
`@coordinator` when more help is needed. For a `Decide` obligation, submit the
answer with `obligation submit --artifact <ANSWER>` to settle the obligation
and record its board reply in one step.

### Finding formations by originating session

Pass `--origin <RUNTIME> <NAMESPACE> <SESSION>` to the first `commission` for
a formation. The three fields identify the origin independently of `--caller`.
For local Codex shells, set `HANLIN_CODEX_NAMESPACE` to a stable, distinct value
for each runtime instance. Hanlin combines it with `CODEX_THREAD_ID` when both
are set. Use an explicit tuple for a remote runtime and `--no-origin` to skip
automatic recording. A thread ID alone yields an untagged formation.

Use the same tuple after resuming the session. The query returns all matching
formations, including closed ones, and leaves the ledger untouched.

```bash
hanlin formation list --origin codex workstation-cli <THREAD_ID> --json
```

For read-only mount consumers (e.g. Bagua v1), query origin-scoped summary,
formations, seats, obligations, reviews and `#<seq>` raw posts over stdio via
`hanlin [--home DIR] mount read` (one UTF-8 JSON request on stdin, one JSON
response `<= 32` rows and `<= 64 KiB` on stdout, zero ledger writes or wakes):

```bash
printf '{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"A"},"page":"root","cursor":null}\n' \
  | hanlin --home <DIR> mount read
```

An open formation accepts further commissions with its recorded origin or
with origin omitted. A different origin returns a conflict. Existing untagged
formations stay untagged when commissioned from a Codex shell with automatic
origin enabled. Explicit origin on an existing untagged formation conflicts.

### Citing and re-reading board posts

Every `hanlin post` receipt and `hanlin inbox` item exposes both the formation board `sequence` (e.g. `2`) and collaborator `reference` (`"#2"`). Collaborators always cite `#<sequence>` (never internal `post.id`). Once `inbox --ack` advances a reader cursor, re-read any historical post `#<seq>` strictly read-only (without advancing cursors, mutating revision, or waking workers) via `hanlin read`:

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
