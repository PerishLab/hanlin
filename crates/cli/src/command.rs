use crate::parse::{Access, Kind, Level, Runtime, Signal};
use clap::{ArgAction, Parser, Subcommand};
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
    Post {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        author: String,
        #[arg(long)]
        binding: Option<u64>,
        #[arg(long)]
        key: String,
        #[arg(long)]
        body: String,
        #[arg(long)]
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
    Wait {
        #[arg(long)]
        formation: String,
        #[arg(long, default_value_t = 0)]
        since: u64,
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        #[arg(long)]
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
    },
    Commission {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        goal: String,
        #[arg(long)]
        cwd: PathBuf,
        #[arg(long)]
        template: String,
        #[arg(long, value_enum)]
        tier: Option<Level>,
        #[arg(long)]
        summary: String,
        #[arg(long, default_value = "author")]
        seat: String,
        #[arg(long)]
        verify: bool,
        #[arg(long)]
        distinct: bool,
        #[arg(long, default_value_t = 180)]
        idle: u64,
        #[arg(long, default_value = "auto")]
        caller: String,
        #[arg(long, num_args = 3, value_names = ["RUNTIME", "NAMESPACE", "SESSION"], action = ArgAction::Set, help = "Record the originating session")]
        origin: Vec<String>,
        #[arg(
            long = "no-origin",
            conflicts_with = "origin",
            help = "Skip automatic Codex origin recording"
        )]
        skip: bool,
    },
}

#[derive(Subcommand)]
pub enum Preset {
    Set {
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "")]
        summary: String,
        #[arg(long, value_enum)]
        tier: Option<Level>,
        #[arg(long)]
        supply: Vec<String>,
        #[arg(long)]
        charter: Option<String>,
        #[arg(long, value_enum)]
        policy: Option<Access>,
    },
    Remove {
        #[arg(long)]
        name: String,
    },
    Health {
        #[arg(long)]
        name: String,
        #[arg(long)]
        vendor: Runtime,
        #[arg(long, action = ArgAction::Set)]
        healthy: bool,
    },
    List,
}

#[derive(Subcommand)]
pub enum Team {
    Create {
        #[arg(long)]
        id: String,
        #[arg(long)]
        goal: String,
        #[arg(long, required = true)]
        seat: Vec<String>,
        #[arg(long)]
        caller: Option<String>,
    },
    Close {
        #[arg(long)]
        id: String,
    },
    List {
        #[arg(long, num_args = 3, value_names = ["RUNTIME", "NAMESPACE", "SESSION"], action = ArgAction::Set, help = "Filter by exact origin, including closed formations")]
        origin: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum Roster {
    Bind {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        seat: String,
        #[arg(long)]
        worker: String,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        template: String,
        #[arg(long, value_enum)]
        tier: Option<Level>,
        #[arg(long)]
        pin: Option<String>,
        #[arg(long, default_value = "default")]
        entry: String,
        #[arg(long)]
        confirmed: Option<String>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        distinct: bool,
    },
    Release {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        seat: String,
        #[arg(long)]
        binding: u64,
    },
    Stale {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        seat: String,
        #[arg(long)]
        binding: u64,
    },
    Revoke {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        seat: String,
    },
}

#[derive(Subcommand)]
pub enum Work {
    Assign {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        seat: String,
        #[arg(long)]
        duty: Kind,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        post: Option<u64>,
        #[arg(long)]
        artifact: Option<String>,
        #[arg(long)]
        against: Option<u64>,
    },
    Submit {
        #[arg(long)]
        obligation: u64,
        #[arg(long)]
        binding: u64,
        #[arg(long)]
        artifact: String,
        #[arg(long)]
        post: Option<u64>,
    },
    Judge {
        #[arg(long)]
        obligation: u64,
        #[arg(long)]
        binding: Option<u64>,
        #[arg(long, action = ArgAction::Set)]
        approved: bool,
        #[arg(long)]
        detail: String,
        #[arg(long)]
        repair: Option<String>,
    },
}

pub fn version() -> &'static str {
    plumb::version!("HANLIN")
}
