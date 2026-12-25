---
name: keepdeck-architecture-review
description: "Review a finished piece of KeepDeck work, for correctness and for where its logic lives. Use when a piece of a big task is done, before the next is built on it, when a small task is done, and to check the fixes after a review. Blocks only on what the change itself causes; older problems go to the backlog."
---

# KeepDeck review

Review one finished piece of work: a behaviour that stands on its own and that one reader can follow from its entry point to its effect. A small task is one piece. A big one is reviewed piece by piece, as each is done. The result is a short list of defects the piece brings in, with proof.

A review only checks and reports. It changes no code, also when you review your own work: then say that it was a self-check. Fixing is the author's next step, outside this skill.

## 1. Set the boundary

Record the base and the head commit. The base is where the piece starts: the last reviewed commit of the branch, or its merge base with the target when nothing was reviewed yet.

If the diff holds several pieces, or is more than you can read in full, say so before you start. Split it by behaviour and review the pieces one by one, each with its own result. Name what you did not read.

When every piece of a branch has been reviewed, check only how they work together: the contracts between them, and what a later piece changed in an earlier one.

Read the commits, the uncommitted changes and the new files. If the base is unclear, say what you assumed.

Read each changed behaviour from its entry point to its effect, on both sides of any contract it changes. Use the base version to see who introduced a decision:

- a new condition in an old file is new;
- an unchanged rule moved to a new file is old.

## 2. Ask

**Does it work?**

- What happens on failure, on cancel, on a restart in the middle, when a result comes late, when two of these happen at once?
- Can it lose data, stop or keep the wrong process, or leave something stuck?
- Does data written by an earlier version still read?
- On a path that runs often, does the cost grow with the user's data?

**Is the logic in its place?**

- Does each new rule have one owner? Is there already a copy in the other language, another crate or another plugin?
- Is new business logic in Rust, in a machine in its feature's `domain`? The page's TypeScript only shows. A plugin's own policy stays in the plugin.
- Does `infrastructure`, a `keepdeck-*` tool crate, `src-tauri` or a Tauri command decide a product rule? It must not.
- Does a feature reach into another feature's `impl` instead of its `api`? Does something in `api` have no other user?
- Does a machine hold or call another? They meet only by events, wired outside both. Does it hold state that need not be decided together?
- Does anything start, stop or remove an agent, a team, a workspace or a worktree without the lifecycle machine?
- Does anything below presentation build a sentence, or decide by the content of a string?
- Does a component, an effect or a class name decide more than what to render?

**Is it as small as it can be?**

- Is there a wrapper, an option, an interface or an API that nothing in production uses? A port that keeps IO out of `domain` is fine.
- Did the change leave dead code?
- Does each new test catch a realistic mistake that nothing else catches, at one layer? A test that does not is a finding. When you ask for a test, name the mistake it would catch.

Skip what lint, types and CI already check.

## 3. Sort each finding

First, where it comes from. Then, whether it blocks.

- **From this change:** the change introduces it, copies an old defect into new code, or makes an old one worse. A defect an earlier piece of the same branch brought in belongs here too.
- **Older:** it was in the target branch with the same effect. It never blocks. List it in one line for the backlog and do not ask for it here.

A finding **blocks** when all three hold:

1. this change causes it;
2. it happens on an ordinary path, not in a narrow race, an injected fault or a hand-edited file;
3. its effect is serious: lost data, wrong permissions, a process left running or stopped wrongly, a stuck app, a crash, an algorithm whose cost grows with the user's data on a path that runs often, or a design flaw that will soon cost more than its fix.

Anything else from this change is a note. The author may decline it.

Prove a finding on the current code before you report it. Mark what you could not prove as a risk, not a defect.

## 4. Report

Write in the user's language. Start with the verdict: the blocking findings, or that there are none. For each finding give `file:line`, what goes wrong and on what path, the rule it breaks and where the code belongs. Then the notes, the backlog lines, and what you did not check. Keep a clean result to a few lines.

Name the commit you reviewed. If the branch moved while you read, say so.

## 5. After the fixes

Check two things: that each open finding is closed, and that the diff of the fixes brings in nothing new that blocks. Do not review the whole branch again, and do not add findings about code the fixes did not touch, unless you missed something that blocks. The review ends when the list of blocking findings is empty, or after the second check of the fixes.

If something still blocks after that second check, say in the verdict that the design itself is in doubt and the user has to decide. Do not start a third round.
