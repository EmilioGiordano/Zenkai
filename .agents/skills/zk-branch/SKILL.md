---
name: zk-branch
description: Run a Zenkai task branch end to end from a TASK file in a worktree: implement, checks, parallel reviews, fixes, and a REPORT file.
---

# zk-branch

Run one Zenkai task branch end to end. Invoke as `/zk-branch <TASK file path>`.
The TASK file lives in a git worktree, usually not the current directory.

Read `AGENTS.md` and `MAINTAINERS.md` first; it is the rulebook. The `.claude/agents/` briefs below are
the source of truth for each role: reference them in child prompts, never paste
their content and never let a child inherit another agent's reasoning.

Hard rules for the whole run:

- Agents never push; the lead pushes and opens PRs through `scripts/pr`. Never merge, rebase,
  `reset --hard`, `git clean`, `branch -D`, or delete branches.
- Never open or drive the GUI, never send input to the desktop.
- Never commit `TASK-*.md` or `REPORT-*.md` files, nor anything outside the task.
- Muse has no shell, so this run never compiles: no `cargo` and no `scripts/dev/check.sh`.
  Never create or change the worktree's `.cargo/config.toml` and never override
  `CARGO_TARGET_DIR`.
- One branch and one PR per concrete task; never mix tasks.

## 1. Implement

Spawn one implementer subagent (fresh context) with the TASK path, the worktree
path, and `AGENTS.md`. It implements the TASK in that worktree, committing one
logical change per commit with English imperative subjects and no attribution.

Pick its brief by area and tell it to read and follow that file: UI work under
`crates/grid` or `crates/app` gets `.claude/agents/frontend-implementer.md`,
engine work under `crates/engine` or `vendor/` gets
`.claude/agents/engine-implementer.md`, everything else gets
`.claude/agents/implementer.md`. Tell it that the brief's Checks section is the lead's job
in this run.

## 2. Checks

The implementer self-reviews every changed signature, call site, import and `match`, and
may run `rustfmt --check` on the touched files. Then hand back to the lead with the
worktree path: the lead runs `scripts/dev/check.sh quick --worktree <worktree>` before any
review. A red goes back to the implementer from step 1 as a fix, and the lead runs the
check again; the review starts only on green. The REPORT lists the check result lines. A
CI red caused by the diff blocks the merge; an unrelated red is noted on the PR in one line
naming the branch that fixes it, never fixed in this PR.

Tiny tasks (a one-line fix) skip the reviewers entirely; say so in the REPORT
and continue at step 6.

## 3. Review

Run `git diff main...HEAD` in the worktree. Spawn the reviewer subagents in
parallel, each with fresh context. Reviewer independence is a hard rule:
reviewers receive only the TASK spec, `AGENTS.md`, the worktree path, and that
diff. Never the implementer's notes, reasons, commit body explanations, the
REPORT, previous rounds' findings, or `DECISIONS.md`. Each round uses new reviewer
subagents. If a finding contradicts a TASK decision or `DECISIONS.md`, the lead
session marks it "conflicts with decision: <which>" and decides, not the reviewer.

- Quality (`.claude/agents/quality-reviewer.md`): always.
- Security (`.claude/agents/security-reviewer.md`): when the diff touches
  downloads, archives, process launch, file parsing, or MCP.
- Performance (`.claude/agents/perf-auditor.md`): when the diff touches
  `crates/engine`, `crates/grid`, `crates/formats`, or `bench/`.

Each finding uses the format: `file:line`, severity, `CONFIRMED` or `PLAUSIBLE`,
defect, failure scenario.

## 4. Fix

Hand the findings to the same implementer subagent from step 1 across all fix
rounds. It verifies each finding, fixes the real ones, rejects the wrong ones
with a reason, and the checks from step 2 run again.

## 5. Rounds

At most 2 review rounds (steps 3-4). If round 2 still fails, stop and report.

## 6. Report

Write `REPORT-<topic>.md` in the worktree root, at most 60 lines: verdict,
commits, self-review, `rustfmt --check` and check result lines, each finding fixed or rejected with a
reason, open risks, and what needs a manual GUI test.
