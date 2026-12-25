---
name: merge-and-push
description: "Take a finished branch through a pull request: check it, push it, open the PR, follow CI, merge when the user asks. Use when asked to push or merge a branch, open a pull request or finish a feature."
---

# Merge and Push

Finished work reaches the target branch through a pull request. CI on the pull request is the full check, and the user decides when to merge.

If the branch or the target is unclear, ask.

## 1. Look at the branch

```sh
git status --short --branch
git fetch origin --prune
git log --oneline origin/<target>..HEAD
git diff --stat origin/<target>...HEAD
```

Everything in the diff belongs to this work. Ask about a stray file or an unrelated commit, and mention uncommitted changes that are not yours.

If the branch conflicts with the target, or needs what is new there, run `git merge origin/<target>`. Keep the behaviour of both sides. Ask when the choice is a product decision.

## 2. Check what the change touches

Run the type check, lint on the changed files and the tests of the changed code, by path, one heavy command at a time. Fix what fails. CI runs the full suites.

## 3. Push and open the pull request

```sh
git push -u origin HEAD
```

Open the pull request with `gh` or a GitHub MCP server. If neither works, give the user the link `https://github.com/<owner>/<repo>/compare/<target>...<branch>?expand=1` with the title and the body ready to paste. If the branch already has a pull request, update its title and body.

- **Title:** one plain line that says what the user gets. In KeepDeck the release notes are made of these titles.
- **Body:** the problem, the change, what you ran and what you saw, and what you could not check.
- **Assignee:** the user, by the GitHub login you work under. With `gh`: `--assignee @me`. With the MCP server: `get_me` gives the login, and `issue_write` with `method: update` and the pull request's number sets `assignees`.

## 4. Follow CI

Look at the run for the commit you pushed. While it runs, tell the user and end the turn; look again when asked or when the session wakes you.

- **A check failed:** read the failure, fix the cause, push again.
- **A job was cancelled with no steps run:** it got no machine. Restart it, or ask the user to.
- **A newer push cancelled the run:** look at the newer run.

When CI is green and there is no conflict, the pull request is ready. Report the link, the state of CI and what was not checked.

## 5. Merge when the user asks

Check that CI is green on the last commit. Merge the pull request on GitHub with a merge commit whose subject is the pull request's title, and report the commit. If GitHub refuses, report why.
