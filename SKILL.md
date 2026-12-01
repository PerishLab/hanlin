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

Omitting `--tier` reuses the seat's tier or selects standard. Verification
requires a different worker; `--distinct` enforces cross-vendor review. For
disjoint parallel slices in one wave, commission the same `--formation WAVE`
with distinct named `--seat`s and isolated `--cwd`s in one turn (`verifier`
and `verifier-*` are reserved verifier seat names). With `--verify`, default
`author` pairs with `verifier`, while a named `<seat>` pairs with
`verifier-<seat>` in that seat's `--cwd`, promoting each submission immediately
when that verifier seat has no pending same-seat obligation—without waiting
on sibling seats. `--distinct` filters only against the reviewed author's
vendor rather than across sibling seats (another healthy vendor must still be
available in that tier's pool). One `settled` wakeup fires only after the
whole wave settles (`@coordinator` mentions and failures still wake
immediately).

```sh
hanlin commission --formation wave-1 --seat api --goal "wave" --cwd /tmp/w-api --template craft --verify --distinct --summary "api slice" --json
hanlin commission --formation wave-1 --seat ui  --goal "wave" --cwd /tmp/w-ui  --template craft --verify --distinct --summary "ui slice"  --json
```

In agy, commission directly or let child scripts
inherit ANTIGRAVITY_CONVERSATION_ID. Omit `--caller` and end the turn after
dispatch for native wakeup. Use `--caller agy:<target-id>` for another
conversation. In Codex, omit `--caller` when the coordinator thread is loaded
on an addressable app-server and end the turn after commission. The default
TUI uses `$CODEX_HOME/app-server-control/app-server-control.sock`, or
`~/.codex/app-server-control/app-server-control.sock` when `CODEX_HOME` is
unset. Set `HANLIN_CODEX_ENDPOINT` to `unix://ABSOLUTE` or loopback
`ws://HOST:PORT` for an explicit server, or pass
`--caller codex:<endpoint>|<thread>`. The receipt `caller.target` is
`<endpoint>|<thread>` and `caller.instance` is that server's `codexHome`.
An idle thread gets one `turn/start`; a busy thread gets one `turn/steer`
of the active turn returned by a read-only thread query. A `notLoaded` rollout is disk state and is refused.
`stdio` app-server, `codex exec`, `--no-daemon`, non-loopback `ws`, and `wss`
leave `unavailable` on the receipt and still delegate. A rejected or unknown
delivery stays on `caller.error` and on each outstanding receipt. `held` identifies the post sequence and `helddigest` identifies the settlement digest. Each contains its own `event` and `reason`. An interrupted send leaves the same receipt outstanding across daemon restarts. After reconciling the original thread, explicitly disable and rebind the caller to start a new notification cursor if needed. `--caller none` disables callback. agy still wins
when `ANTIGRAVITY_CONVERSATION_ID` is set. In scripts or raw TUIs without a callback, use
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
