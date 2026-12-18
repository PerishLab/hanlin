use crate::action::{Materials, Mount, Preset, Roster, Team, Work};
use crate::parse::{Level, Runtime, Signal};
use clap::{ArgAction, Parser, Subcommand};
use hanlin::model::Window;
use plumb::skill::command::Deed;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "hanlin",
    version = version(),
    about = "Harness-agnostic specialist seat and live-session coordination control plane."
)]
pub struct Cli {
    #[arg(long, global = true)]
    pub home: Option<PathBuf>,
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    Template {
        #[command(subcommand)]
        action: Preset,
    },
    Formation {
        #[command(subcommand)]
        action: Team,
    },
    Seat {
        #[command(subcommand)]
        action: Roster,
    },
    #[command(
        about = "Share named, revisioned text inside a formation",
        after_long_help = hanlin::material::HELP
    )]
    Material {
        #[command(subcommand)]
        action: Materials,
    },
    Post {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        author: String,
        #[arg(long)]
        binding: Option<u64>,
        #[arg(long)]
        key: String,
        #[arg(long, help = hanlin::material::HELP)]
        body: String,
        #[arg(
            long,
            help = "Notify a seat. Use --mention coordinator for a coordinator request. A bound seat cannot start with standalone @coordinator without this flag. Omit for ordinary evidence."
        )]
        mention: Vec<String>,
        #[arg(long)]
        reply: bool,
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(long)]
        template: Option<String>,
        #[arg(long, value_enum)]
        tier: Option<Level>,
        #[arg(long, default_value_t = 180)]
        idle: u64,
    },
    Inbox {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        reader: String,
        #[arg(long)]
        ack: bool,
    },
    Read {
        #[arg(long)]
        formation: String,
        #[arg(long, allow_hyphen_values = true)]
        sequence: String,
    },
    Mount {
        #[command(subcommand)]
        action: Mount,
    },
    Obligation {
        #[command(subcommand)]
        action: Work,
    },
    Observe {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        seat: String,
        #[arg(long)]
        binding: u64,
        #[arg(long)]
        obligation: Option<u64>,
        #[arg(long)]
        delivery: Signal,
        #[arg(long)]
        detail: String,
    },
    Status {
        #[arg(long)]
        formation: String,
    },
    #[command(about = "Read one agy usage --json result from stdin (up to 1 MiB)")]
    Quota {
        #[arg(
            long,
            help = "Local alias supplied by caller, with no authentication role"
        )]
        account: String,
    },
    #[command(
        about = "Read-only native token and turn usage from the ledger",
        after_long_help = crate::usage::HELP
    )]
    Usage {
        #[arg(
            long,
            help = "Select a formation; repeat for a reconciliation of the selected set"
        )]
        formation: Vec<String>,
        #[arg(
            long,
            requires = "formation",
            help = "Trace original implementation obligations and their binding evidence"
        )]
        responsibility: bool,
        #[arg(
            long,
            help = "Trace a single original Implement and tally its linked receipts"
        )]
        original: Option<u64>,
        #[arg(
            long,
            help = "Inclusive lower bound: epoch milliseconds, 10-digit epoch seconds, RFC3339 YYYY-MM-DDTHH:MM:SSZ, or YYYY-MM-DD UTC"
        )]
        since: Option<String>,
        #[arg(
            long,
            help = "Inclusive upper bound: epoch milliseconds, 10-digit epoch seconds, RFC3339 YYYY-MM-DDTHH:MM:SSZ, or YYYY-MM-DD UTC"
        )]
        until: Option<String>,
        #[arg(long, value_enum, help = "Limit turns and deliveries to this vendor")]
        vendor: Option<Runtime>,
        #[arg(long, value_enum, help = "Limit turns and deliveries to this tier")]
        tier: Option<Level>,
        #[arg(
            long,
            value_name = "PATH",
            help = "Rate card TOML (default <hanlin_home>/rates.toml; missing default is unpriced)"
        )]
        rates: Option<PathBuf>,
        #[arg(long, help = "Human-readable text (default)")]
        pretty: bool,
    },
    Wait {
        #[arg(long)]
        formation: String,
        #[arg(long, default_value_t = 0)]
        since: u64,
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        #[arg(
            long,
            help = "Wait for settlement or a state requiring coordinator attention"
        )]
        settled: bool,
    },
    Serve {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        cwd: PathBuf,
        #[arg(long)]
        template: String,
        #[arg(long, value_enum)]
        tier: Option<Level>,
        #[arg(long, default_value_t = 120)]
        idle: u64,
        #[arg(long, hide = true)]
        capture: bool,
    },
    #[command(
        about = "Delegate by template and tier. Existing seat constraints and eligible bindings carry over",
        after_long_help = crate::parse::TIERING
    )]
    Commission {
        #[arg(long)]
        formation: String,
        #[arg(long, help = hanlin::material::HELP)]
        goal: String,
        #[arg(
            long,
            required_unless_present = "assist",
            help = "Working directory. An assist inherits its parent binding cwd."
        )]
        cwd: Option<PathBuf>,
        #[arg(long)]
        template: String,
        #[arg(long, value_enum)]
        tier: Level,
        #[arg(
            long,
            value_enum,
            conflicts_with_all = ["pin", "assist"],
            help = "Only for a vendor requirement. Eligible fallback can relax it at the same tier"
        )]
        vendor: Option<Runtime>,
        #[arg(
            long,
            value_name = "vendor:model[@effort]",
            conflicts_with = "assist",
            help = "Require an exact candidate without fallback (for santi use santi:<provider>/<family>/<scenario>[@effort])"
        )]
        pin: Option<String>,
        #[arg(long, help = hanlin::material::HELP)]
        summary: String,
        #[arg(long, default_value = "author")]
        seat: String,
        #[command(flatten)]
        verification: crate::action::Verification,
        #[arg(
            long,
            help = "Require a distinct healthy model lineage (family) between author and paired verifier"
        )]
        distinct: bool,
        #[arg(long, help = crate::parse::repairs())]
        repairs: Option<usize>,
        #[arg(long, value_name = "short|medium", help = crate::parse::window())]
        window: Option<Window>,
        #[arg(long, default_value_t = 180)]
        idle: u64,
        #[arg(long, default_value = "auto")]
        caller: String,
        #[arg(long, num_args = 3, value_names = ["RUNTIME", "NAMESPACE", "SESSION"], action = ArgAction::Set, help = "Record the originating session")]
        origin: Vec<String>,
        #[arg(
            long = "no-origin",
            conflicts_with = "origin",
            help = "Skip automatic session origin recording"
        )]
        skip: bool,
        #[arg(
            long = "no-serve",
            help = "Skip automatic background hanlin serve launch"
        )]
        manual: bool,
        #[arg(
            long,
            help = "Open one light scout for investigation. Requires an active depth-1 heavy author binding, formation assist, --tier light, --caller none and --no-origin. The model receives read-only instructions and keeps its investigation tools."
        )]
        assist: bool,
        #[arg(
            long,
            requires = "assist",
            help = "Active depth-1 heavy author binding authorizing this scout"
        )]
        binding: Option<u64>,
        #[arg(
            long = "parent-obligation",
            requires = "assist",
            help = "Open Implement obligation on the parent binding's seat; required when several are open"
        )]
        obligation: Option<u64>,
    },
    Skill {
        #[command(subcommand)]
        action: Deed,
    },
}

pub fn version() -> &'static str {
    plumb::version!("HANLIN")
}
