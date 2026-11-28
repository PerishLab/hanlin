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
shared posts with read cursors, explicit obligations and review handoffs, and
durable recording of adaptor delivery and execution observations.

The historical metaphor stops at the product name `hanlin`. Internal objects
use direct engineering vocabulary so any taking-over agent can operate the
model on a first read.

## Current baseline

Hanlin currently ships only the governed Rust workspace skeleton (`crates/lib`
and `crates/cli`, with dependency direction `cli -> lib`) wired with Plumb
identity verification and the baseline crate entrypoint. It does not yet
implement local ledger persistence, template CRUD, seat scheduling or live
harness adaptors; those capabilities remain tracked under `## Gaps`.

## Core objects

- **Formation**: One bounded multi-seat collaboration unit declaring its goal,
  required seats, delegation topology and completion authority.
- **Seat**: A named responsibility slot within a `Formation` (such as author or
  verifier) that may exist vacant before a worker binds, hold one active
  binding, or await reassignment while preserving pending obligations.
- **Binding**: One monotonic lease associating a registered worker instance and
  ephemeral role with a `Seat`. Voluntary release, observed disconnect and
  authority revocation are distinct events; superseded bindings cannot speak
  for, close or release the seat.
- **Template**: A mutable capability preset naming a verified supply pool of
  `(vendor, model)` execution candidates (with optional `model` and `harness`
  overrides defaulting to runtime defaults) calibrated for bounded
  whole-problem work. Routine dispatch names a template and task brief while
  Hanlin selects the candidate and snapshots the requested, invoked and
  backend-confirmed identity (`unknown` when unconfirmed).
- **Post**: An idempotent, ordered board entry separating read visibility
  (cursor subscription) from addressee mention and required response.
- **Obligation**: An explicit pending responsibility (implementation, repair,
  independent verification or adjudication) owed by a target `Seat` against a
  specific post or artifact, driving on-demand wakeup without waking passive
  subscribers.
- **Observation**: A source-attributed delivery or execution fact reported by a
  harness adaptor (`accepted`, `started`, `queued`, `completed`, `interrupted`,
  `limited`, `auth_required`, `failed` or `unknown`), kept separate from
  Hanlin's own recorded obligations and review verdicts.

## Invariants

- **Agent-driven delegation without routine human ping-pong**: Once the human
  establishes the goal, authorization and boundary tradeoffs, the coordinating
  agent owns task scoping, template selection, progress follow-up and result
  integration. Escalate to the human only on goal changes, authority expansion
  or unresolved boundary tradeoffs.
- **Three orthogonal state dimensions**: Query worker execution activity,
  pending obligation ownership and artifact review status independently; never
  collapse them into a single `working/waiting/done` label.
- **Monotonic seat bindings and independent verification**: Every mutation or
  completion claim checks the active `Binding` identity so delayed messages
  from a replaced worker are recorded with provenance rather than mutating live
  seat state. Independent verification binds to the specific artifact and its
  authoring worker binding, refusing self-review across role switches.
- **Subscription, mention, obligation and wakeup stay distinct**: Publishing a
  progress `Post` advances cursors without waking idle workers; only an active
  `Obligation` triggers adaptor delivery (`busy_append` or `idle_wake`) to the
  holding `Binding`.
- **Recorded collaboration fact vs. observed execution (`unknown` freeze)**:
  Recording a `Post` and `Obligation` settles collaboration intent, whereas
  pipe write, input echo or backend `queued` status never proves model
  consumption. When a disconnect leaves delivery or turn startup unconfirmed,
  preserve `unknown` on that attempt, halt blind retries and reconcile against
  the binding and native session state first.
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
- Once local runtime state ships, Hanlin's self-contained coordination ledger
  lives under its declared local data home while underlying harness transcripts
  stay in each vendor CLI's own state directory.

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

- Local self-contained ledger, `Formation`/`Seat`/`Binding`/`Template` state
  machine, board CLI verbs and live resident-session adaptors (`agy`, `codex`,
  `claude`, `grok`) are not yet implemented; tracked under
  [PerishLab/hanlin#1](https://github.com/PerishLab/hanlin/issues/1).
