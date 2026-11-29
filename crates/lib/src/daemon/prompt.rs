use crate::model::{Duty, Obligation, Post};
use std::path::Path;

pub struct Context<'a> {
    pub exe: &'a Path,
    pub home: &'a Path,
    pub formation: &'a str,
    pub seat: &'a str,
    pub binding: u64,
}

pub struct Origin<'a> {
    pub seat: &'a str,
    pub cwd: Option<&'a Path>,
}

pub fn primer(exe: &Path, home: &Path, formation: &str, seat: &str) -> String {
    format!(
        "You occupy Hanlin seat `{seat}` in formation `{formation}`.\n\
         Never invoke vendor-native swarm or subagent tools.\n\
         Use local CLI `{}` with `--home {} --json` to read unread board posts (`inbox --formation {formation} --reader {seat} --ack`), re-read any historical post `#<seq>` read-only (`read --formation {formation} --sequence <seq>`), publish concise updates (`post`), and settle assigned obligations (`obligation submit` or `obligation judge`).",
        exe.display(),
        home.display(),
    )
}

pub fn brief(ctx: &Context<'_>, ob: &Obligation, origin: Option<Origin<'_>>) -> String {
    let cli = format!("{} --home {} --json", ctx.exe.display(), ctx.home.display());
    let target = ob.artifact.as_deref().unwrap_or("(none)");
    let owner = origin.as_ref().map_or("author", |o| o.seat);
    let cwdline = match (ob.duty, origin.and_then(|o| o.cwd)) {
        (Duty::Verify, Some(path)) => format!("\n- Target cwd: {}", path.display()),
        _ => String::new(),
    };
    let postline = match ob.post {
        Some(seq) => format!("\n- Triggering post: #{seq}"),
        None => String::new(),
    };
    let action = match ob.duty {
        Duty::Implement | Duty::Repair | Duty::Decide => format!(
            "{cli} obligation submit --obligation {} --binding {} --artifact \"<concise-result-or-path>\"",
            ob.id, ctx.binding
        ),
        Duty::Verify => format!(
            "{cli} obligation judge --obligation {} --binding {} --approved <true|false> --detail \"<findings>\" --repair {owner}",
            ob.id, ctx.binding
        ),
    };
    if ob.duty == Duty::Decide {
        return format!(
            "Hanlin Obligation #{} assigned to seat `{}` (binding `{}`):\n\
             - Duty: {:?}\n\
             - Target artifact: {target}{cwdline}{postline}\n\
             - Task: {}\n\n\
             Steps:\n\
             1. Read the triggering board post and unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
             2. Publish your answer on the board: `{cli} post --formation {} --author {} --binding {} --key ob-{}-reply --body \"<answer>\"`\n\
             3. REQUIRED before ending your turn — settle the obligation:\n\
                `{action}`",
            ob.id,
            ctx.seat,
            ctx.binding,
            ob.duty,
            ob.summary,
            ctx.formation,
            ctx.seat,
            ctx.formation,
            ctx.formation,
            ctx.seat,
            ctx.binding,
            ob.id,
        );
    }
    format!(
        "Hanlin Obligation #{} assigned to seat `{}` (binding `{}`):\n\
         - Duty: {:?}\n\
         - Target artifact: {target}{cwdline}{postline}\n\
         - Task: {}\n\n\
         Steps:\n\
         1. Optional unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
         2. Complete the work directly in the workspace.\n\
         3. Publish a concise evidence post: `{cli} post --formation {} --author {} --binding {} --key ob-{}-done --body \"<summary>\"`\n\
         4. REQUIRED before ending your turn — settle the obligation:\n\
            `{action}`\n\
         (When approving as verifier, omit `--repair {owner}`.)",
        ob.id,
        ctx.seat,
        ctx.binding,
        ob.duty,
        ob.summary,
        ctx.formation,
        ctx.seat,
        ctx.formation,
        ctx.formation,
        ctx.seat,
        ctx.binding,
        ob.id,
    )
}

pub fn reminder(ctx: &Context<'_>, ob: &Obligation) -> String {
    let cli = format!("{} --home {} --json", ctx.exe.display(), ctx.home.display());
    match ob.duty {
        Duty::Verify => format!(
            "Obligation #{} is still pending. Run `{cli} obligation judge --obligation {} --binding {} --approved <true|false> --detail \"...\"` now to settle your review.",
            ob.id, ob.id, ctx.binding
        ),
        _ => format!(
            "Obligation #{} is still pending. Run `{cli} obligation submit --obligation {} --binding {} --artifact \"...\"` now to record your deliverable.",
            ob.id, ob.id, ctx.binding
        ),
    }
}

pub fn nudge(ctx: &Context<'_>, post: &Post, obligation: Option<u64>) -> String {
    if !post.reply {
        return format!(
            "Live Hanlin board update (#{} from `{}`): {}",
            post.sequence, post.author, post.body
        );
    }
    let cli = format!("{} --home {} --json", ctx.exe.display(), ctx.home.display());
    let settle = match obligation {
        Some(oid) => format!(
            "\nREQUIRED before ending your turn — settle obligation #{oid}: `{cli} obligation submit --obligation {oid} --binding {} --artifact \"<concise-answer>\"`",
            ctx.binding
        ),
        None => String::new(),
    };
    format!(
        "Live Hanlin board question (#{} from `{}` requiring a reply): {}\n\
         Before ending your turn, publish your answer on the board: `{cli} post --formation {} --author {} --binding {} --key reply-{}-{} --body \"<answer>\"`{settle}",
        post.sequence,
        post.author,
        post.body,
        ctx.formation,
        ctx.seat,
        ctx.binding,
        post.sequence,
        ctx.seat
    )
}
