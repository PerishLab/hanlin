use crate::parse::{Access, Kind, Level, Runtime};
use clap::{ArgAction, Args, Subcommand};
use hanlin::model::{Classification, Window};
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
    #[command(about = "Manage the deployment default template for close reviews")]
    Observer {
        #[command(subcommand)]
        action: Deployment,
    },
}

#[derive(Subcommand)]
pub enum Deployment {
    Show,
    Set {
        #[arg(long, help = "Template name (its standard pool is resolved at close)")]
        name: String,
    },
    Clear,
}

#[derive(Args)]
pub struct Observer {
    #[arg(long = "no-observer", help = "Disable the final close review")]
    pub disabled: bool,
    #[arg(long = "observer-after", value_name = "SECS", value_parser = clap::value_parser!(u64).range(1..),
        help = format!("Review on close when settled business exceeds SECS (default {})", hanlin::model::THRESHOLD))]
    pub after: Option<u64>,
    #[arg(
        long = "observer-template",
        value_name = "NAME",
        conflicts_with = "disabled",
        help = "Set the close-review template for this formation at creation"
    )]
    pub selection: Option<String>,
}

impl Observer {
    pub fn settings(&self, origin: Option<hanlin::model::Origin>) -> hanlin::engine::Settings<'_> {
        hanlin::engine::Settings {
            origin,
            disabled: self.disabled,
            after: self.after,
            template: self.selection.as_deref(),
        }
    }
}

#[derive(Args)]
pub struct Verification {
    #[arg(long, conflicts_with_all = ["disable", "inherit"], help = "Enable automatic verification for this author seat")]
    pub verify: bool,
    #[arg(
        long = "no-verify",
        conflicts_with = "inherit",
        help = "Disable automatic verification for this author seat"
    )]
    pub disable: bool,
    #[arg(
        long = "inherit-verify",
        help = "Clear the author seat override and inherit the formation default"
    )]
    pub inherit: bool,
    #[arg(
        long = "verifier-template",
        requires = "verify",
        help = "Override the verifier template. Omission preserves the current override."
    )]
    pub preset: Option<String>,
    #[arg(
        long = "verifier-tier",
        requires = "verify",
        value_enum,
        help = "Override the verifier tier. Omission preserves the current override."
    )]
    pub level: Option<Level>,
}

impl Verification {
    pub fn change(self) -> Option<hanlin::engine::Override> {
        use hanlin::engine::Override;
        use hanlin::model::Settings;

        if self.verify {
            Some(Override::Enable(Settings {
                template: self.preset,
                tier: self.level.map(crate::parse::level),
            }))
        } else if self.disable {
            Some(Override::Disable)
        } else if self.inherit {
            Some(Override::Inherit)
        } else {
            None
        }
    }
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
        #[arg(
            long = "verify-default",
            help = "Enable automatic verification by default for future obligations"
        )]
        default: bool,
    },
    #[command(about = "Set the default automatic verification policy for future obligations")]
    Verify {
        #[arg(long)]
        id: String,
        #[arg(long, required_unless_present = "disable", conflicts_with = "disable")]
        enable: bool,
        #[arg(long)]
        disable: bool,
    },
    #[command(
        about = "Close a settled formation, allowing up to 30 seconds for its final review",
        long_about = "Close a settled formation, allowing up to 30 seconds for its final review. The receipt records the turn outcome and report forwarding separately. An in-scope report received before the deadline is forwarded even if the turn ends abnormally."
    )]
    Close {
        #[arg(long)]
        id: String,
    },
    #[command(
        name = "review-evidence",
        about = "Read the formation's business history for a close review",
        long_about = "Read the formation's business history for a close review of evidence-backed actions and measured changes. The active observer's first successful generation is recorded. Ordinary queries are read-only."
    )]
    Evidence {
        #[arg(long)]
        id: String,
    },
    #[command(
        name = "review-report",
        about = "Report evidenced metric changes before the active close review's deadline",
        long_about = "Submit one report of evidenced actions and measured changes, including baseline, scope, units and evidence IDs. Keep missing measurements unknown and finish silently when no evidenced change warrants reporting. The direct dispatcher evaluates performance. Resubmitting the same report preserves its original receipt. The close command waits for the turn or the original deadline before forwarding."
    )]
    Findings {
        #[arg(long)]
        id: String,
        #[arg(long)]
        binding: u64,
        #[arg(long, help = hanlin::material::HELP)]
        body: String,
    },
    List {
        #[arg(long, num_args = 3, value_names = ["RUNTIME", "NAMESPACE", "SESSION"], action = ArgAction::Set, help = "Filter by exact origin, including closed formations")]
        origin: Vec<String>,
    },
    #[command(about = "Enable the read-only scout experiment, or adopt one scout")]
    Assist {
        #[arg(long)]
        id: String,
        #[arg(long, action = ArgAction::SetTrue)]
        enable: bool,
        #[arg(long, action = ArgAction::SetTrue)]
        disable: bool,
        #[arg(long = "takeover")]
        adopt: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum Materials {
    #[command(
        about = "Show or manage the formation's common decision",
        after_long_help = "Compare both generation and fixed reference. Editing the selected material can change only its revision. In-flight notices depend on the adaptor. Check decision show before writing, submitting or approving."
    )]
    Decision {
        #[command(subcommand)]
        action: Decisions,
    },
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

#[derive(Subcommand)]
pub enum Decisions {
    #[command(about = "Show the decision generation and current fixed material reference")]
    Show {
        #[arg(long)]
        formation: String,
    },
    #[command(about = "Designate the current revision of a material (coordinator only)")]
    Set {
        #[arg(long)]
        formation: String,
        #[arg(
            long,
            value_name = "NAME@REV",
            help = "Current fixed material reference"
        )]
        reference: String,
        #[arg(long, help = "Decision generation returned by show")]
        base: u64,
    },
    #[command(about = "Clear the designation (coordinator only)")]
    Clear {
        #[arg(long)]
        formation: String,
        #[arg(long, help = "Decision generation returned by show")]
        base: u64,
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
    #[command(about = "Show or change the author seat verification policy for future obligations")]
    Verify {
        #[arg(long)]
        formation: String,
        #[arg(long)]
        seat: String,
        #[command(flatten)]
        verification: Verification,
    },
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
    #[command(
        about = "Read one obligation, including historical submission and judgment",
        after_long_help = "For pending Verify work, decision_context compares the submission and review dispatch with the current decision when available. After approval, read decision_basis.approval for the historical comparison."
    )]
    Read {
        #[arg(long)]
        obligation: u64,
    },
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
        #[arg(
            long,
            requires = "reason",
            conflicts_with = "against",
            help = "Continue the latest settled delivery in this formation as a new Implement"
        )]
        continues: Option<u64>,
        #[arg(
            long,
            requires = "continues",
            help = "Why this delivery is being continued"
        )]
        reason: Option<String>,
    },
    #[command(
        about = "Preview or confirm a durable supply change on the same pending obligation",
        after_long_help = "Inspect the preview and reconcile prior work before confirming. The seat keeps the exact reported candidate across serve restarts. Use status to read the applied receipt. If serve is stopped, resume it with the existing configuration."
    )]
    Reassign(Handoff),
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
    #[command(
        about = "Submit an artifact and declare the fixed revisions used",
        after_long_help = "Repeat --basis NAME@REV for each revision used. Omission leaves adoption unknown. The submission captures the current decision independently of your declaration."
    )]
    Submit {
        #[arg(long)]
        obligation: u64,
        #[arg(long)]
        binding: u64,
        #[arg(long, help = hanlin::material::HELP)]
        artifact: String,
        #[arg(long)]
        post: Option<u64>,
        #[arg(
            long,
            value_name = "NAME@REV",
            help = "Declare a fixed material revision used for this author delivery (repeatable)"
        )]
        basis: Vec<String>,
    },
    #[command(
        about = "Close a failed review or an answered duplicate reminder after checking substitute evidence"
    )]
    Relieve {
        #[arg(long)]
        obligation: u64,
        #[arg(long)]
        substitute: u64,
        #[arg(long, help = hanlin::material::HELP)]
        reason: String,
        #[arg(long)]
        key: String,
    },
    #[command(
        about = "Judge a delivery or record a dispatcher's evidence-backed evaluation",
        after_long_help = "Read the Verify obligation before judging. Approval records the decision comparison at that instant when available. A change alone does not invalidate the delivery."
    )]
    Judge(Judgment),
    #[command(about = "Read evaluation samples, evidence and independent counts")]
    Evaluations {
        #[arg(long)]
        formation: Option<String>,
        #[arg(long, help = "Restrict to an original obligation and its linked work")]
        original: Option<u64>,
        #[arg(long, help = "Inclusive lower bound on original obligation creation")]
        since: Option<String>,
        #[arg(long, help = "Inclusive upper bound on original obligation creation")]
        until: Option<String>,
    },
}

#[derive(Args)]
pub struct Handoff {
    #[arg(long)]
    pub obligation: u64,
    #[arg(
        long,
        help = "Expected current binding, or latest binding of a vacant seat"
    )]
    pub binding: u64,
    #[arg(
        long,
        value_enum,
        required_unless_present = "pin",
        conflicts_with = "pin"
    )]
    pub vendor: Option<Runtime>,
    #[arg(
        long,
        value_name = "vendor:model[@effort]",
        required_unless_present = "vendor"
    )]
    pub pin: Option<String>,
    #[arg(
        long,
        required_unless_present = "confirm",
        conflicts_with = "confirm",
        help = "Read the exact candidate and confirmation without changing the ledger"
    )]
    pub preview: bool,
    #[arg(
        long,
        value_name = "TOKEN",
        required_unless_present = "preview",
        help = "Confirm the matching preview as coordinator"
    )]
    pub confirm: Option<String>,
}

#[derive(Args)]
pub struct Judgment {
    #[arg(long)]
    pub obligation: u64,
    #[arg(long, help = "Current binding of the acting seat")]
    pub binding: Option<u64>,
    #[arg(
        long,
        required_unless_present = "classification",
        conflicts_with = "classification"
    )]
    pub approved: Option<bool>,
    #[arg(
        long,
        help = "Verdict reason or specific conduct/impact. Pin evaluation materials to NAME@REV"
    )]
    pub detail: String,
    #[arg(long, requires = "approved")]
    pub repair: Option<String>,
    #[arg(long, value_parser = classify, value_name = "defect|praise|runtime-failure|exploration|unattributed",
        requires_all = ["subject", "key", "proof"],
        help = "Record an evaluation or optional explicit praise without changing delivery state")]
    pub classification: Option<Classification>,
    #[arg(
        long = "defect-type",
        requires = "classification",
        help = "Required for defect. Stable type identifier such as missed-check (lowercase letters, digits and hyphens, up to 64 bytes)"
    )]
    pub defect: Option<String>,
    #[arg(
        long,
        requires = "classification",
        help = "Historical or current binding evaluated"
    )]
    pub subject: Option<u64>,
    #[arg(
        long,
        requires = "classification",
        help = "Stable event key scoped to obligation and subject"
    )]
    pub key: Option<String>,
    #[arg(
        long,
        requires = "classification",
        value_name = "submission|judgment|OBSERVATION_ID",
        help = "Reuse a receipt for this exact obligation and subject"
    )]
    pub proof: Option<String>,
    #[arg(
        long,
        requires = "classification",
        help = "Current event ID to correct using the same key"
    )]
    pub supersedes: Option<u64>,
}

fn classify(value: &str) -> Result<Classification, String> {
    match value {
        "defect" => Ok(Classification::Defect),
        "praise" => Ok(Classification::Praise),
        "runtime-failure" => Ok(Classification::Runtime),
        "exploration" => Ok(Classification::Exploration),
        "unattributed" => Ok(Classification::Unattributed),
        _ => {
            Err("expected defect, praise, runtime-failure, exploration or unattributed".to_owned())
        }
    }
}

#[derive(Subcommand)]
pub enum Mount {
    Read,
}
