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
    let card = Card::open(home, rates.as_deref())?;
    let probe = Probe {
        formation,
        since: since.as_deref().map(instant).transpose()?,
        until: until.as_deref().map(instant).transpose()?,
        vendor: vendor.map(runtime),
        tier: tier.map(level),
        card,
    };
    let report = Store::query(home, |s| {
        if responsibility {
            s.trace(probe)
        } else {
            s.report(probe)
        }
    })?;
    if json {
        render(&report, true)
    } else {
        Ok(report.render())
    }
}
