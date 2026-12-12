use crate::parse::{Access, Kind, Level, Runtime};
use clap::{ArgAction, Args, Subcommand};
use hanlin::model::Window;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum Preset {
    Set {
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "")]
        summary: String,
        #[arg(long, value_enum)]
        tier: Option<Level>,
        #[arg(
            long,
            value_name = "vendor:model[@effort]",
            help = "Candidate supply entry (for santi use santi:<provider>/<family>/<scenario>[@effort])"
        )]
        supply: Vec<String>,
        #[arg(long)]
        charter: Option<String>,
        #[arg(long, value_enum)]
        policy: Option<Access>,
        #[arg(
            long = "env",
            value_name = "KEY=VALUE",
            help = "Non-secret environment variable passed to worker processes (do not store credentials; secrets belong in Runseal or vendor login state, toolchains in Plumb/Workshop)"
        )]
        env: Vec<String>,
        #[arg(
            long = "clear-env",
            help = "Clear existing template environment variables before applying --env"
        )]
        clear: bool,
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

#[derive(Args)]
pub struct Observer {
    #[arg(long = "no-observer", help = "Disable the resident observer")]
    pub disabled: bool,
    #[arg(long = "observer-after", value_name = "SECS", value_parser = clap::value_parser!(u64).range(1..),
        help = "Unsettled seconds before waking the observer (default 720)")]
    pub after: Option<u64>,
}

#[derive(Subcommand)]
pub enum Team {
    Create {
        #[arg(long)]
        id: String,
        #[arg(long, help = hanlin::material::HELP)]
        goal: String,
        #[arg(long, required = true)]
        seat: Vec<String>,
        #[arg(long)]
        caller: Option<String>,
        #[arg(long, help = crate::parse::repairs())]
        repairs: Option<usize>,
        #[command(flatten)]
        observer: Observer,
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
pub enum Materials {
    #[command(about = "Create revision 1 of a formation material")]
    Create(Edit),
    #[command(about = "Append a revision if the supplied base is still current")]
    Update {
        #[command(flatten)]
        edit: Edit,
        #[arg(long, help = "Current revision used as the base for this edit")]
        base: u64,
    },
    #[command(about = "List current material names and revision metadata")]
    List {
        #[arg(long)]
        formation: String,
    },
    #[command(about = "Read the latest revision by name, or a fixed revision by NAME@REV")]
    Read {
        #[arg(long)]
        formation: String,
        #[arg(long, value_name = "NAME[@REV]")]
        reference: String,
    },
}

#[derive(Args)]
pub struct Edit {
    #[arg(long)]
    pub formation: String,
    #[arg(long, help = "Seat name, or coordinator for an unbound write")]
    pub author: String,
    #[arg(long, help = "Current binding for a seat write")]
    pub binding: Option<u64>,
    #[arg(long, help = "Material name using letters, numbers, '.', '_' or '-'")]
    pub name: String,
    #[arg(long, help = "Material text. Read UTF-8 text from stdin if omitted")]
    pub body: Option<String>,
}

#[derive(Subcommand)]
pub enum Roster {
    #[command(after_long_help = crate::parse::TIERING)]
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
        tier: Level,
        #[arg(
            long,
            value_enum,
            conflicts_with = "pin",
            help = "Restrict the binding to this vendor"
        )]
        vendor: Option<Runtime>,
        #[arg(
            long,
            value_name = "vendor:model[@effort]",
            help = "Pin the binding to an exact candidate (for santi use santi:<provider>/<family>/<scenario>[@effort])"
        )]
        pin: Option<String>,
        #[arg(long, default_value = "default")]
        entry: String,
        #[arg(long)]
        confirmed: Option<String>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long, help = "Override the seat's working directory")]
        cwd: Option<PathBuf>,
        #[arg(
            long,
            help = "Require a distinct healthy model lineage (family) between author and paired verifier"
        )]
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
        #[arg(long, value_name = "short|medium", help = crate::parse::window())]
        window: Option<Window>,
        #[arg(long, help = hanlin::material::HELP)]
        summary: String,
        #[arg(long)]
        post: Option<u64>,
        #[arg(long, help = hanlin::material::HELP)]
        artifact: Option<String>,
        #[arg(long)]
        against: Option<u64>,
    },
    #[command(
        about = "Pause a pending obligation while awaiting a board reply, keeping the worker session hot"
    )]
    Block {
        #[arg(long)]
        obligation: u64,
        #[arg(long)]
        binding: u64,
        #[arg(long, help = hanlin::material::HELP)]
        reason: String,
        #[arg(long)]
        post: Option<u64>,
    },
    Submit {
        #[arg(long)]
        obligation: u64,
        #[arg(long)]
        binding: u64,
        #[arg(long, help = hanlin::material::HELP)]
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
        #[arg(long, help = hanlin::material::HELP)]
        detail: String,
        #[arg(long)]
        repair: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum Mount {
    Read,
}
