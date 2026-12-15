mod decision;

pub(super) use decision::Brief;

use super::git;
use crate::model::{Decision, Duty, Obligation, Post};
use crate::template::GUIDANCE;
use std::path::Path;

pub(super) const SCOUT: &str = "Your duty is read-only investigation for the parent Hanlin seat. Use existing tools to locate and read evidence in the assigned scope, including source, history and materials. Look for counterevidence. Do not edit business files, run operations with side effects, publish externally, use vendor swarms or subagents, or delegate. Report supporting evidence, findings and gaps to the parent through your own Hanlin obligation.";

pub struct Envelope<'a> {
    pub exe: &'a Path,
    pub home: &'a Path,
    pub formation: &'a str,
    pub seat: &'a str,
    pub binding: u64,
}

impl Envelope<'_> {
    fn cli(&self) -> String {
        format!(
            "{} --home {} --json",
            self.exe.display(),
            self.home.display()
        )
    }

    pub(super) fn decision(&self) -> String {
        format!(
            "`{} --home {} --json material decision show --formation {}`",
            self.exe.display(),
            self.home.display(),
            self.formation
        )
    }

    pub(super) fn sequence(&self) -> String {
        format!(
            "\nBoard sequence gives publication order. Check later posts with `{} --home {} --json inbox --formation {} --reader {}` and the current common decision with {}. Apply each update within its stated scope.",
            self.exe.display(),
            self.home.display(),
            self.formation,
            self.seat,
            self.decision()
        )
    }

    pub(super) fn notice(&self, previous: &Decision, current: &Decision) -> String {
        let mut text = format!(
            "Hanlin common decision changed (designation generation {} to {}).\n- Previous common decision:",
            previous.generation, current.generation
        );
        decision::reference(&mut text, previous.reference.as_deref());
        text.push_str("- Common decision when this notice was prepared:");
        decision::reference(&mut text, current.reference.as_deref());
        text.push_str(&format!(
            "Delivery timing depends on the adaptor. Check {} before writing, submitting or approving, and read fixed material references relevant to the obligation.",
            self.decision()
        ));
        text
    }

    pub(super) fn inquiry(&self, ob: &Obligation) -> String {
        let cli = format!(
            "{} --home {} --json",
            self.exe.display(),
            self.home.display()
        );
        format!(
            "{SCOUT}\n\nScout investigation #{} for seat `{}` (binding `{}`):\n- Task: {}\n\nRead referenced board posts via `{cli} read --formation {} --sequence <REF>` and materials via `{cli} material read --formation {} --reference <NAME[@REV]>`.\n\nReturn a concise UTF-8 result (at most 1024 bytes) to the parent using `{cli} obligation submit --obligation {} --binding {} --artifact \"<evidence-findings-and-gaps>\"`.",
            ob.id,
            self.seat,
            self.binding,
            ob.summary,
            self.formation,
            self.formation,
            ob.id,
            self.binding
        )
    }

    pub(super) fn remind(&self, ob: &Obligation) -> String {
        let cli = self.cli();
        let submit = format!(
            "{cli} obligation submit --obligation {} --binding {} --artifact \"<concise-result-or-path>\"",
            ob.id, self.binding
        );
        format!(
            "{SCOUT}\n\nScout investigation #{} for seat `{}` (binding `{}`) is still pending (--formation {}).\n\
             - Task: {}\n\
             Plain text replies and board posts (`post`) do not settle this obligation. Run this command now before ending this turn:\n\
             - Submit: `{submit}`",
            ob.id, self.seat, self.binding, self.formation, ob.summary
        )
    }
}

pub struct Origin<'a> {
    pub seat: &'a str,
    pub cwd: Option<&'a Path>,
}

pub fn primer(paths: (&Path, &Path), formation: &str, seat: &str, charter: Option<&str>) -> String {
    let (exe, home) = paths;
    let mut text = format!(
        "You occupy Hanlin seat `{seat}` in formation `{formation}`.\n\
         Never invoke vendor-native swarm or subagent tools. Route further delegation through @coordinator.\n\
         When formation assist is enabled, an active depth-1 heavy author may open at most two unsettled read-only light scouts with `commission --assist --binding <id> --tier light --caller none --no-origin`. Use `--template scout --summary <investigation>` and select `--parent-obligation <id>` if several Implement obligations are open. The scout inherits the parent binding working directory and returns evidence to the parent board. Scout read-only behavior relies on adherence to the investigation instructions.\n\
         Use local CLI `{}` with `--home {} --json` to read unread board posts (`inbox --formation {formation} --reader {seat} --ack`), re-read any historical post `#<seq>` read-only (`read --formation {formation} --sequence <seq>`), publish concise updates (`post`), and settle assigned obligations (`obligation submit` or `obligation judge`).\n\
         Read `[[material:NAME]]` or `[[material:NAME@REV]]` with `material read --formation {formation} --reference NAME[@REV]`. Use `material --help` to publish long text and cite it in short updates.\n\
         {GUIDANCE}",
        exe.display(),
        home.display(),
    );
    if let Some(charter) = charter.filter(|value| !value.trim().is_empty()) {
        text.push_str(&format!("\n\nStanding seat charter:\n{charter}"));
    }
    text
}

pub fn brief(ctx: &Envelope<'_>, ob: &Obligation, origin: Option<Origin<'_>>) -> String {
    let cli = format!("{} --home {} --json", ctx.exe.display(), ctx.home.display());
    let target = ob.artifact.as_deref().unwrap_or("(none)");
    let owner = origin.as_ref().map_or("author", |o| o.seat);
    let cwd = origin.and_then(|o| o.cwd);
    let cwdline = match (ob.duty, cwd) {
        (Duty::Verify, Some(path)) => format!("\n- Target cwd: {}", path.display()),
        _ => String::new(),
    };
    let snap = if ob.duty == Duty::Verify {
        cwd.and_then(git::snapshot)
    } else {
        None
    };
    let gitline = match snap {
        Some(item) => format!("\n- Git snapshot: {}", item.summary()),
        None => String::new(),
    };
    let reference = match ob.post {
        Some(seq) => format!("\n- Triggering post: #{seq}"),
        None => String::new(),
    };
    let header = format!(
        "Hanlin Obligation #{} assigned to seat `{}` (binding `{}`):\n\
         - Duty: {:?}\n\
         - Target artifact: {target}{cwdline}{gitline}{reference}\n\
         - Task: {}",
        ob.id, ctx.seat, ctx.binding, ob.duty, ob.summary,
    );
    let header = match &ob.continuation {
        Some(link) => format!(
            "{header}\n\n- Continues delivery #{}\n- Reason: {}",
            link.predecessor, link.reason
        ),
        None => header,
    };
    let action = match ob.duty {
        Duty::Implement | Duty::Repair => format!(
            "{cli} obligation submit --obligation {} --binding {} --artifact \"<concise-result-or-path>\"",
            ob.id, ctx.binding
        ),
        Duty::Decide => answer(&cli, ob.id, ctx.binding),
        Duty::Verify => format!(
            "{cli} obligation judge --obligation {} --binding {} --approved <true|false> --detail \"<findings>\" --repair {owner}",
            ob.id, ctx.binding
        ),
    };
    let pause = pause(&cli, ob.id, ctx.binding);
    match ob.duty {
        Duty::Decide => format!(
            "{header}\n\n\
             Steps:\n\
             1. Read the triggering board post and unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
             2. Submit your answer when ready. This records the board reply and settles the obligation:\n\
                `{action}`\n\
             {pause}",
            ctx.formation, ctx.seat, ctx.formation,
        ),
        Duty::Verify => format!(
            "{header}\n\n\
             Steps:\n\
             1. Optional unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
             2. Inspect the workspace and run verification checks non-destructively without modifying tracked source files under review.\n\
             3. Anchor judgment strictly to the stated task, acceptance criteria, claimed boundary, and repository gates: reject (`--approved false --repair {owner}`) only for concrete defects, regressions, out-of-claim edits, or unmet requirements/gate failures.\n\
             4. Do not block approval on out-of-scope enhancements, speculative refactors, or optional follow-up ideas; record non-blocking suggestions for `@coordinator` in the board post while settling `--approved true`.\n\
             5. Before approval, refresh any common decision comparison with `{cli} obligation read --obligation {}` and compare it with the artifact you inspected.\n\
             6. Publish a concise evidence post: `{cli} post --formation {} --author {} --binding {} --key ob-{}-done --body \"<summary>\"`\n\
             7. When review is complete, settle the obligation before ending your turn:\n\
                `{action}`\n\
             (When approving as verifier, omit `--repair {owner}`.)\n\
             {pause}",
            ctx.formation,
            ctx.seat,
            ctx.formation,
            ob.id,
            ctx.formation,
            ctx.seat,
            ctx.binding,
            ob.id,
        ),
        Duty::Implement | Duty::Repair => format!(
            "{header}\n\n\
             Steps:\n\
             1. Optional unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
             2. Complete the work directly in the workspace.\n\
             3. When the task asks to leave changes uncommitted in a Git worktree for coordinator landing/proof, stage all intended modifications and new files (`git add`) before running final repository verification checks, and leave them staged and uncommitted when settling the obligation.\n\
             4. Publish a concise evidence post: `{cli} post --formation {} --author {} --binding {} --key ob-{}-done --body \"<summary>\"`\n\
             5. When work is complete, settle the obligation before ending your turn:\n\
                `{action}`\n\
             {pause}",
            ctx.formation, ctx.seat, ctx.formation, ctx.formation, ctx.seat, ctx.binding, ob.id,
        ),
    }
}

pub fn reminder(ctx: &Envelope<'_>, ob: &Obligation, asked: bool, owner: Option<&str>) -> String {
    let cli = ctx.cli();
    if ob.duty == Duty::Verify {
        return verify(&cli, (ob.id, ctx.binding), asked, owner.unwrap_or("author"));
    }
    let submit = format!(
        "{cli} obligation submit --obligation {} --binding {} --artifact \"<concise-result-or-path>\"",
        ob.id, ctx.binding
    );
    let block = format!(
        "{cli} obligation block --obligation {} --binding {} --reason \"<summary>\"",
        ob.id, ctx.binding
    );
    let head = if asked {
        format!(
            "Obligation #{} is still pending after your @coordinator post. {} If your work is complete, settle it before ending this turn. Plain text replies and board posts (`post`) do not settle this obligation.",
            ob.id,
            pause(&cli, ob.id, ctx.binding)
        )
    } else {
        format!(
            "Obligation #{} is still pending. Plain text replies and board posts (`post`) do not settle this obligation.",
            ob.id
        )
    };
    format!(
        "{head} Run one of these commands now before ending this turn:\n\
         - Submit: `{submit}`\n\
         - Block (after posting to @coordinator when waiting for a coordinator decision): `{block}`"
    )
}

fn verify(cli: &str, ids: (u64, u64), asked: bool, owner: &str) -> String {
    let (id, binding) = ids;
    let approve = format!(
        "{cli} obligation judge --obligation {id} --binding {binding} --approved true --detail \"<summary>\""
    );
    let reject = format!(
        "{cli} obligation judge --obligation {id} --binding {binding} --approved false --detail \"<findings>\" --repair {owner}"
    );
    let block = format!(
        "{cli} obligation block --obligation {id} --binding {binding} --reason \"<summary>\""
    );
    let head = if asked {
        format!(
            "Obligation #{id} is still pending after your @coordinator post. {} If your work is complete, settle it before ending this turn. Plain text replies and board posts (`post`) do not settle this obligation.",
            pause(cli, id, binding)
        )
    } else {
        format!(
            "Obligation #{id} is still pending. Plain text replies and board posts (`post`) do not settle this obligation."
        )
    };
    format!(
        "{head} If you already completed verification checks in the previous turn, do not rerun full checks; run one of these commands now before ending this turn:\n\
         - Approve: `{approve}`\n\
         - Reject: `{reject}`\n\
         - Block (after posting to @coordinator when waiting for a coordinator decision): `{block}`"
    )
}

fn pause(cli: &str, id: u64, binding: u64) -> String {
    format!(
        "If you need to wait for a coordinator decision, make sure you have posted to @coordinator and run `{cli} obligation block --obligation {id} --binding {binding} --reason \"<summary>\"` now to keep this session available."
    )
}

pub fn nudge(ctx: &Envelope<'_>, post: &Post, obligation: Option<u64>) -> String {
    let check = ctx.sequence();
    if !post.reply {
        return format!(
            "Hanlin board update (#{} from `{}`): {}{check}",
            post.sequence, post.author, post.body
        );
    }
    let cli = format!("{} --home {} --json", ctx.exe.display(), ctx.home.display());
    let settle = obligation.map_or_else(String::new, |oid| {
        let action = answer(&cli, oid, ctx.binding);
        format!("\nSubmit your answer before ending your turn. This records the board reply and settles obligation #{oid}: `{action}`")
    });
    format!(
        "Hanlin board question (#{} from `{}` requiring a reply): {}{check}{settle}",
        post.sequence, post.author, post.body
    )
}

fn answer(cli: &str, id: u64, binding: u64) -> String {
    format!(
        "{cli} obligation submit --obligation {id} --binding {binding} --artifact \"<concise-answer>\""
    )
}

#[cfg(test)]
mod tests;
