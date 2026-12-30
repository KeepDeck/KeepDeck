# Git in KeepDeck

## Your first minute

1. Open **Git** in the dock. Check the directory and branch at the top. **Folder only** means you need to open the working tree root for history and repository actions.
2. Click a file under **Unstaged** to see edits since staging. **Staged** shows what will go into the next commit. The same file can appear in both groups.
3. Close the diff and click a commit in the graph. Pick a changed file to see its diff. Close it and click **Working tree** to return to local changes.

Reading local history and committing stay local. **Push** sends commits to a Git server. **Publish selected** shares review comments inside KeepDeck.

## Choose a directory or change branches

Open **Git navigation**. A single click selects a row. Double-click to open a directory or review a checkout.

| Double-click | What happens |
| --- | --- |
| **Working directories** | Inspect the workspace or a team's existing working copy. Its branch and files stay as they are. For a separate worktree, use **Open as workspace…** when offered. |
| **Local branches** | Review the target and directory. **Check out branch** switches that directory to the branch and updates its files. |
| **Remote branches** | Check out the matching local tracking branch if Git can identify one. Otherwise, check the proposed name, choose **Review**, then **Create local branch**. Double-click the new local branch to check it out. |

If another worktree holds the branch, check its path. Open the named team or workspace, or choose **Open as workspace…** when offered. To inspect a branch without switching, right-click it and choose **Show target commit**.

## Find and compare commits

In **Find a commit, author, SHA or path**, type words from the message, an author name or email, or at least four hexadecimal digits of a SHA. Text matching ignores case. A name like `README.md` or `src/view.tsx` first searches path history, including deleted files, then falls back to text. Use `./Makefile` or `./docs` to insist on a path relative to the repository root.

Drag dividers to resize columns or navigation groups. Double-click to reset sizes. **Message** fills the remaining width. Each open group scrolls separately. KeepDeck remembers sizes, collapsed groups, navigation visibility, diff mode and **Wrap** per workspace. Search text stays out of saved settings.

Right-click a starting commit or branch and choose **Select for comparison**. Right-click the destination and choose **Compare … → this commit** for the difference between the two snapshots. **Compare from common base with …** shows what the destination changed since the branches split. **Compare with working tree** compares the clicked commit with staged and unstaged edits combined. Expand **Untracked files** to include them.

### Example — merging main into feature

You were on `feature` and merged `main`, creating merge commit `M`. Select `M` and use **Compare with** above the changed files. The chosen parent is the before side. The merge result is the after side.

| Choice | What the diff shows |
| --- | --- |
| **Parent 1** | Previous `feature` → `M`. What came into your feature from `main`, including conflict resolutions. |
| **Parent 2** | Merged tip of `main` → `M`. What your feature adds to that version of `main`, including conflict resolutions. |

Git records ordered parent SHAs. Branch names can move or disappear. Match the SHA prefix beside the parent to the graph, then right-click the matching commit and use **Copy commit SHA** to check the full ID.

Viewing a parent changes only the diff. **Cherry-pick into current branch…** and **Revert on current branch…** ask for **Mainline parent** separately. Verify **Selected base** before confirming. Cherry-pick applies that parent-to-merge change to your current branch. Revert applies its inverse.

## Stage and commit

For a whole file, use **+** beside the filename. For part of a modified text file, open **Hunks**, **Inline** or **Split**. Select added and removed lines in the margin, or use **≡** for a hunk. Choose **Stage selected**. In **Staged**, use **Unstage selected** to leave those edits in the working file. Partial staging needs a tracked regular file with unchanged path and mode.

Enter a **Commit message**, check **Preview**, then choose **Commit**. If the staged files change, review them again. **Amend last commit** replaces the previous commit. **Sign with SSH** requires configured SSH signing. Use Git in a terminal for commit hooks or other signing formats.

## Fetch, pull and push

Check **Server address** before connecting. Fetch and push addresses can differ. HTTPS offers **Anonymous** or **System credentials**, which can send saved credentials to that address. SSH uses your agent and requires a trusted host key.

| Action | Steps |
| --- | --- |
| **Fetch** | Choose a remote, **Review destination**, then **Download for review**. Check the tracking branches before **Apply fetch**. **Review prune** lets you remove stale local tracking references. |
| **Pull** | Set an upstream if prompted. Download and apply tracking changes, or choose **Continue** if unchanged. Choose **Fast-forward only**, **Merge** or **Rebase**, then **Compare before pull**. Review the result before updating your branch. |
| **Push** | Check the remote and branch name. Choose **Inspect destination**, compare **Current** with **Requested**, review outgoing commits and confirm **Push**. If the outcome is uncertain, use **Check push** before retrying. |

For diverged branches, integrate remote work first unless you intend to replace it. **Review force push** requires a known remote tip and a complete list of commits the branch would lose. The outgoing preview can be shorter than the total. Read the loss list, choose **Recheck for force push**, then verify the expected SHA. **Force push with lease** refuses an unexpected tip. It can still remove the listed commits from the branch. KeepDeck offers no unconditional force push or forced tag replacement.

Use servers that preserve exact names and direct references. A hidden symbolic reference could redirect a write. Push hooks and signed pushes require a terminal.

## Resolve conflicts

Open a file under **Conflicts**. For editable text, use **Take** or edit **Result**. During rebase, **Ours** is the rebased side and **Theirs** is the commit being replayed. Remove markers, **Save** the working file, then choose **Mark resolved** and confirm to stage it. **Use ours** and **Use theirs** replace and stage the entire file. After resolving all conflicts, use **Continue** or **Review continuation** if offered. Finish unsupported operations in a terminal.

## Review with your team

In a text diff, choose **+** beside a changed line and **Save draft**. Only you can see the draft. In **Code review**, select the drafts to share, choose recipients under **Notify** if needed, then **Publish selected**. The discussion stays in KeepDeck. Publishing creates no GitHub comment or pull request.

To let an agent present new rounds and mark fixes ready for review, use **Choose agent…** and **Assign** under **Implementer** in the published review. A notification alone grants no role. Use **Reassign** or **Revoke** to change access. **Review access** in the toolbar also lets you revoke an assignment without reopening the diff.

## Keyboard reference for macOS

| Focus | Keys | Action |
| --- | --- | --- |
| History search | Return / Esc | Search immediately / clear and return to history |
| Navigation filter | ↓ / Return | Focus / activate the first match |
| Navigation row | ↑ ↓ / Return | Move between rows / activate the selected row |
| Navigation heading | ← → | Collapse / expand the group |
| Navigation row or commit | Shift+F10 | Open its context menu |
| Column divider | ← → / Shift+← → / Home | Resize by 8 px / 32 px / reset columns |
| Group divider | ↑ ↓ / Esc during drag | Resize groups / cancel drag |
| Diff, file controls or changed file row | ↑ ↓ / ← | Previous or next file / close diff. Mode tabs and conflict views keep their own left arrow. |
| Diff, file controls or file list | ⌥↑ ⌥↓ | Previous or next change or conflict when step controls are available |
| Line selection or comment button | Shift-click or Shift+Return | Extend the selected range |

File shortcuts leave text fields, review conversations and menus alone. Use the toolbar buttons while editing text.
