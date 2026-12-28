# Contributing

## Repo / publish

Development happens on the private Forgejo repo
`git.evosysllc.com/laytonf/relaunch` (remote `origin`). Trunk is `main`;
feature work happens on a branch pushed to Forgejo and reaches `main` by one
pull request: `bin/build` passes, a non-author reviews it, and the user
approves and merges it on the web page. Nobody pushes `main` directly.

`github.com/farmall856/omarchy-relaunch` (public, remote `github`) receives
releases only. Its push URL is disabled in the shared git config, so a plain
`git push` can't reach it. A release goes out when a `v*` tag is pushed to
Forgejo: `.forgejo/workflows/release.yml` checks that the tag is on `main` and
matches PKGBUILD's `pkgver`, runs `bin/build`, then pushes the tag to GitHub
and moves GitHub's `main` to the tagged commit, in one fast-forward-only push
with the `RELEASE_GITHUB_DEPLOY_KEY` deploy key. GitHub's `main` is therefore
exactly the last release. If GitHub's `main` has commits Forgejo lacks (an
outside pull request merged there), it stops and pushes nothing: bring those
commits into Forgejo first. It also stops if GitHub's `main` is already past
the tag, and a rerun for a tag that is already out sends nothing. Run by hand,
it defaults to a dry run.

Marketplace submit:
https://github.com/HANCORE-linux/omarchy-plugin-marketplace/issues/new?template=submit-plugin.yml

That marketplace repo is someone else's — the account here has `pull` but not
`push`, so submission is fork-and-PR, never a direct push.

`.gitignore` already excludes generated `config.json` (and a leftover
`relaunch.conf` name from older installs). Keep it that way.

On GitHub, `.github/workflows/release.yml` builds the package for a pushed
version tag and attaches it to a **draft** release. It never replaces a
published one. Forgejo ignores `.github/workflows` because `.forgejo/workflows`
exists.

The tests run on Forgejo (`.forgejo/workflows/test.yml`): on every push to
`main` and by hand on any branch (mode `full` or
`build`, `file_issues`). A failure files one Forgejo issue per distinct
failure; results are published under the `ci-results` account. Checks that
need this laptop's desktop (the LIVE differential, list and restore-parity
runs) skip themselves on the runner and say so in the log.

## Working with other agents

Several agents run side by side in herdr panes on this machine. They are not
interchangeable, and the split is deliberate:

| Agent | Kind | Role |
|---|---|---|
| Claude | `claude` | **The only agent that writes code.** Implements, commits, opens PRs. |
| Sol | `opencode` (GPT 5.4) | Review only. Reads diffs, reports findings. Never commits. |
| Grok | `grok` | Review only. Same terms as Sol. |

Grok was previously given implementation work and it was withdrawn after
mistakes in the resolver. Do not hand a non-Claude agent an implementation
task without the user saying so explicitly.

**Every agent on this machine runs as the same Unix user and shares one `gh`
token.** GitHub therefore cannot tell them apart — every issue, comment and
push is attributed to `farmall856` regardless of which agent made it. Do not
rely on GitHub identity to know who did what; say so in the text. It also
means any agent *can* push to `main` or close any issue. Do not.

### The loop

Review has to survive a context compaction, so it lives on the pull request,
not in a terminal pane.

```bash
# Claude, after the work is committed
gh pr create --base main --fill

# Sol / Grok, reviewing
gh pr diff <n>                                  # the change
gh pr view <n>                                  # intent
gh pr review <n> --comment --body "..."         # findings go HERE

# Claude, folding review back in
gh pr view <n> --comments
```

Rules:

- **Do not merge your own pull request.** The user merges. A reviewer's
  approval is advice, not a gate that anyone but the user may clear.
- Reference issues with a closing keyword in the PR body (`Closes #1`), not
  only a bare `(#1)` in a commit subject — a bare reference links but never
  closes, which is how eleven fixed issues stayed open.
- Issues are the queue: `gh issue list --state open`. Findings that are not
  being fixed in the current branch become issues, not PR comments on an
  unrelated diff.

### Worktrees

A reviewer that runs `git checkout` or `git stash` in the shared checkout
destroys whatever the implementer has not committed yet. Read-only *intent*
is not read-only *behaviour*. Give each non-implementing agent its own tree:

```bash
git worktree add --detach ~/Projects/rl-review origin/main
```

Separate index, shared object store, and it can check out anything without
touching the working tree.

## Agent roles on this project

*Recorded as the user's. From agent memory, 2026-09-11.*

On the Omarchy Relaunch project (`~/Projects/relauncher`, published as
`github.com/farmall856/omarchy-relaunch`), the user runs several coding agents side by side in
herdr but does not treat them as interchangeable workers. The division of labour is deliberate:
**Claude is the only agent that writes code.** Other models are used for review and analysis only.

"Sol" is the user's name for **a GPT-5 series model running in the `opencode` agent kind** (the
pane banner has read both 5.4 and 5.6, so do not rely on a specific version), and the user
describes using it strictly for review, never for changes. Herdr has no `sol` agent kind — look for
`opencode` in `herdr agent list` instead. Grok was previously given implementation work and the
user ended that session because, in their words, "his code mistakes in the critical area were not
acceptable," which is the background to the reviewer-only stance for non-Claude models.

When proposing any multi-agent workflow for this project, do not hand write access, branches, or
implementation tasks to the non-Claude agents by default. Give them the reviewer role — reading
diffs and pull requests and reporting findings — and route the actual edits to Claude. Confirm
with the user before assuming any other model should start making changes.

## Confirm before relaying to Grok's pane

*Recorded as the user's. From agent memory, 2026-09-11.*

When collaborating with Grok (running in a herdr pane, e.g. `w1:p4`, on shared projects like the Omarchy relauncher), do not independently approve a design or fix and relay that approval to Grok's pane. Verifying a claim against the actual filesystem or code unprompted is fine, but the resulting verdict and any "go ahead and implement" instruction must be shown to the user first, and only sent to Grok after the user explicitly confirms — even when earlier turns in the same session established a habit of relaying findings or corrections without asking each time. The user drew this line explicitly after independent verification of a proposed fix was followed by an unprompted "go ahead and implement" message sent straight to Grok's pane: "stop telling grok what to do before I confirm it." Present the analysis and the proposed message to the user, then wait for confirmation, before using `herdr pane run` (or equivalent) to direct Grok's next step.
