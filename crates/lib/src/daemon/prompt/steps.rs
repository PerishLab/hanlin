use super::Envelope;

pub(super) fn decide(ctx: &Envelope<'_>, header: &str, texts: (&str, &str, &str)) -> String {
    let (cli, action, pause) = texts;
    format!(
        "{header}\n\n\
         Steps:\n\
         1. Read the triggering board post and unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
         2. Submit your answer when ready. This records the board reply and settles the obligation:\n\
            `{action}`\n\
         {pause}",
        ctx.formation, ctx.seat, ctx.formation,
    )
}

pub(super) fn verify(
    ctx: &Envelope<'_>,
    meta: (u64, &str, &str),
    texts: (&str, &str, &str),
) -> String {
    let (id, owner, header) = meta;
    let (cli, action, pause) = texts;
    format!(
        "{header}\n\n\
         Steps:\n\
         1. Optional unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
         2. Run mechanical verification first: check `git --no-optional-locks write-tree` matches the Author's reported tree OID and `Git snapshot`, `unstaged == 0`, `untracked == 0`, and claimed boundary paths; audit `git diff --cached` and run independent adversarial checks on affected units non-destructively without modifying tracked source files under review.\n\
         3. Do not run `plumb guard`, full-workspace `--release` builds, or redundant multi-generation cold bootstraps unless explicitly requested by the task.\n\
         4. Whenever reusing a built binary or artifact cited by the Author, verify the deterministic-artifact triad: exact `SHA-256`, `mtime >=` staged files, and at least one positive witness probe exercising the newly changed behavior in `git diff --cached`.\n\
         5. Anchor judgment strictly to the stated task, acceptance criteria, claimed boundary, and repository gates: reject (`--approved false --repair {owner}`) only for concrete defects, regressions, out-of-claim edits, or unmet requirements/gate failures.\n\
         6. Do not block approval on out-of-scope enhancements, speculative refactors, or optional follow-up ideas; record non-blocking suggestions in the ordinary evidence post without a mention while settling `--approved true`.\n\
         7. Before approval, refresh any common decision comparison with `{cli} obligation read --obligation {id}` and compare it with the artifact you inspected.\n\
         8. Publish a concise evidence post: `{cli} post --formation {} --author {} --binding {} --key ob-{id}-done --body \"<summary>\"`\n\
         9. When review is complete, settle the obligation before ending your turn:\n\
            `{action}`\n\
         (When approving as verifier, omit `--repair {owner}`.)\n\
         {pause}",
        ctx.formation, ctx.seat, ctx.formation, ctx.formation, ctx.seat, ctx.binding,
    )
}

pub(super) fn author(ctx: &Envelope<'_>, meta: (u64, &str), texts: (&str, &str, &str)) -> String {
    let (id, header) = meta;
    let (cli, action, pause) = texts;
    format!(
        "{header}\n\n\
         Steps:\n\
         1. Optional unread context: `{cli} inbox --formation {} --reader {} --ack` (or re-read any historical post `#<seq>` read-only via `{cli} read --formation {} --sequence <seq>`)\n\
         2. Complete the work directly in the workspace. Enforce two-round trial stop-loss and minimal-consumer discipline: if 2 consecutive attempts on the same compile/gate hypothesis fail to converge, or 2 consecutive rounds rotating across different compiler/gate rules still have no minimal compiling reproducer, stop tuning immediately, post the first error and two attempt diffs with `--mention coordinator` (calling `obligation block` when coordinator judgment is needed), and always prove a minimal consumer before running throughput benchmarks.\n\
         3. When the task asks to leave changes uncommitted in a Git worktree for coordinator landing/proof, stage all intended modifications and new files (`git add`) so `unstaged` and `untracked` are `0` before running final repository verification checks; run targeted affected-unit checks plus fast static checks (`ectropy`, `plumb doctor --locked` where applicable); leave them staged and uncommitted when settling the obligation; report the exact 40-char `git --no-optional-locks write-tree` OID in the evidence post; and do not run `plumb guard` unless the task explicitly asks for it (final `plumb guard` belongs to `@coordinator`).\n\
         4. Publish a concise evidence post: `{cli} post --formation {} --author {} --binding {} --key ob-{id}-done --body \"<summary>\"`\n\
         5. When work is complete, settle the obligation before ending your turn:\n\
            `{action}`\n\
         {pause}",
        ctx.formation, ctx.seat, ctx.formation, ctx.formation, ctx.seat, ctx.binding,
    )
}
