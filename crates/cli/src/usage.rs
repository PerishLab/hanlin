use crate::command::Command;
use crate::parse::{level, render, runtime};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::store::Store;
use hanlin::view::{Card, Probe, instant};
use std::path::Path;

pub const HELP: &str = "\
Ledger observations store raw token facts only (input, cached, cache_write, output, reasoning, total). \
Prices and currency never enter ledger.json.

Query-time valuation reads <hanlin_home>/rates.toml when present; missing default is unpriced. \
--rates PATH is required to exist and parse.
rate_source is default_loaded, default_missing or explicit_loaded.

For all formations or one formation, priced_turns counts matches to metered rules.
Per currency and tier, estimates show matched, estimated and missing completed turns.
known_subtotal sums only supported estimates. It is null when none qualify, and zero
for measured zero costs. costs and tier cost require complete coverage in their group.
These are estimates, not invoices. Failed and unknown deliveries are counted separately.
Ordinary estimates honor explicit inclusion flags and Codex defaults. Otherwise cache
reads are included in input, and reported cache writes and reasoning are separate.
A distinct rate or separately counted category can require its own measurement.
Cache reads and writes default to the input rate. Reasoning defaults to the output
rate. Missing rates leave the estimate unknown unless the affected count is zero.

[[rates]]
match = \"santi:teamo/mimo/*\"
billing = \"metered\"
currency = \"CNY\"
input = 2.0
cached = 0.2
cache_write = 2.5
output = 8.0
reasoning = 8.0
input_includes_cached = true
output_includes_reasoning = false

[[rates]]
match = \"codex:*\"
billing = \"subscription\"

Exact vendor:model wins over the longest prefix wildcard (*). Per-1M token rates. \
billing=subscription reports subscription (never 0.0). Unmatched slices are unpriced.

Also accepted: [rates.\"vendor:model\"] table map. Time bounds are inclusive.

hanlin usage --formation EXAMPLE --responsibility
hanlin --json usage --formation EXAMPLE --responsibility --since 2026-12-12 --until 2026-12-13
hanlin --json usage --original ID

hanlin --json usage --formation FIRST --formation SECOND --since 2026-12-12

Repeat --formation to reconcile an explicit set. Repeated IDs count once. Every ID must
exist. --responsibility takes a single formation. Reconciliation uses observation wall
time, historical bindings and inclusive bounds. It lists completed turns, missing
measurements and their available evidence. Failure observations count separately.
Delivery state is the linked obligation's current state. Dispatch, handoff, retry and
reminder describe observed triggers. Busy appends and ambiguous turns stay unattributed.

In deliveries, by_configuration groups assigned review policies and by_path groups
recorded verdicts. A direct verdict has no intervening Verify. Automatic and manual
identify how a Verify was assigned. Mixed paths span multiple kinds of verdicts.
Unknown preserves gaps in the record. Each grouping partitions the same settled roots.
Independent counts roots with separate verifier evidence for every attempt. It does
not establish model diversity. Vendor and tier filters use the original implementation
submission for chain quality and the binding that ran each turn for usage. Roots with
no proven submission binding count as unattributed in the unfiltered totals.

Raw fields are sums of reported values, with overlapping counts and partial coverage.
Use comparable input and output separately. Never add cached or reasoning to a count
that includes them, subtract an unreported subset, or sum native total with components.
For reconciliation, a matching rate rule may explicitly declare input_includes_cached,
input_includes_cache_write and output_includes_reasoning. False means separately counted.
Codex defaults to included subsets. Other layouts need an explicit matching rule.
An unknown layout, missing required field or incompatible count can leave a metric unknown.
Billing labels come from the rate card. Reconciliation does not estimate charges or savings.

Responsibility enrolls original implementations by creation time and follows their evidence
through the current ledger, including later work and verdicts. Missing enrollment times are
listed separately when bounds are supplied. Vendor/tier and turn-time filters keep their
existing meaning for usage and first pass. Responsibility follows the whole enrolled chain.
Only effective submissions, blocks, resumes and judgments write transition facts in the
same ledger transaction. Wall time uses Unix epoch milliseconds. Ledger IDs order events
even at equal times. Intervals are computed (including 0 ms), open (waiting for an end),
missing (incomplete evidence) or clock_regression (end before start). Historical endpoints
are never backfilled. Waits can overlap other intervals. Do not sum them for delivery time.
The enrollment_to_verdict interval uses the last required judgment in ledger order.

rejection_to_repair follows the same original creation window across selected formations.
Vendor and tier filter turns only for this purpose. Each rejected Verify in an enrolled
chain counts once. The start is its own rejected transition (ID and epoch ms). The end is
the first Repair by ledger ID whose against names that Verify in the same formation
(ID and creation ms). A missing Repair is unpaired. Missing endpoint evidence and clock
regressions are counted separately. Coverage is computed / rejected_verifies, unknown
with no rejections. Only computed intervals (including zero) enter p50_ms, p90_ms and
max_ms. Percentiles use ascending rank ceil(p * count), starting at 1. No samples means
unknown. Intervals list longest first, then unavailable ones, with ties by Verify ID.
These intervals measure registration delay and cannot establish idle time.

--original limits the report to one original Implement, including its reviews, repairs,
continuations and investigations. The formation can be inferred. Time bounds enroll the
original, then the report reads all directly linked receipts by historical binding. Each
observation counts once. Amounts require sufficient metered evidence for every completed
turn in a tier slice. Subscription and unpriced slices have no amount.

hanlin obligation relieve --obligation ID --substitute ID --reason TEXT --key KEY

relieve closes only a failed review or an answered duplicate reminder after checking the
substitute. Review summaries must match after each formation resolves cited revisions; an automatic
promotion may differ only by its local parent id. An explicit review target must match that review's own parent delivery, including
when the substitute review closes the parent. With no review artifact, the tested object is
the against parent. An unpinned material citation proves the judged tree only while that
material still has one revision. A reminder must name the real reply sequence, author and
mentioned seat. Question text keeps each citation in place and resolves it per formation with
that same non-drifting revision rule.
unknown, release, revoke or a stale seat does not prove the review ended; only failed,
limited or auth does. A substitute may live in another
formation of this ledger. The command stores the obligation ids and does not point against
across formations. Relieved work is not an approval
and not a new submission. first_pass, rejection and failure counts stay on the original
observations and verdicts. Responsibility prints a relief line with the substitute and reason.
";

pub fn run(home: &Path, json: bool, cmd: Command) -> Outcome<String> {
    let Command::Usage {
        formation,
        responsibility,
        original,
        since,
        until,
        vendor,
        tier,
        rates,
        pretty,
    } = cmd
    else {
        return Err(Fault::new(Class::State, "usage"));
    };
    let _ = pretty;
    let reconcile = formation.len() > 1;
    if reconcile && (responsibility || original.is_some()) {
        let detail = if responsibility {
            "--responsibility requires exactly one --formation"
        } else {
            "--original accepts at most one --formation"
        };
        return Err(Fault::new(Class::Input, detail));
    }
    let card = Card::open(home, rates.as_deref())?;
    let probe = Probe {
        formation: formation.first().filter(|_| !reconcile).cloned(),
        since: since.as_deref().map(instant).transpose()?,
        until: until.as_deref().map(instant).transpose()?,
        vendor: vendor.map(runtime),
        tier: tier.map(level),
        card,
    };
    let report = if reconcile {
        Store::read(home)?.reconcile(probe, formation.into_iter().collect())?
    } else {
        Store::query(home, |s| {
            if let Some(id) = original {
                s.chain(probe, id)
            } else if responsibility {
                s.trace(probe)
            } else {
                s.report(probe)
            }
        })?
    };
    if json {
        render(&report, true)
    } else {
        Ok(report.render())
    }
}
