# Git in KeepDeck

## Your first minute

1. Open **Git** in the dock. Check the directory and branch at the top. **Folder only** means you need to open the working tree root for history and repository actions.
2. Click a file under **Unstaged** to see edits since staging. **Staged** shows what will go into the next commit. The same file can appear in both groups.
3. Close the diff and click a commit message in the graph. Pick a changed file to see its diff. Close it and click **Working tree** to return to local changes.

Reading local history and committing stay local. **Push** sends commits to a Git server. **Publish selected** shares review comments inside KeepDeck.

If the repository changes during a read, KeepDeck retries automatically. The last graph can stay visible with its controls paused. If updates continue, choose **Retry now** to check immediately or **Stop waiting** to choose another working directory.

[Find a commit](#find-and-compare-commits) · [Branch history](#read-branch-history) · [Compare tags](#compare-tags) · [Stage and commit](#stage-and-commit) · [Restore discarded changes](#discard-and-restore-files) · [Fetch, pull and push](#fetch-pull-and-push) · [Keyboard shortcuts](#keyboard-reference-for-macos)

Git may need an external filter such as Git LFS to check a file against the index when you open or refresh a working directory or choose **Lock**. KeepDeck won’t run the filter or show an unverified list of changes. If you trust the repository, run `git status` in a terminal with the filter installed. Handle any changes that require the filter there, then click **Refresh Git** in KeepDeck.

## Choose a directory or change branches

Git opens the current team's working directory, even when no agent is selected. At the team cards or while a team's directory is being created, Git opens the project folder if the project has exactly one. If you choose a directory in Git, your choice is kept when you reopen Git in the same team and the checkout is still valid. If you switch teams while Git is visible, the new team takes effect when you close and reopen Git.

Open **Git navigation**. A single click selects a row. Double-click to open a directory or review a checkout.

| Double-click | What happens |
| --- | --- |
| **Working directories** | Inspect a project folder or a team's existing working copy. Its branch and files stay as they are. For a separate worktree, use **Open in Git…** when offered. |
| **Local branches** | Review the target and directory. **Check out branch** switches that directory to the branch and updates its files. |
| **Remote branches** | Check out the matching local tracking branch if Git can identify one. Otherwise, check the proposed name, choose **Review**, then **Create local branch**. Double-click the new local branch to check it out. |

If another worktree holds the branch, check its path. Open the named team or project, or choose **Open in Git…** when offered. To inspect a branch without switching, right-click it and choose **Show target commit**.

## Find and compare commits

Type in **Find a commit, author, SHA or path**. Search starts after a short pause. Press Return to search immediately or Esc to clear the field.

| Example | What KeepDeck looks for |
| --- | --- |
| `fix login` or `alex@example.com` | The exact phrase anywhere in the commit message, author name or email, ignoring case. |
| `a31f` | The same text fields plus commit SHAs starting with those digits. Use at least four hexadecimal digits for a SHA prefix. |
| `README.md`, `Makefile` or `src/view.tsx` | History for that path, including deleted files. If the path has no matches, KeepDeck tries the text search. |
| `./docs` or `./build` | Only the history of that file or directory relative to the repository root. Use this form for names that could also be ordinary words. |

A **+** after the match count means there may be more results. Scroll to the end or choose **Load more** when offered.

### Read branches and tags on a commit

Look in **Branch / tag** or, in a narrow graph, beside the message. A tag icon means at least one tag points to the commit. **+3** means three more names share that commit. The current branch and its `HEAD` marker count once.

Hover over the label or focus the commit with the keyboard to see the full list of branches, remote-tracking branches and tags. Click the label or press → to pin the list. Scroll inside the list or use Page Up and Page Down. Press Esc or click outside to close it. Click the message to inspect the commit.

In **Git navigation**, use the sort button beside **Tags** to switch between newest first (the default) and oldest first. Date sorting uses the tagger date for annotated tags and the commit date for lightweight tags on commits. Tags without a known date come last in both orders. KeepDeck remembers the order per project.

The date appears at the far right of the graph when there is room. Drag dividers to resize columns or navigation groups. Double-click to reset sizes. **Message** fills the remaining width. Each open group scrolls separately. KeepDeck remembers sizes, collapsed groups, navigation visibility, diff mode and **Wrap** per project. Search text stays out of saved settings.

### Read branch history

Click the commit count beside the current branch. Suppose you started `topic` from `trunk` and made two commits. With local `trunk` as the base, **2 commits not on trunk** opens those two commits. Pushing them to `origin/topic` leaves the count at two. The ↑ and ↓ counts compare your branch with its upstream, such as `origin/topic`.

Click the base name to the left of the arrow above the graph, or **Choose base** if KeepDeck couldn't identify one.

- **Default branch** uses the local target of `origin/HEAD`. Without it, KeepDeck uses another remote's default only when it can identify exactly one. Use **Find a branch** to choose a local or remote-tracking branch yourself. KeepDeck remembers that choice for the current branch in this working copy.
- **Worktree creation**, when available, uses the commit KeepDeck recorded when it created the worktree. This point stays fixed as branches move.
- To use a specific commit for this comparison, right-click it in the graph and choose **Use as branch history base**.

The graph lists commits reachable from your current tip but absent from the base's history. Search by message, author or SHA within that list. **Branch changes · Merge base → HEAD** shows the net file changes since the best common ancestor. Two commits that undo each other can leave the file list empty. Open **Working tree** in full history to see uncommitted edits.

Click **Merge base** to locate that ancestor. Merging `trunk` into `topic` can move it forward. If you need the original starting point, choose **Worktree creation** or the original commit. With **Multiple merge bases** or **No common ancestor**, choose a shared starting commit or another base to compare files. In a shallow checkout, **local** means counts and comparisons use only downloaded history. **No local merge base** can mean you need more history.

Click a commit to inspect it. Choose **All changes** to return to the branch comparison. Click the count again or choose **Back to history** to leave it.

### Compare tags

In **Git navigation**, expand **Tags** and double-click a tag that points to a commit, or select it and press Return (Enter). The tag you open is the destination. **Auto** follows parent links through the graph, including both sides of merges, to find the nearest tagged ancestor. It skips other tags on the destination commit. Dates and the sort order in **Tags** have no effect.

Suppose you open `v1.1` and the comparison shows `v1.0 → v1.1`.

- The graph lists commits reachable from `v1.1` that aren't already in the history of `v1.0`.
- The file list shows the net change from the snapshot at `v1.0` to the one at `v1.1`. Click a file to see its diff. A change made and then undone within the range can appear in the history while leaving the file unchanged.

To change the start, click the name to the left of the arrow. Use **Find a tag** to pick another tag, or choose **Auto** to restore the nearest tagged ancestor.

Choose **Beginning** to see the full history leading to the destination. If there's no tagged ancestor, **Auto** shows the same history with the message **No earlier tag**. In either case, choose a starting tag to see a file comparison.

Click a commit message to inspect that commit. Click it again or choose **All changes** to return to the range. To open the destination commit directly, choose **View commit** or right-click the tag in navigation and choose **Show target commit**.

Use **Back to history** to leave the comparison. Esc closes an open diff first, then clears a selected commit. With the range summary showing, Esc returns to history.

### Compare two snapshots

Right-click a starting commit or branch and choose **Select for comparison**. Right-click the destination and choose **Compare … → this commit** for the difference between the two snapshots. **Compare from common base with …** shows what the destination changed since the branches split.

**Compare with working tree** compares the clicked commit with staged and unstaged edits combined. To include untracked files, expand **Untracked files** and check **Include these untracked files**.

### Example — merging main into feature

You were on `feature` and merged `main`, creating merge commit `M`. Select `M` and use **Compare with** above the changed files. The chosen parent is the before side. The merge result is the after side.

| Choice | What the diff shows |
| --- | --- |
| **Parent 1** | Previous `feature` → `M`. What came into your feature from `main`, including conflict resolutions. |
| **Parent 2** | Merged tip of `main` → `M`. What your feature adds to that version of `main`, including conflict resolutions. |

Git records ordered parent SHAs. Branch names can move or disappear. Match the SHA prefix beside the parent to the graph, then right-click the matching commit and use **Copy commit SHA** to check the full ID.

Viewing a parent changes only the diff. **Cherry-pick into current branch…** and **Revert on current branch…** ask for **Mainline parent** separately. Verify **Selected base** before confirming. Cherry-pick applies that parent-to-merge change to your current branch. Revert applies its inverse.

## Preview a Markdown change

Open a changed `.md` or `.markdown` file, select **File**, then click **Preview** beside **Wrap**. Click **Preview** again to return to the source with your previous wrapping preference.

The preview uses the revision shown in **File**. For example, click a removed line in **Split** before choosing **File** to read the earlier document. Links appear as text and images show their descriptions. Large documents keep the source view when **Preview** is unavailable.

## Stage and commit

For a whole file, use **+** beside the filename. For part of a modified text file, open **Hunks**, **Inline** or **Split**. Select added and removed lines in the margin, or use **≡** for a hunk. Choose **Stage selected**. In **Staged**, use **Unstage selected** to leave those edits in the working file. Partial staging needs a tracked regular file with unchanged path and mode.

Write a title in **Commit message**. Leave a blank line before the optional description. You can paste the whole message into this field. It starts at six lines when space permits. Drag the handle above the field to resize it, or double-click the handle to reset it. KeepDeck remembers your preferred height per project. In a short dock, scroll the commit area to reach the actions.

For a regular unsigned commit, leave both checkboxes clear. Choose **Preview**, check the staged files, then choose **Commit**. If the staged files change, review them again. Selecting either checkbox replaces **Preview** and **Commit** with a separate review.

- **Amend last commit** replaces the current tip and rewrites history. You can amend just the message. Choose **Review amendment**, verify the commit being replaced, check **Replace this commit**, then choose **Amend commit**.
- **Sign with SSH** requires SSH signing in Git. Paste the public `ssh-ed25519` line from the `.pub` file for a key loaded in your SSH agent. Check the displayed fingerprint, select **Sign with this key**, then choose **Sign and commit**. Never paste a private key.
- With both options selected, paste the public key, check **Replace this commit** and **Sign with this key** after reviewing the details, then choose **Sign and amend**.

Use Git in a terminal for commit hooks or other signing formats.

## Discard and restore files

In **Working tree**, choose **Discard…** above the file list. Select whole files, choose **Review selected**, check the proposed changes and confirm **Discard changes**. Tracked files return to their staged versions. **Selected untracked files are deleted.** Staged changes stay in the index.

KeepDeck saves a recovery point before discarding. In the same working directory, choose **Restore discarded changes…** above the file list. Pick a point by time and file count. Compare **Now** and **After** for each file, check **Restore the working files as shown**, then choose **Restore files**.

Later edits can block automatic recovery. To inspect the saved files separately, choose **Export copies…** and select a folder outside Git repositories. The export leaves the working tree and index untouched.

## Fetch, pull and push

Click the **name** of an action to run it. Click its **arrow** to change options or review the operation first. The menu opens below the buttons. Press Esc to close it. Check **Activity** at the bottom for the result.

| Button | What changes |
| --- | --- |
| **Fetch** | Downloads commits and updates your local view of the remote branches, such as `origin/topic`. Your current branch, staged changes and files stay where they are. |
| **Pull** | Fetches from the current branch’s upstream and brings those commits into your branch and files. You can click **Pull** directly, even if you just ran **Fetch**. |
| **Push** | Sends commits on the current branch to its matching branch on the server. Uncommitted edits stay local. Fetch from the upstream remote to refresh the ↑ and ↓ counts. |

### Choose how to pull

The button shows the current strategy. Open the **Pull** arrow to change it. KeepDeck remembers the choice for this working directory. Selecting a strategy does nothing to your files until you click **Pull**.

- **Fast-forward only** (the default, **FF only**) moves your branch forward if it has no separate commits. If the histories diverge, your branch stays in place.
- **Merge** fast-forwards when possible and creates a merge commit when the histories diverge.
- **Rebase** replays local commits on top of the upstream. This can change commit IDs. Check for rewritten upstream history before using it on a shared branch.

If **Activity** warns that a rebase could rewrite published commits, the fetch has finished and your local branch has stayed in place. Open the **Pull** arrow and choose **Review pull** → **Download for review**. Choose **Continue** if the remote is unchanged, or review the updates and choose **Apply fetch**. Select **Compare before pull** and inspect the commits before confirming a rebase. Choose **Merge** in the Pull menu if you need to keep their IDs.

KeepDeck checks remote-tracking branches and a limited local record of published commit IDs shared across linked worktrees. The record survives restarts. A pending push can temporarily exhaust the available space. If the server rejects that push, KeepDeck releases its reservation.

If a completed push or a change to tracking branches leaves the record incomplete, KeepDeck can no longer rule out an earlier publication. A fresh fetch can’t reconstruct deleted remote branches. Restarting, running Git cleanup or approving one rebase won’t restore automatic rebases for diverged branches in that repository. Use **Review pull** for each such rebase or choose **Merge** to keep existing commit IDs. Fast-forward updates remain available.

Check shared history yourself if you also use another Git client. KeepDeck can miss a push if the server history changes again before KeepDeck sees it. An external fetch or deletion of a remote-tracking branch can also remove the only local evidence that a commit was published, even if you pushed it from KeepDeck.

If **Activity** says the fetch succeeded but integration stopped, the downloaded commits remain available. Look at the reason before retrying. For diverged histories, choose a strategy and click **Pull** again. For local edits, commit or stash them first.

If **Activity** reports an external file filter such as Git LFS, Git may have it configured for your account or the whole system. Even if no files use the filter today, incoming commits can introduce it. KeepDeck won’t run the filter or write files without the required conversion. You can still fetch and create branch references. Use Git in a terminal with the filter installed to update the working tree.

### Choose a server or access method

If KeepDeck needs a choice, the button opens its menu. Use **Set upstream** under **Pull** to connect a local branch to a remote branch. Check the destination before **Publish branch**, which can create a branch on the server. If the branch name or push address differs, choose the destination explicitly.

Open **Connection…** to see addresses and access methods. HTTPS starts with **Anonymous**. **System credentials** can send your saved credentials to the displayed address. SSH uses your agent and requires a trusted host key. **Remember access** saves the method for this address and direction. KeepDeck saves no passwords or keys.

**Remember access** leaves the Push destination unchanged. For example, if the button targets `origin/topic`, remembering credentials for `fork` still leaves the button pointing to `origin/topic`. To send to `fork`, click the action in the `fork` row. Hover over the main **Push** button to verify its destination before using it.

Use **Remember source and access** under **Fetch** to choose a default remote. **Pull** still follows the current branch’s upstream. With multiple configured sources, **Fetch all remotes** runs through the listed servers in order. If one fails, earlier updates stay applied.

After an interruption, **Activity** can confirm a download even when the remaining steps are uncertain. Check the branch and tracking refs before retrying. Reopening Git never repeats a fetch or pull.

### Review before applying

These are optional actions under the arrows.

- **Review fetch** lets you inspect tracking changes before **Apply fetch**. Choose **Review prune** to include stale local tracking references.
- **Review pull** lets you inspect the download, then **Compare before pull** to see how the histories relate.
- **Review outgoing commits** lets you check the branch name and compare **Current** with **Requested** before confirming **Push**. If a push result is uncertain, use **Check push** before retrying.

For diverged branches, integrate remote work first unless you intend to replace it. **Review force push** requires a known remote tip and a complete list of commits the branch would lose. The outgoing preview can be shorter than the total. Read the loss list, choose **Recheck for force push**, then verify the expected SHA. **Force push with lease** refuses an unexpected tip. It can still remove the listed commits from the branch. KeepDeck offers no unconditional force push or forced tag replacement.

Use servers that preserve exact names and direct references. A hidden symbolic reference could redirect a write. Push hooks and signed pushes require a terminal.

## Resolve conflicts

Open a file under **Conflicts**. For editable text, use **Take** or edit **Result**. During rebase, **Ours** is the rebased side and **Theirs** is the commit being replayed. Remove markers, **Save** the working file, then choose **Mark resolved** and confirm to stage it. **Use ours** and **Use theirs** replace and stage the entire file. After resolving all conflicts, use **Continue** or **Review continuation** if offered. Finish unsupported operations in a terminal.

## Review with your team

1. In Git, choose **Review** beside the branch change counter. Choose a review base if prompted. The review compares the branch tip with its merge base. Open **Files & drafts** if the sidebar is hidden.
2. Choose **+** beside a changed line. Shift-click or press Shift+Return on a second comment button to extend the selection. You can have up to eight unfinished inputs in this checkout. Find recovered text under **Drafts**. Choose **Save draft** to make it eligible for publication. Both unfinished inputs and saved drafts are private to their author.
3. In **Drafts**, check **Include in publication** for the notes to share, choose recipients under **Notify** if needed, then click **Publish selected**. Open **Discussions** to read or reply. The discussion stays in KeepDeck. Publishing creates no GitHub comment or pull request.
4. After the branch changes, choose **Review latest**. Select the review under **Drafts** if it is not already open, then choose **Compare for next round**. Check the current and proposed comparisons and choose **Present as next round** to continue the review.

### Reuse or discard private drafts

Select the review under **Drafts**. **Saved drafts from earlier rounds** shows your text and the original file, side and lines. Open **Original selection** for the saved quote, even when the file or the original Git objects are gone. Recovered editors from earlier rounds are under **Unsaved from another snapshot or round**.

To reuse a note, choose **Choose destination** while viewing the current round. Pick the new range in the diff and compare it with the original quote. For a reply, check the same discussion in the current round. Choose **Copy to current round** to make a new private draft. The original stays in its round. Choose **Move unsaved input** to continue editing a recovered input at the new location, then **Save draft** when ready. Select any new drafts for publication and choose recipients when you publish.

To remove one of your saved drafts, choose **Discard saved draft** and **Confirm discard**. To remove an unfinished editor, use **Discard input**. If an unsaved edit is open for a saved draft, cancel that edit before discarding the draft.

To let an agent present new rounds and mark fixes ready for review, use **Choose agent…** and **Assign** under **Implementer** in the published review. A notification alone grants no role. Use **Reassign** or **Revoke** to change access. **Review access** in the toolbar also lets you revoke an assignment without reopening the diff.

### Delete a published comment

To delete a comment or a reply of yours, open its discussion, choose **Delete** beside your name and confirm **Delete comment**. Its text is removed for good, and **Comment deleted** stands in its place for everyone, agents included. The other replies, the decisions and the status of the discussion stay. An agent that has already read the text may still have it in its conversation.

### Ask an agent about one discussion

Open a published discussion and choose **Ask agent…**. Pick one agent, add a question if you need to, and choose **Ask agent**. Only that agent gets the question, with a link that opens this discussion and its quoted lines, not the rest of the review. Its published reply appears in the discussion for everyone who can read the review.

Asking does not change the implementer, the round or the status, and it sends none of your drafts or unsent replies. **Delivered to inbox** means the question is waiting for the agent, not that the agent has read it. If delivery stopped, choose **Retry**. If another agent has taken the place of the one you asked, the question does not pass to it, so ask the new agent yourself.

### Decide on a discussion

Open the comparison for the review's current round. In **Discussions**, choose a thread to act under its line or beside its quotation. If **Choose review #… to decide** appears, use it to load the actions for that review.

With access to the review, you can accept a fix, request changes or reopen a discussion an agent started, even while that agent is active or after it leaves. KeepDeck records the decision under your name and keeps the original comment's author.

- For a fix marked **Ready for review**, choose **Accept**, or give a reason and choose **Request changes**. Accepting closes the discussion with **Closed, fix accepted**.
- **Reopen** brings back a closed discussion and keeps its replies and earlier decisions.
- **Resolve thread** is available to the author of an open discussion. Use it when the question has been answered or needs no change. The discussion shows **Closed without checking a fix**.

If someone changes the discussion before your action is applied, choose **Refresh** and check its status before trying again.

### How agents read changes

An agent on the team reads staged and working changes, or the commits of a branch, with the Git tools of KeepDeck. It gets the changed lines with up to three lines around them, not whole files, and asks for more when it needs them.

| Tool | What it returns |
| --- | --- |
| `keepdeck_git_changes` | The changed files, at most 100 at a time |
| `keepdeck_git_compare` | Two exact commits and the files changed between them, at most 100 at a time |
| `keepdeck_git_diff` | The changed blocks of one file, and the `file` and `snapshot` that comments are tied to |
| `keepdeck_git_lines` | Other lines on one side of that file |
| `keepdeck_git_more` | The next part of any of these, or of a discussion below |

- `keepdeck_git_compare` opens the branch against a `base`, or what a published `review` and `round` compared. Both full commit IDs are in `source`. Local edits, new commits and a moved branch do not change what the agent reads from it, even when it opens a file again under a new key.
- When a comparison cannot be opened, `comparison` is null and `reason` explains what happened. It can be `sourceUnknown` for a round without recorded provenance, `notCommits` for staged or working changes, `commitMissing`, `baseMissing`, `noCommonBase` or `multipleBases`. The quotes stay readable with `keepdeck_git_review` and the key of another open comparison or diff.
- Use a comparison key as `file` for review actions such as presenting a round or marking a thread ready. Answering a thread needs no key. To comment on a line, open its diff first. A new round needs the current commit of the branch, so an implementer can present a committed fix with a clean checkout.
- One answer holds up to 16 KiB. `next` is set while there is more. A line too long for one answer is divided: `cut` marks the unfinished line, and the next part gives its byte `offset` in the line.
- A path that takes more than 4 KiB in the answer is shortened, and `pathCut` gives its full length in bytes. The file still opens by its `index`.
- Lines count from zero, and the end of a range is not included.
- `coarse` means that the lines were too many or too different to match, so one block covers everything between the equal start and end. `same` means equal text. `notText` means that a side is binary, a link, a submodule or larger than 1 MiB, as its `kind` says.
- Later parts and other lines show the code as it was when the diff was opened, even if the files have changed since. Each session keeps up to 4 MiB of file text and 1 MiB of reading data in memory. An evicted reading can be opened again when it still matches the original snapshot.
- Local changes and commit comparisons use one list of changed files across their pages. Separately from opened readings, KeepDeck keeps up to 1 MiB of list data and file records in memory for each session and puts longer lists in unnamed temporary files, up to 32 MiB for a session and 128 MiB in all. These files hold names, status codes, modes and object IDs and are gone when the session ends. KeepDeck writes no code, diffs or comments to these temporary files. If a local list is evicted or storage is full, its cursor can read on from a fresh observation of the same version. A commit comparison can report `unavailable` when storage is full or the disk fails. Try again later or start a new comparison with `keepdeck_git_compare`.
- `conflict` means that the local code has changed: the earlier text is no longer kept, or a comment was written on it. Start again from `keepdeck_git_changes`. `denied` for a key means that it has expired or belongs to another session. Open the diff again.

### How agents answer a review

The link in a review mail is enough to read the comments and answer them. The agent opens no diff and gets no code beyond the quotes.

| Tool | Arguments | What it does |
| --- | --- | --- |
| `keepdeck_git_open` | `review`, `publication` from the mail | Reads the comments sent to this agent |
| `keepdeck_git_thread` | `review`, `thread` | Reads one discussion with its replies and decisions |
| `keepdeck_git_updates` | `review`, `since` | Reads what others have added since then |
| `keepdeck_git_reply` | `review`, `round`, `thread`, `body`, `key` | Saves a private reply and returns its `messageId` and `version` |
| `keepdeck_git_publish` | `review`, `round`, `selected`, `key` | Publishes the replies in `selected`, a JSON array of what `keepdeck_git_reply` returned |
| `keepdeck_git_transition` | `review`, `round`, `thread`, `version`, `action`, `key` | With `resolve` or `reopen`, closes or reopens a discussion the agent started |
| `keepdeck_git_drafts` | `review` | Lists the agent's own drafts left from earlier rounds |
| `keepdeck_git_deliveries` | `review`, `publication`, optional `after` | Checks the author's notices without opening code |
| `keepdeck_git_deliveries` | `review`, `key` | Recovers the author's receipt and first page of notices after a lost response |
| `keepdeck_git_discard` | `review`, `message`, `version` | Deletes one of its own unpublished drafts |

- Each comment has the IDs of its `thread` and `message`, so equal comments in different files are told apart. `path`, `side`, `lines` and `quote` are from the code of `placeRound`, the round in which the thread was opened. `outdated` means that the review has a newer round, and the code there may differ. `round` is the one the message itself was written in.
- `deleted` means that the author deleted this message after publishing it. Its `body` is empty, `replies` does not count it, and the rest of the discussion stays. A text that was being read in parts ends there. `keepdeck_git_updates` does not report the deletion of a message that was already read: read the discussion again to see it.
- `keepdeck_git_updates` returns messages and decisions of others only. `newRound` is set when the review has moved to a newer `round`, even with no new message. Threads that were ready are then open again. Each complete answer gives the `since` for the next one. It stays valid after a restart.
- `resolve` closes an open discussion without judging a fix, and the history says `resolve`. `accept` is for a fix marked ready. It needs the `file` and `snapshot` of the code, as `return` and `ready` do. An agent can use `accept`, `return`, `resolve` and `reopen` on discussions it started.
- A reply belongs to the current round. Local edits and new commits do not get in its way. A new reply on an older round is refused with `conflict`. Repeat the same reply with its original `key` to recover its receipt without saving it twice.
- After losing a publish response, use `keepdeck_git_deliveries` with `review` and the original `key`. This reads the receipt even if the role has changed hands. `missing` means there is no matching receipt available to you. Repeating `publish` matches the original revisions and exact recipients. If a role is now unoccupied, ambiguous, or held by a different agent, the repeat can fail without sending a second notice.
- `recipients` is an optional JSON array such as `[{"kind":"user"},{"kind":"agent","role":"impl-1"}]`. A role must identify exactly one eligible teammate. With zero or multiple matches, or if the assignment changes before the save, the call is `denied` and nothing is published. If a recipient's terminal stops after selection and the assignment still holds, the publication can succeed with a `stopped` notice. A list with a role holds at most 256 recipients.
- Publish and either lookup return `notices` alongside the publication receipt. The first page includes `counts`. All zeros means there were no recipients. The last recorded status is `pending` for queued, `stopped` for a stopped agent, `refused` for a failed attempt, or `delivered` for acknowledgement by the receiving channel. Acknowledgement does not establish that the recipient read it. Each row identifies the original recipient as a user or by the agent's `assignmentUuid` and gives the status observed on that page.
- Continue with `review`, `publication` and `after` set to `notices.next` until it is null. A continuation has no totals. The legacy lookup takes only `file`, `snapshot` and `publication` and returns the original delivery list.
- Only replies can be published this way. A comment on lines also needs the `file` and `snapshot` of its code.
- A notice gives no rights to the work. `assignmentEpoch` appears only for the agent chosen under **Implementer**, and is needed to present a round or mark a thread ready. It changes with every assignment.
- One answer holds up to 16 KiB. A longer text is divided: `cut` marks the item that goes on, and the next part gives the byte `offset` in that text.
- Nobody else's drafts or unfinished input are shown, and a request to discard one is answered with `missing`. `conflict` means that the draft has another version, is published or is being edited.

## Keyboard reference for macOS

| Focus | Keys | Action |
| --- | --- | --- |
| History search | Return / Esc | Search immediately / clear search |
| Commit with a branch or tag | → / Esc | Pin the list of names / close it |
| Open list of names | Page Up / Page Down | Scroll the list. ↑ and ↓ still move between commits. |
| Navigation filter | ↓ / Return | Focus / activate the first match |
| Navigation row | ↑ ↓ / Return | Move between rows / activate the selected row |
| Starting tag picker | ↑ ↓ / Return / Esc | Move between choices / choose a start / close without changing it |
| Navigation heading | ← → | Collapse / expand the group |
| Navigation row or commit | Shift+F10 | Open its context menu |
| Column divider | ← → / Shift+← → / Home | Resize by 8 px / 32 px / reset columns |
| Group divider | ↑ ↓ / Esc during drag | Resize groups / cancel drag |
| Commit message resize handle | ↑ ↓ / Return / Esc during drag | Grow or shrink by one line / reset height / cancel drag |
| Checkbox | Space | Toggle the focused option |
| Diff, file controls or changed file row | ↑ ↓ / ← | Previous or next file / close diff. Mode tabs and conflict views keep their own left arrow. |
| Diff, file controls or file list | ⌥↑ ⌥↓ | Previous or next change or conflict when step controls are available |
| Line selection or comment button | Shift-click or Shift+Return | Extend the selected range |

File shortcuts leave text fields, review conversations and menus alone. Use the toolbar buttons while editing text.
