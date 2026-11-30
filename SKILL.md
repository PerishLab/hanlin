---
name: hanlin
description: Delegate bounded work to resident coding sessions and verify it through Hanlin.
---

Use `hanlin --help` for commands. Select the ledger with `--home DIR` or
`HANLIN_HOME`. Only the root coordinator commissions work or binds seats.
Workers ask @coordinator for further delegation.

Inspect `hanlin template list --json`. Use craft for features and integration,
kernel for invariant-heavy changes, scout for read-only investigation. Pick
light for a local fix or survey, standard for multi-module work, heavy for
cross-subsystem work. Each tier rotates through its supply pool. Configure
`hanlin template set --name craft --tier standard --supply vendor:model[@effort]`. Set
standing guidance with `--charter`. Omit supply for a configured tier.

```sh
hanlin commission --formation ID --goal "goal" --cwd PATH --template craft --verify --distinct --summary "task" --json
hanlin status --formation ID --json
```

Omitting `--tier` reuses the seat's tier or selects standard. Use `--seat`
for parallel work in the same formation. Verification requires a different
worker. Use `--distinct` for cross-vendor review. In agy, commission directly
or let child scripts
inherit ANTIGRAVITY_CONVERSATION_ID. Omit `--caller` and end the turn after
dispatch for native wakeup. Use `--caller agy:<target-id>` for another
conversation. In scripts or raw TUIs without a callback, use
`hanlin wait --formation ID --settled --json`. Inspect unknowns, awaiting
reviews, caller errors and closable status. Resolve uncertain delivery before
reassignment. Close the formation after settlement.

Post a request with a stable key. A reply-required mention wakes or steers
the seat. Acknowledge your inbox and cite posts by sequence. Only the active
binding submits its artifact or Decide answer. Verifiers judge independently.

```sh
hanlin post --formation ID --author coordinator --key KEY --mention author --reply --body "question"
hanlin inbox --formation ID --reader author --ack
hanlin read --formation ID --sequence '#2'
hanlin obligation submit --obligation N --binding B --artifact ANSWER
```

Set `--origin RUNTIME NAMESPACE SESSION` on the first commission. In local
Codex, set a stable per-instance namespace (e.g. `export HANLIN_CODEX_NAMESPACE=lab`).
Hanlin combines it with CODEX_THREAD_ID. Use `--no-origin` to opt out.
An existing formation keeps its origin. Query that exact tuple after resume
with `hanlin formation list --origin codex lab A --json`.

Bagua and other mount clients read the same origin through stdio. Supply
one UTF-8 JSON request per invocation. Use returned page and cursor tokens
with the same origin. Each response holds at most 32 rows and 64 KiB.
Reading leaves the ledger and reader cursors untouched.

```sh
printf '%s\n' '{"version":1,"origin":{"runtime":"codex","namespace":"lab","session":"A"},"page":"root","cursor":null}' | hanlin --home DIR mount read
```

[Product charter](https://github.com/PerishLab/hanlin/blob/main/AGENTS.md)
