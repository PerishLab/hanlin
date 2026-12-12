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

hanlin --json usage --formation FIRST --formation SECOND --since 2026-12-12

Repeat --formation to reconcile an explicit set. Repeated IDs count once. Every ID must
exist. --responsibility takes a single formation. Reconciliation uses observation wall
time, historical bindings and inclusive bounds. It lists completed turns, missing
measurements and their available evidence. Failure observations count separately.
Delivery state is the linked obligation's current state. Dispatch, handoff, retry and
reminder describe observed triggers. Busy appends and ambiguous turns stay unattributed.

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
";

pub fn run(home: &Path, json: bool, cmd: Command) -> Outcome<String> {
    let Command::Usage {
        formation,
        responsibility,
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
    if reconcile && responsibility {
        return Err(Fault::new(
            Class::Input,
            "--responsibility requires exactly one --formation",
        ));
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
            if responsibility {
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
