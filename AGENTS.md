# Hanlin

Read the canonical [PerishLab delivery governance](https://github.com/PerishLab/.github/blob/main/GOVERNANCE.md)
at work start and again before delivery or Issue closure. That document owns
organization-wide Issue, pull-request, acceptance, version and release policy;
this file keeps repository-specific charter and constraints without copying it.

## Explored question

How a coordinating agent—entrusted by an operator holding multiple heterogeneous
model subscriptions—delegates bounded whole-problem tasks through reusable
capability templates to resident single-session coding harnesses (`agy`,
`codex`, `claude`, `grok`), coordinates accountable seats, incremental message
delivery, on-demand wakeup and independent verification, and halts visibly on
uncertain delivery without pushing routine dispatch decisions back onto the
human or relying on opaque vendor multi-agent orchestration. Previously, either
the human relayed context manually across isolated sessions or each vendor CLI
trapped collaboration inside a non-interoperable black box.

## Responsibility

Hanlin is a local, self-contained, harness-agnostic coordination control plane
for multi-agent engineering work. It owns formation membership and seats, worker
registration and monotonic seat bindings, template supply selection, ordered
shared posts with per-reader cursors, explicit obligations and automatic review
handoffs, resident harness session dispatch, and durable recording of adaptor
delivery and execution observations.

The historical metaphor stops at the product name `hanlin`. Internal objects
use direct engineering vocabulary so any taking-over agent can operate the
model on a first read.

## Current baseline

Hanlin ships the governed Rust workspace (`crates/lib` and `crates/cli`, with
dependency direction `cli -> lib`) providing:

- Locked atomic local coordination ledger (`Store` over `radicula-lock`) with
  orthogonal domain `Template` x fixed `Tier` (`light` / `standard` / `heavy` / `leader`)
  supply pools with optional `@<effort>` reasoning overrides, monotonic
  `Seat`/`Binding` lifecycle guards, idempotent `Post` sequence advancement,
  independent per-reader `Cursor` acknowledgement, `Obligation` anti-self-review
  enforcement and three-axis `View` inspection.
- Resident single-session downstream `Worker Adaptor` harnesses for `agy`
  (`agy acp --stdio`, handling in-turn `busy_append` prompt ownership transfer
  and post-reload `session/set_model`), `codex` (`codex app-server --stdio`
  with `agents.enabled=false`, `-c model_reasoning_effort=...`, `turn/start`
  and `turn/steer`) and `grok` (`grok agent --no-leader [--always-approve] stdio`
  over ACP JSON-RPC with `session/new`, `session/load`, `session/set_model`,
  `session/set_config_option` `reasoning_effort` and `session/prompt` handoff),
  paired symmetrically with an upstream `Caller Adaptor`. `agy` auto-binds
  `ANTIGRAVITY_CONVERSATION_ID` and wakes through `agentapi send-message`.
  `codex` auto-binds a live app-server thread on the default control socket
  or an explicit loopback `ws://` / `unix://` endpoint and wakes through
  `turn/start` or exact-turn `turn/steer`. If steering explicitly rejects the
  input because the expected turn is no longer active, Hanlin starts one turn
  after confirming the thread is idle. Both forward `@coordinator` mentions
  and abnormal halt wakeups immediately, while `quiescent` settlement fires once
  idempotently only after all author and verification obligations across the
  formation settle.
  A Codex entry with no inbound socket (`stdio` app-server, `codex exec`,
  `--no-daemon`), a non-loopback or `wss` endpoint, or a thread that is only
  `notLoaded` on disk reports that callback is unavailable and does not
  blindly resend.
- Formation daemon (`hanlin serve`), one-command delegation
  (`hanlin commission`, with `--no-serve` to record the formation and
  obligation without auto-spawning background `serve` when hosted by an
  external daemon supervisor), reply-required seat wakeup/steer
  (`hanlin post ... --mention <seat> --reply`), read-only historical post
  lookup (`hanlin read --formation <ID> --sequence <REF>`), read-only
  origin-scoped mount provider (`hanlin [--home DIR] mount read` over
  stdin/stdout JSON v1 with opaque origin-bound pages/cursors, terminal-safe
  text and 32-row / 64 KiB response bounds), automatic
  `Author -> Verifier -> Repair` promotion (pairing default `author` with
  `verifier` and each named `<seat>` with `verifier-<seat>` in that seat's
  `cwd` and `template`, with an optional verifier tier and manual `verifier`
  fallback, promoting each submitted author obligation immediately without
  waiting on sibling seats,
  bounding automatic `Repair` loops per formation via `--repairs`, default `1`,
  with `@coordinator` escalation posts and scope-anchored `Verify` prompts),
  native upstream caller wakeups, and zero-token blocking
  `hanlin wait [--settled]` as fallback for non-callback scripts or raw TUIs
  that wakes immediately on full settlement or any
  `unknown`/`failed`/`limited`/`auth` observation.
  Read-only `hanlin usage [--formation <ID>] [--json]` aggregates completed
  turn counts, protocol-reported native token totals, per-duty obligation
  counts and elapsed milliseconds from the ledger without writing
  `ledger.json`, revision, cursors or seat state. Token fields stay `null`
  (text: `unreported`) when a group has no protocol-reported usage.

Wharf packages the Linux x86_64 GNU and Windows x86_64 MSVC executables for
the release authority in `plumb.toml`. The `hanlin` CLI provides `hanlin skill`
to manage hosted agent seats; `hanlin skill --help` owns those commands. Product
Skill is delivered through Wharf Depot as the sole authority for each release
generation.

## Core objects

- **Formation**: One bounded multi-seat collaboration unit declaring its goal,
  required seats, delegation topology, completion authority, automatic `repairs`
  limit (`--repairs`, default `1`), optional
  `distinct` cross-vendor verification enforcement, and optional upstream
  `Caller` callback target (`vendor`, `target`, mention `cursor`, idempotent
  settlement `digest`, latest callback `error`, and for Codex the bound
  `instance` plus `held` / `helddigest` watermarks that keep an unreachable
  or unknown delivery from being resent). An optional `Origin`
  identifies the session that commissioned the formation by runtime, instance
  namespace and native session ID, independently of its callback target.
- **Seat**: A named responsibility slot within a `Formation` (default
  `author` paired with `verifier`, or named parallel `<seat>` paired with
  reserved `verifier-<seat>`; `verifier` and `verifier-*` are reserved verifier
  seat names) that may exist vacant before a worker binds, hold one active
  binding, or await reassignment while preserving pending obligations. Under
  `--verify`, `verifier-<seat>` inherits the reviewed target's `cwd` and
  `template`. It uses the author's tier unless the commission supplies
  `--verifier-tier`. It automatically rebinds when its required profile changes
  while the seat is idle. A manually bound single `verifier` serves as a fallback.
- **Binding**: One monotonic lease associating a registered worker instance and
  ephemeral role with a `Seat`. Voluntary release, observed disconnect and
  authority revocation are distinct events; superseded bindings cannot speak
  for, close or release the seat.
- **Template**: A mutable domain capability preset organized orthogonally by
  fixed `Tier` (`light`, `standard`, `heavy`, `leader`), each naming a verified
  supply pool of `(vendor, model, effort?)` candidates alongside an explicit
  permission `Policy` (`autonomous` default or `inherit`) calibrated for bounded
  whole-problem work. Both `commission` and `seat bind` require an explicit
  `--tier` alongside the template domain. Hanlin selects a healthy candidate (`--verify` binds an independent seat—`verifier`
  for `author`, or `verifier-<seat>` for a named `<seat>` inheriting target
  `cwd` and `template`—and prefers a distinct vendor when available,
  while `--distinct` enforces strict cross-vendor supply scoped to the
  author vendor(s) reviewed by that verifier seat) and snapshots the requested
  tier, model, effort,
  entrypoint and honestly observed backend-confirmed identity (`null` when the
  backend omits it). Set standing guidance with `template set --charter`.
  An explicit `--tier` sets or clears that tier’s guidance. A binding snapshots
  the template and tier guidance together for the worker session primer.
  Charter updates can omit `--supply` for a configured tier.
  Commission accepts mutually exclusive `--vendor <agy|codex|claude|grok>`
  and `--pin <vendor:model[@effort]>` to save a seat preference in its tier.
  For a delivery reminder, pass `--window short` (15 minutes) or
  `--window medium` (45 minutes) on `commission` or `obligation assign`.
  Each obligation starts its clock at its first `started` observation.
  A verification or repair inherits the reviewed obligation's window and starts
  a fresh clock. A separate commission without a window disables reminders for
  that delegation. Author submission and verifier judgment end their respective
  windows. When a window expires, `serve` records one board post mentioning
  `@coordinator` with the seat, obligation, expected duration and elapsed time.
  The existing caller callback delivers it while work continues.
  Paired verifiers choose supply from the author's tier by default. Pass
  `--verifier-tier` with `commission --verify` to select a different tier.
  `seat bind` accepts the same supply preference flags to select a vendor or
  exact candidate for the binding.
- **Post**: An idempotent, ordered board entry separating board sequence
  advancement from addressee mention, reader cursor acknowledgement and
  required response.
- **Obligation**: An explicit pending responsibility (implementation, repair,
  independent verification or decision) owed by a target `Seat` against a
  specific post or artifact, driving on-demand wakeup without waking passive
  subscribers.
- **Observation**: A source-attributed delivery or execution fact reported by a
  harness adaptor (`queued`, `accepted`, `started`, `completed`, `unknown`,
  `failed`, `limited` or `auth`), kept separate from Hanlin's own recorded
  obligations and review verdicts. Completed turns may carry optional native
  `usage` (`input` / `cached` / `output` / `reasoning` / `total`) and
  `elapsed_ms` when the adaptor reported them; omitted fields stay `null`
  so older `ledger.json` files remain readable.

## Tier selection

Choose the author and verifier tiers independently by uncertainty and
deterministic gate coverage. Start with `light` for low-uncertainty work such
as read-only surveys, rebases, mechanical fixes, or small changes covered by
strong tests and build checks. Use `standard` for routine engineering changes,
`heavy` for difficult implementation or review with a known direction, and
`leader` for work that needs the strongest models because complexity is
still unclear, the root cause is unknown, or the problem spans the architecture.

Before using `leader` for either seat, ask the user unless they already authorized
it for this delegation. Explain which uncertainty remains, what lower-cost
investigation or decomposition you tried, and how many seats need `leader`.
The coordinator applies this convention through delegation guidance.

```sh
hanlin commission --formation wave-1 --goal "Ship API and UI" --seat api \
  --cwd PATH_A --template craft --tier heavy --verify --verifier-tier light \
  --summary "Implement the API contract"
hanlin commission --formation wave-1 --goal "Ship API and UI" --seat ui \
  --cwd PATH_B --template craft --tier standard --verify --verifier-tier light \
  --summary "Update the UI integration"
```

## Invariants

- **Agent-driven delegation without routine human ping-pong**: Once the human
  establishes the goal, authorization and boundary tradeoffs, the coordinating
  agent owns task scoping, template selection, progress follow-up and result
  integration. Escalate to the human only on goal changes, authority expansion
  or unresolved boundary tradeoffs.
- **One delegation layer**. Worker processes inherit `HANLIN_DEPTH=1`.
  Only the root coordinator can run `commission` or `seat bind`. Workers
  request further delegation by posting findings to `@coordinator`.
- **Three orthogonal state dimensions**: Query worker execution activity,
  pending obligation ownership and artifact review status independently; never
  collapse them into a single `working/waiting/done` label.
- **Formation origin**. Commission records the optional origin with formation
  creation and the initial obligation in the same ledger transaction. Multiple
  formations can share one origin. The stored origin is immutable, and both
  `formation list --origin` and `mount read` match all three components in a
  read-only query. `mount read` binds every opaque page and cursor token to the
  request origin, never leaks untagged legacy or foreign-origin formations, and
  never mutates `ledger.json`, reader cursors or seat activity.
- **Monotonic seat bindings and independent verification**: Every mutation or
  completion claim checks the active `Binding` identity so delayed requests
  from a replaced worker are refused rather than mutating live seat state.
  Independent verification binds to the specific artifact and its authoring
  worker and binding, refusing self-review across role switches. Default
  `author` pairs with `verifier`, while a named `<seat>` under `--verify`
  pairs with `verifier-<seat>` (inheriting target `cwd` and `template` and
  using the author's tier or its explicitly selected verifier tier,
  auto-rebinding when idle if the required profile changes, with manual single
  `verifier` fallback). Each submitted author obligation promotes immediately
  to `Verify` whenever its paired verifier seat has no same-seat pending
  obligation blocking it, without waiting on parallel sibling author seats.
  Strict `--distinct` dispatch compares per verifier seat—requiring a healthy
  verifier vendor distinct from the author vendor(s) reviewed by that verifier
  seat rather than the union across independent sibling seats. Formation
  `quiescent` settlement fires a single idempotent callback only after all
  author and verification obligations in the wave settle. Automatic `Repair`
  handoff is bounded per formation (`--repairs`, default `1`, including `0` to
  escalate on the first rejection): once a lineage reaches that count of prior
  `Repair` obligations, a rejected `Verify` verdict publishes an `@coordinator`
  escalation post instead of spawning another `Repair`, while manual
  `obligation assign --duty repair` remains available. `Verify` prompts anchor
  review non-destructively to the stated task, acceptance criteria, claimed
  boundary and repository gates without blocking approval on out-of-scope
  suggestions. A provisioning
  failure records a stale binding and wakes the coordinator with a failed
  observation.
- **Board sequence, reader cursor, obligation and wakeup stay distinct**:
  Publishing a `Post` advances the formation's latest board sequence (exposed
  consistently as `#<sequence>` via `post.reference`) without advancing other
  readers' read cursors or waking idle workers; a reader's cursor advances only
  when that reader explicitly acknowledges read progress, `hanlin read
  --formation <ID> --sequence <REF>` re-reads any historical post `#<sequence>`
  purely read-only without mutating cursors, revision or seat activity,
  `hanlin usage [--formation <ID>]` aggregates turn, duty and native token
  totals without mutating `ledger.json`, revision, cursors or seat activity
  (`--formation` on an unknown id is a missing-formation error), an
  active `Obligation` triggers `idle_wake`, a fresh `@seat` mention to a busy
  worker triggers `busy_append`, and `hanlin post --mention <seat> --reply`
  atomically assigns a `Decide` `Obligation` (without triggering `verifier`
  promotion) regardless of seat activity, waking an idle seat or steering a
  running turn via `busy_append`. Submitting a `Decide` answer without an
  explicit post links a reply already published by that binding or publishes
  the answer and settles the obligation in one transaction.
- **Recorded collaboration fact vs. observed execution (`unknown` freeze)**:
  Recording a `Post` and `Obligation` settles collaboration intent, whereas
  pipe write, input echo or backend `queued` status never proves model
  consumption. Active bindings persist `inflight` obligations so a `serve`
  restart while a turn was in flight, or any disconnect leaving an active turn
  unconfirmed, marks the binding `stale`, records `unknown` on that observation,
  halts blind retries and unblocks `wait --settled` visibly.
- **Closed formations and cross-formation boundaries**: Closed formations
  reject new mutations (`publish`, `assign`, `bind`, `submit`, `judge`), and
  obligations reject cross-formation `against` references as policy faults.
- **Single-session core harnesses only**: Workers run with vendor multi-agent
  and native swarm features disabled; each adaptor enforces and verifies single
  leaf-session execution under existing operator-custodied subscription logins.
- **External authorities preserved**: `Concord` owns Git worktrees, Claims and
  Issue execution; `Plumb` and `Ectropy` own repository and build guards;
  `Runseal` owns external credentials. Hanlin passes opaque scope paths and
  never creates shadow repository clones or a second Issue ledger.

## Non-goals

- No takeover or bridging of vendor-native swarm sessions started inside `agy`,
  `codex`, `claude` or `grok`.
- No runtime startup dependency on `Stim`, `Posta` or `Legatio` during
  self-contained cold-start closure.
- No replacement for `Foundry` (event-driven single-Issue fabrication pipeline)
  or `Concord` (Issue and worktree control plane).
- No multi-host distributed scheduler or ambient credential store.

## Native records

- Domain planning lives in GitHub Project `Hanlin · Cold-start`
  (`PerishLab/15`); bounded work, decisions, probe evidence and acceptance live
  in `PerishLab/hanlin` Issues and pull requests.
- Local code payload, Claims and Boundaries live in Concord's managed Space.
- Hanlin's self-contained coordination ledger (`ledger.json`, `ledger.lock` and
  `serve-<formation>.lock`) lives under its declared local data home (`--home`
  or `HANLIN_HOME`, defaulting to `plumb::config::data("hanlin")`:
  `~/.hanlin` on Linux/macOS and `%LOCALAPPDATA%\hanlin` on Windows) while underlying
  harness transcripts stay in each vendor CLI's own state directory.

## Verification

- Repository baseline and every change must pass `plumb doctor .`, `ectropy .`,
  `plumb guard`, `cargo fmt --all --check`,
  `cargo clippy --locked --workspace --all-targets -- -D warnings` and
  `cargo test --locked --workspace`.

## Exit condition

- **Retirement**: Retire if a single open local protocol across heterogeneous
  coding CLIs natively satisfies shared obligation tracking, monotonic seat
  handoffs, template load scheduling and `unknown`-safe disconnect visibility
  under personal subscriptions without vendor lock-in.
- **Split**: Once self-contained cold-start closure stabilizes under real
  workload, evaluate extracting generic message/cursor primitives toward
  `Stim`/`Posta` or single-session harness execution control toward `Legatio`
  through explicit boundary-change Issues.

## Gaps

- The resident subprocess adaptor for `claude` (`stream-json`) is tracked under
  [PerishLab/hanlin#1](https://github.com/PerishLab/hanlin/issues/1).
