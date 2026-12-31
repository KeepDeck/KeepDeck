# Plugins v2

Plugins v2 uses [API revision 107](../../packages/plugin-api/src/manifest/version.ts) and accepts a minimum revision of 100. The [external bridge protocol](../../src/plugins/external/rpc/protocol.ts) stays at revision 100 for both logic and views. Its historical `apiVersion` field identifies the wire format. The host can show an incompatible installation in Settings while keeping its code inactive. Existing plugin settings and session data keep their storage identities.

## The decision

A plugin contributes a named view. KeepDeck chooses where to show it and reports what the person can see and interact with. The plugin decides which work to continue, pause or refresh. A command, a notification and a toolbar action that ask for Git all address the same view. The right dock is the first place that can show one.

Consider a person who has expanded three folders in Files, scrolled to a file and opened it. They move Files to a window, switch workspaces and come back. Moving Files hides the panel and keeps the tree active in the window. Leaving the workspace closes its window and retains the tree's navigation in memory. Returning and opening Files restores that navigation against the current filesystem. Removing the workspace ends that instance permanently.

## Who owns what

| Owner | Decision or responsibility |
| --- | --- |
| Plugin activation | Register contributions, own services, commands, settings and independent operations. Disabling or restarting ends this activation. |
| Host registration | Validate the manifest and capabilities, mint a fresh registration identity, track cleanup through `Disposable`. Registration publishes metadata without starting each view. |
| Plugin view instance | Own the working state for one workspace lifetime and registration. Decide what to observe and how to reconcile changes. The host retains the instance for as long as both owners exist. |
| `src/presentation` | Resolve intents into one description of the selected view, its location, visibility, size and input eligibility. Derive tab highlights, toolbar state and pane occlusion from it. |
| `src/app` and components | Connect the registry, deliver changes, perform focus and DOM effects. Components render the description and send intents. |
| Rust features | Own native resources and PTY routing. Put new rules for native window ownership and loss in the window feature. Keep Tauri commands and WebKit callbacks in `src-tauri` as adapters. |

The lifecycle machine remains the only route for agent, team, workspace and worktree lifecycle changes. Hiding or removing a view cannot stop an agent. The existing [design rules](design.md) apply to the new contract.

## One view, several lifetimes

The public address is `(pluginId, viewId)`. Resolve it against a specific `workspace.instance` and the current registration. A registration gets a new identity even when a restarted plugin registers the same name. The host creates at most one logical instance for this tuple, on first actual display. Rendering a tab label, passing over the edge before the dwell timer fires or opening Files does not construct Git.

| Event | Instance and work |
| --- | --- |
| First display | Create the instance with current workspace facts and initial visibility. Attach the UI. |
| Switch tab or hide panel | Revoke input for the outgoing view, dismiss its transient menus and publish hidden once. Keep its working state. |
| Move panel to window or back | Reuse the instance. Commit the new location after the destination is ready. Deliver one change of location with no intermediate hidden event. |
| Change workspace | Hide the old view, close its child window and keep its lightweight state for this session. A renderer may detach. Restore only within the same workspace instance. |
| Lose a child window | Discard only that opening. Restore the previous pin choice. If unpinned, leave the panel closed until requested. |
| Remove workspace, unregister a view, disable, restart or uninstall | Revoke input and invalidate the instance first. Release host handles, close its window and call its cleanup once. Forget its in-memory state. Restart creates a new registration. |

A hidden view can have a mounted renderer. A detached renderer can have a live instance. The UI should survive either route. Store selection, expansion, scroll anchors and drafts in the plugin's instance when needed. Keep durable preferences in the existing scoped storage. Avoid retaining a second DOM tree, a full directory listing or diff per inactive workspace just to restore navigation. After an application restart the dock starts closed. Draft recovery across application restarts is outside this contract.

## Plugin API

Use `contributes.views`, `ctx.ui.registerView` and `viewId` for notification targets. Keep the existing contribution registry, activation, host cleanup and independent overlays. The plugin API describes supported presentation capabilities. A view can opt into a separate window if its content can move between documents. The API exposes no native window handle. Keep the existing distinction between trusted built-ins and sandboxed external code.

The [built-in view contract](../../packages/plugin-api/src/context/ui.ts) has the following shape. The instance is a plugin-owned object. Its state stays inside the plugin.

```ts
interface VisibleView {
  place: "panel" | "window";
  interactive: boolean;
  workspace: WorkspaceSnapshot;
  selectedPaneId: string | null;
  openTeamId?: string | null;
}

type ViewFacts = VisibleView | { place: "hidden" };

interface ViewInstance extends Disposable {
  update(facts: ViewFacts): void;
  Component: ComponentType;
}

interface ViewContribution {
  id: string;
  label: string;
  detachable?: boolean;
  create(initial: VisibleView, host?: { onOpenPreview(): void }): ViewInstance;
}
```

The host calls `create` outside React render on the first visible assignment. A view can start behind a modal with `interactive: false`. The component identity is stable for the instance. Deliver the latest selection and root before the first read on resume. During display send updates only for changes to the view facts. Keep unrelated agent status updates out of the rendering path. Hidden views receive no stream of workspace snapshots. A background operation that needs updates uses the plugin's own authorized event subscriptions.

From revision 107, `openTeamId` identifies the team open on the stage, even when it has no agents or selected pane. It is `null` at the team cards. Older hosts omit the field. The host still determines service access through its existing grants.

The plugin can connect its component to its instance through a local store. Keep that store free of DOM nodes. Keep subscriptions to shared resources in the plugin. Rendering a hidden instance must never rebuild the tree or group Git rows in response to host activity. React's Activity boundary is optional. Its effect cleanup and reattachment can reset a tree or release a terminal view. It also permits renders with new props.

The host reports facts, including visibility while a modal blocks interaction. It does not issue a blanket sleep command. The plugin can retain a shared resource for another consumer, such as a resident diff. Hidden input is revoked by the host even if a plugin ignores the update. A plugin exception is confined to its contribution. A failed initialization must release any partial registrations and leave the other tools usable.

Every asynchronous result belongs to a particular owner and request. Invalidate outstanding reads before cleanup, including error paths. A late answer may neither publish into a replacement nor arm a new watcher. Dispose handles returned after their owner went away. Host cleanup remains effective if plugin cleanup throws.

For `services.fs.watch` and `services.git.watch`, each handle needs its own grant even when several subscribers share an OS watch. Await `ready` to detect refusal. A workspace change can revoke access after a successful start. During a recheck the host holds back notifications and coalesces them into one refresh if access survives. A refused handle stays silent. Dispose it and subscribe again when opening an available directory. The built-in Git view separately follows its checkout through `waitForChange`.

### File previews

Revision 102 added the optional [`services.fs.preview(path, signal)`](../../packages/plugin-api/src/context/services.ts). The [capability gate](../../src/plugins/capabilities/gate.ts) exposes it only to built-ins that declare `fs`. PDF pages require 103. Even with `everywhere`, the file must belong to a live workspace or worktree. The host refuses symlink traversal. Never retry a refused preview through `readFile`.

The host reads up to 1 MiB and [checks image and PDF signatures](../../crates/file-preview/impl/src/domain/mod.rs) before decoding text. Add a format to [`viewerFor`](../../plugins/files/src/domain/preview.ts) and render it in the existing [Files viewer](../../plugins/files/src/components/FileViewer.tsx). Only text uses the path to choose a mode. Extend the versioned API when adding a new native render mode.

| Input | Initial view and controls |
| --- | --- |
| Text | Source in `CodeView`. Markdown opens rendered with a switch to source. |
| HTML | Source. Only a complete file offers Preview through `render("html", signal)`. |
| PNG, JPEG, GIF, WebP | `render("image", signal)` returns one static PNG. Fit, zoom or pan. Input up to 8 MiB. |
| PDF on macOS | [Request one page](../../plugins/files/src/components/PdfView.tsx) with `render({ pdf: { page, width } }, signal)`. Start at page 1, fit to width. Request [128–4096 physical pixels](../../crates/file-preview/impl/src/domain/pdf.rs) across. The raster can be smaller. Input up to 32 MiB. |
| Other binary | File size and an option to open externally. |

Both raster modes cap output at eight million pixels. For HTML the host [rebuilds the page](../../crates/file-preview/impl/src/domain/page.rs) with a restrictive content security policy. [Relative resources](../../crates/file-preview/impl/src/infrastructure/resources.rs) stay under the same root. CSS URLs resolve against their stylesheet. HTML and CSS share 1 MiB and 24 resource attempts. Images become PNG data URLs. The [sandboxed frame](../../plugins/files/src/components/Rendered.tsx) allows no scripts, host calls, navigation or network access.

Each open returns `file`, `kind` and a `render` function. The [native reader](../../crates/file-preview/impl/src/infrastructure/mod.rs) rechecks the file version and root attachment on each render. Reopen on `changed`. [Cancel](../../plugins/files/src/components/useDocument.ts) on close or reopen, even at the same path. Abort obsolete renders on mode or page changes and ignore late answers. [Context revocation](../../src/plugins/host/context.ts) cancels outstanding requests.

Git can reuse presentation. When [browsing a commit](#browsing-a-commit), read the blob through `gitOperations.file`. Never substitute checkout files or resources.

See the [viewer tests](../../plugins/files/src/components/FileViewer.test.tsx), [host integration tests](../../integration/filePreview.host.test.ts) and [native read tests](../../crates/file-preview/impl/src/infrastructure/tests.rs).

### Local Git diffs

`services.git.diffFile` and `services.git.changedFiles` use the same [filter checks](../../crates/keepdeck-git/src/guard.rs) for working files, staged patches (`--cached`) and comparisons between two revisions. A comparison can fail even when the file has no filter. The host needs a complete list of configured drivers so it can disable them for the Git process. External diff and text conversion programs are disabled. A patch that needs a missing blob fails without fetching it.

The oldest version tested here is Apple Git 2.39.5. Git 2.98.0 also passed the [local read tests](../../crates/keepdeck-git/tests/local_reads.rs). The host checks capabilities at runtime. Git must report a key supplied through `GIT_CONFIG_COUNT` in the `command` scope of `git config --show-scope`. A failed probe or missing key rejects the read.

The probe follows Git configuration includes. Its output may contain at most 16 KiB of filter key names, scopes and separators, including the probe key. Repeated keys count toward this byte limit. The host can override at most 128 distinct drivers with a `clean` or `process` setting. Exceeding either limit rejects the read before Git runs the diff.

### External plugins

A package has three kinds of entry point at its root.

| File | Purpose |
| --- | --- |
| `manifest.json` | Set `"minApiVersion": 100` and declare each view under `contributes.views` with its local `id` and `label`. |
| `main.js` | Bundle the logic with `@keepdeck/plugin-guest`. Call `bootstrapPluginRealm(plugin)` at module scope. Every package needs this entry, including one with no views. |
| `<view.id>.html` | Supply one document per declared view. For example, the view `logs` loads `logs.html`. Its bundled script calls `bootstrapPluginView({ init, update })` before the document’s load event. |

The [host](../../src/plugins/external/realmPlugin.ts) registers these views from the manifest. Calling `ctx.ui.registerView` from external logic throws. External views stay in the main window. The host applies the plugin’s origin, CSP and sandbox to the frame. Hiding a document alone cannot stop its scripts. Pause view-owned work when `facts.place === "hidden"` and use `facts.interactive` to gate user actions when visible.

The [logic bridge](../../packages/plugin-guest/src/connect.ts) and the [view channel](../../packages/plugin-guest/src/view.ts) have separate lifetimes.

1. Discovery checks compatibility before loading code. The parent passes the hidden logic frame an RPC port with `kd-connect`. The guest sends `ready` with its bridge revision. The host replies with `init`, its bridge revision and the manifest. The guest checks the wire format and manifest compatibility before activation and reports `activated` or `failed`.
2. On each view load the host sends a `kd-view` challenge to the expected origin. The [view host](../../src/plugins/external/externalView.tsx) checks the source, origin, URL, nonce and revision before accepting the document’s new port. This port carries only view facts and state. The privileged RPC port stays with the logic frame.
3. `init(facts, state, save)` receives the latest facts and the previous JSON snapshot, initially `null`. Call `save(snapshot)` when working state changes. The logic frame retains the snapshot for that registration and workspace instance. `update(facts)` reports subsequent changes. Replacing the document closes its channel. Disposing the instance ends its saved state.

Run `node scripts/pack-plugin.mjs <plugin-dir> -o <out.kdplugin>` from the repository root. The [packer](../../scripts/pack-plugin.mjs) validates the tree and writes a stored ZIP with a generated `container.json`. Container format 1 is independent of the plugin API revision. Leave `container.json` and `SIGNATURE` out of the input tree.

## Git checkout selection

The host always loads the required built-in Git plugin. Once activation succeeds, only that instance can use [`services.gitOperations`](../../packages/plugin-api/src/context/gitOperations.ts). The external bridge exposes no such service. The main page is trusted to keep its activation key private.

Call `discover(workspace, teamId?, signal?)` to select a directory. The host resolves the workspace instance and assignment revisions. Rust checks the [live directories](../../crates/lifecycle/impl/src/domain/machine/roots.rs) before and after the read. A team must have its own live attachment. Omitting the team selects the workspace folder. Each discovery replaces the preceding selection for the activation, including when a later request reaches Rust first.

Discovery reads HEAD locally. It cannot fetch promised objects or prompt for credentials. If Git cannot resolve the current commit locally, `discover` returns `headUnavailable`. Keep the working directory available for manual refresh after repair. An unborn branch still opens normally. A detected checkout replacement or branch switch during discovery returns `changed`.

| Observation | What the client can infer |
| --- | --- |
| `extent: "folder"` | Only the selected subtree is in scope. Keep file operations relative to it. Do not offer repository-wide history or writes from this selection. |
| `extent: "checkout"` | The selection is the checkout root. Other worktrees still require their own selection. |
| `checkoutId` | Opaque journal identity for the root and its private and shared Git directories. Restore drafts and Activity only after a fresh discovery matches the same workspace selection and identity. Without it, keep that state local to this opening. Always request new permissions. |
| `linked: true` | The private Git directory and shared repository differ. HEAD and the index belong to the selected worktree. |
| `head.kind` | An unborn branch has a name, a checked-out branch has a name and a commit, and a detached checkout has only a commit. |

A `GitName` is a string for UTF-8 names or `{ bytes: number[] }` for other names. Keep the original value alongside any display label. Different byte sequences may look identical after decoding.

Call `snapshot(scope)` for a fresh observation. It returns HEAD, changes relative to the selection, and a process-local version. Each change includes the separate index and working-tree codes. Renames retain the old path. Unmerged entries carry the base, ours and theirs stages. For a checkout, `repository` includes the upstream, divergence when known, local and remote-tracking refs, tags, and operation markers. For a subfolder it is null.

Status reads track changes to the recorded submodule commit without scanning nested working files. When `submodulesUnchecked` is true, the snapshot cannot establish whether those files are clean, even if `changes` is empty. Show that limitation alongside the file list. The older `services.git.status` contract cannot represent incomplete coverage and rejects these results.

Status and index preparation disable the external clean and process filters found in the effective Git configuration. A configured driver can remain unused. If a comparison requires a disabled filter, the read fails. Keep the error visible and leave the selection available for refresh.

Conflicts can persist without an operation marker. Staging a resolution can clear conflicts while an operation is still stopped. Never select a continuation from an ambiguous or incomplete operation.

For a rebase, `operation.onto` is the new base and `operation.head` is the commit being replayed. Either can be unknown. Read both on each snapshot since HEAD may already include earlier steps.

`repository.resolved` lists paths with matching resolution evidence in the index for this operation. This can include automatic resolutions. Keeping our version may leave no staged diff. Git can also discard resolution evidence, so the list can be incomplete. Count unresolved files using the unmerged rows in `changes`. Never infer completion from the list of resolutions.

Within one scope, compare `repository.graphVersion` to detect changes to HEAD, visible refs, the recorded creation point or the shallow history boundary. Editing and staging files leave this token stable. Discard it when changing scopes.

Revision 107 adds optional `repository.creation` for the managed branch in the worktree that recorded it. Its `oid` pins the commit used at creation. Its `branch` is the full local name of the base branch when available, otherwise null. That branch may have moved. The private records stay out of `repository.refs` and the graph's starting points.

`GitReference.tagDate` gives the tagger time of an annotated tag or the committer time of a lightweight tag’s target commit in Unix seconds. It is absent for branches, unavailable dates and older hosts. Sorting tags needs only the snapshot.

### Updating the index

Only the required built-in Git view has access to `changeIndex`. Call it synchronously in the click handler of a native button with `data-git-index="stage"` or `data-git-index="unstage"`. Pass the original mouse event (including a keyboard-generated click), an abort signal and a callback for the start of publication. A synthetic event, a reused click, a folder scope or a superseded selection cannot authorize a change. The trusted main page checks the click. No external plugin, command or MCP handler receives this port.

Use `snapshot.version` and `{ kind: "files", indices }` with the original positions in `snapshot.changes` for exactly the requested group. Stage takes the working side, Unstage takes the index side. A rename affects both names on that side. A copy affects only the destination. A partial selection never expands to the rest of the checkout. The operation leaves working files alone.

For a partial edit pass `{ kind: "lines", index, comparison, ranges }`. Use the original object returned by the latest `compareLocal` on this scope. Stage uses the working view. Unstage uses the staged view. The host sends the comparison attempt and coordinates to Rust. File content and paths come from the accepted comparison, shared until it is replaced or the scope or snapshot changes.

Each range has a zero-based `edit` in `comparison.edits`, a `side` of `before` or `after`, and offsets `[start, end)` within that side of the edit. Ranges must be nonempty and disjoint. A hunk selects both sides of successive edits separated by at most six unchanged lines. Expanding context does not change it. Stage removes selected old lines and inserts selected new ones. Unstage restores selected old lines and drops selected new ones. Old lines precede new lines within a replacement. Selecting just one side can therefore insert or delete lines independently.

Only tracked text modifications with the same regular file mode and path throughout are eligible. Each side and the result must fit in 1 MiB. A selection that would join an unterminated line to another line fails. Stage also rejects conversions that would change the displayed bytes. On a stale comparison keep the original selection for review and require a new click. Never reuse positions on different content or fall back to the entire file.

A group is accepted or rejected as a whole. An `indexTooLarge` result means the request exceeded a limit, such as 4,096 paths, 16 MiB of working files for Stage or a 64 MiB index. A rename can contribute two paths. Let the user choose a smaller group when possible. An `indexUnsupported` result covers cases such as a selected gitlink or a file with a filter attribute. Refreshing alone cannot remove either restriction.

The click authorizes an index edit only. KeepDeck disables the filesystem monitor and redirects file-based hooks for local Git commands. Index edits also disable configured hooks when writing the temporary index and verifying HEAD. A configuration that exceeds the inspection limit blocks the edit. The service reads driver and hook names before launching Git. A concurrent change to configuration can introduce a new name between those steps, so these checks assume stable configuration.

Rust resolves the byte paths from its own snapshot and builds a temporary index. The latest candidate is valid for up to one minute in this selection. Closing the scope discards any unconfirmed plan. Before publishing, the service obtains a lifecycle hold and checks the checkout, HEAD, index and inputs under Git locks. A second request with the same plan ID can report progress or the previous result. It cannot apply the plan twice.

Abort during preparation to prevent publication. After publication starts the operation owns cleanup even if the view closes. Refresh the snapshot on completion. If the result is `unknown`, inspect the refreshed index before deciding whether another action is needed. KeepDeck never retries a write on reopen.

The service records publication in `git-index.json` in the KeepDeck settings folder. It saves the original index fingerprint and checkout context before applying a plan, then the prepared fingerprint before replacing the index. Only a recorded completion confirms success or failure. The journal holds at most 128 entries and 128 KiB across checkouts. A confirmed write supersedes interrupted attempts of its own kind for that checkout. Staging files cannot settle an interrupted commit. Only finished entries are evicted. If the journal is unreadable or full of unresolved entries, publication stops before replacement. Browsing remains available.

Opening a full checkout can return `GitScope.recovery`. For an interrupted plan, the service compares HEAD, the Git operation and the index at open. A match with the original or prepared bytes cannot identify the writer. A different checkout at the same path or a linked worktree has a separate identity. Recovery leaves Git locks alone. The `publishing` callback receives the plan ID so Activity can reconcile a late reply with the same receipt.

For a commit, the host assigns a fresh receipt ID to each activation. Before updating the ref the service saves the expected commit and tree IDs, fingerprints of both HEAD contexts and a fingerprint of the original index. A write to the ref leaves the real index in place. A recovered `commit` receipt reports the observed HEAD context and index separately after an interruption. Only a recorded completion confirms the outcome. Refresh can repeat the observation without publishing. Activity uses the host's receipt ID to combine the live reply with a recovered result.

The Git panel shows progress and the last result in Activity. The view keeps at most 50 results in memory across its working directories. It shows only the current directory’s entries and clears them on disposal. A receipt contains a timestamp, action, outcome and either a file or line count or commit details. Keep filenames, draft text, command output and credentials out of receipts.

### Comparing local changes

Call `commitRequirements(scope)` on a full checkout to inspect commit hooks and signing while drafting a staged commit. The result contains only `hooks` and `signing`. If Git cannot establish the requirements, the draft stays editable and the user can retry. A check never runs a hook, contacts a signing service or requests credentials. Its result describes that checkout at the time of the check. It cannot authorize publication. The writer verifies the requirements again before acting.

Call `commit(scope, version, message, click)` during a native click on the Commit button. The host consumes the activation once. Direct Commit and the optional preview both use the same checkout snapshot and publish only its staged tree. A stale snapshot, unsupported hook or signing policy, conflict, special operation or invalid message prevents publication. A successful response identifies the new commit. If the reply is lost, inspect the refreshed history before deciding whether to try again. Never replay a Commit automatically.

Call `compareLocal(scope, snapshot.version, index, view)` with the original zero-based index in `snapshot.changes`, including for folder selections. Retain the index when filtering or sorting. A deletion from the index and an untracked file can share a path.

- `{ kind: "staged" }` compares HEAD with the index.
- `{ kind: "working" }` compares the index with the working file.
- `{ kind: "conflict", before: "ours", after: "theirs" }` compares two distinct sides of an unmerged row. Choose from `base`, `ours`, `theirs` and `working`.

A missing side is null. An empty file has empty text. Each present side carries its own path, mode when known, object ID for stored versions and content. Files over 1 MiB return a size. Binary data, symlinks and gitlinks have distinct markers. A newer comparison supersedes the pending one. On `stale`, check the selection and refresh the snapshot before selecting a row again.

For a conflicted row in a full checkout, `conflict(scope, version, index)` returns the exact working text, three-way blocks from the index and a single-use token. The working text can already contain partial resolutions. Block numbers from the index do not identify editable ranges in that text. Stage 2 is ours and stage 3 is theirs. During rebase these mean the rebased history and the commit being replayed.

Call `saveResolution(scope, version, index, token, text, click)` from the Save button with `data-git-resolution=""` during its native click. Saving replaces only the working file after rechecking checkout, status, stages and bytes. It neither stages the file nor continues the operation. Read again before another save. On `unknown`, inspect the working file before retrying. Keep a draft separate if the file changed. Regular UTF-8 files with both sides present are supported, up to 1 MiB per side and result. On `resolutionUnsupported` or `resolutionTooLarge`, a comparison can still be available.

For a clean, attached checkout, call `planIntegration(scope, version, kind, target, reference)` with merge or rebase, a full commit ID from the graph and an optional full branch ref. The plan names both tips and lists incoming commits for a merge or fast-forward and commits to replay for a divergent rebase. The published flag warns that a replay may rewrite published history. It checks current remote-tracking refs and remembers commits displaced by KeepDeck Fetch in this repository, even when reflogs are disabled. A successful KeepDeck branch push protects the published history without advancing any tracking ref. If the reply is lost, KeepDeck treats commits reachable from the proposed tip as potentially published. A rejected push adds no evidence. External Git operations can remove evidence before KeepDeck sees it. If the bounded record fills, treat a replay with incomplete evidence as potentially published. Plans over 256 commits or 512 KiB of log output, shallow history and nonlinear replays are unsupported.

For a cherry-pick or revert of a merge, choose a parent explicitly. Pass its full commit ID as the seventh argument to `planIntegration`. Show the selected base before confirmation and request a new plan if it changes. KeepDeck checks the changed paths against ignored local files for that parent. Automatic directory rename detection is disabled for these single-commit operations.

Revision 104 preserves empty results in integration and conflict recovery receipts. When `empty` is true, the operation finished without creating a commit. Earlier receipts omit the field.

Revision 104 adds two worktree failure codes. On `worktreePathUnresolved`, check workspace and team paths for broken links, including archived workspaces. On `worktreeArchived`, restore the archived workspace before opening that folder.

For interactive rebase, pass a rewrite request as the sixth argument to `planIntegration`. Use a plan with null steps to read the original order. After any edit, preview the complete sequence again. A draft marked `needsMessage` stays editable and has no start grant. Replace an empty message, combine the commit or drop it and review the result. Confirm only the latest accepted plan. For a verified pause, review a `resume` request with the pause ID and base commit. Respect `canContinue` and `canAbort` on every refresh, even if the snapshot version stays the same. A blocked step means Git refused a change and the checkpoint stayed intact. Only abort is available.

If execution was interrupted, inspect the index, HEAD and branches and recover externally first. On a clean attached branch, a `recoverable` status supplies the interrupted receipt ID. Review an `acknowledge` request with that ID, the current HEAD as target and a null reference. Confirming this plan clears only the local reminder and checkpoint. The rebase outcome remains unknown. Keep all recovery actions disabled for an unverified stop.

For a local branch use `planBranch(scope, version, action, target, reference)`. Create and detach accept a commit ID, optionally pinned to a full reference. Switch, rename and delete require a local branch reference at that commit. Creating a branch leaves the checkout in place. Switching requires a clean checkout. KeepDeck reserves managed branch names and refuses changes to a team's checkout binding.

Call `remotes(scope)` to read configured remotes, including ones with no tracking refs. A null URL means the configuration cannot be shown safely. A null push URL inherits the fetch URL for supported configurations. `planRemote(scope, version, action)` previews local configuration changes and lists branches and tracking refs identified from explicit settings. A branch without an explicit remote can still push to the changed URL by default. Changing the fetch URL clears old tracking information before the new destination is published. Removing a remote never deletes branches on the server. These operations make no network requests.

For routine Fetch, Pull and Push, call `syncOptions(scope, snapshot.version, preferences)`. It reads local configuration without contacting a server. A new request replaces the previous offers, independently of manual previews. Each offer binds an opaque ID to a specific action, address, access method and destination. Use the single primary option for a shortcut. If none is primary, ask the person to choose. Show the sources and access methods before using the separate `fetchAll` ID. Store only preferences scoped to the checkout. An access choice belongs to the exact remote, address and direction. Keep IDs and credentials out of storage.

Put the ID on the button as `data-git-sync` and the operation as `data-git-sync-kind` (`fetch`, `pull`, `push` or `fetchAll`). Set `data-git-sync-access` for one destination and omit it for `fetchAll`. Pass the original click directly to `startSync(scope, snapshot.version, intentId, click)` during dispatch. A single click consumes the offer set. Use `cancelSync(scope, intentId)` to request cancellation and wait for the original result. Report successful downloads in `fetched`, the number of updated tracking refs in `updated`, and any subsequent `failure` separately. Check an unknown push outcome before any retry.

Each Fetch all or Pull write has its own recovery ID. Match its optional `sync.id` to the `receiptId` returned by `startSync` for the whole command. A completed fetch confirms the command only for the last source of Fetch all. For Pull, check the integration result. If the remaining steps made no writes and the live reply was lost, completion is unconfirmed. Older and single-write records use the recovery ID directly. Never replay a command to recover its result.

Pull binds the selected strategy and the current branch’s upstream to the offer. Changing the preferred Fetch remote leaves that upstream alone. A successful download with `updated: 0` can still advance the working branch. An `empty` result means the branch needed no integration. A `partial` result with `failure: "pullDiverged"` means the download succeeded and fast-forward only stopped before integrating. A partial result with `failure: "pullPublished"` means the automatic rebase stopped to protect potentially published history. Explain the result and let the user choose a different strategy with a fresh gesture. Never retry as a merge, rebase or force push automatically.

The quick Push action checks the destination and sends only a normal branch update. If the histories have diverged, it stops with `pushDiverged` before sending anything. Offer the reviewed flow below. `pushRejected` means an approved update was attempted and not accepted. A successful push leaves local tracking refs unchanged. Refresh them with a separate Fetch. Keep force with lease in the reviewed flow below.

For a reviewed branch push, tag publication or remote deletion, call `planContact(scope, version, name, "push", access, purpose)`. Show the push address and access method before `inspectContact(scope, token, click)`. Show the full reference and the old and requested object IDs before confirming the new token with `startPlan(scope, token, click)`. A lease requires the expected old object ID or absence for creation. Inspection rejects visible symbolic links involving the destination, ambiguous full names and conflicting case or Unicode spellings in any path component.

Use these operations only with servers that preserve exact names and keep branch and tag references direct. A server can omit symbolic links, advertise different names for reads and writes, or change a reference’s type between inspection and push. A dangling symbolic link can look like an absent name. A lease cannot distinguish a direct reference from a symbolic link to the same object. Writing through a hidden link can change or delete another branch or tag.

Report `completed` as server acceptance of the requested name. Git’s acknowledgement cannot prove the final spelling or target on disk. A missing or mismatched acknowledgement leaves the result unknown. Never resend automatically. Inspect the push destination again with fresh consent before retrying. This separate read can require credentials and can only show what the server currently advertises.

An ordinary integration plan with relation `current` needs no action. For the other plans, set `data-git-plan` to the returned token on the confirmation button. Pass its click to `startPlan(scope, token, click)`. A new preview supersedes the earlier one. The native writer consumes the grant once and checks the plan again under the repository lock. Branch and integration receipts record the original HEAD and target. A remote settings receipt contains only the operation kind, receipt ID, timestamp and status. If the result is unknown, check remote settings and tracking refs before retrying. The checkout can return an earlier interrupted operation in `earlierRecovery` alongside the latest receipt in `recovery`.

When restoring Activity, `stopped` identifies a recorded stop even if Git accepted the command. A recovered Continue or Skip receipt can include `head` when the stop matched the preceding step in the same checkout. Display this original commit in full and offer navigation only when the current graph provides that commit or a reference to it. Never infer it from another receipt or the current HEAD.

Refresh after every outcome. A conflict hands control to the stopped operation. If the result is unknown, inspect the refs, files and operation before taking any further action.

Use `applyConflict(scope, version, action, token, click)` to confirm one action on the latest full checkout. For `{ kind: "resolve", index, choice }`, pass the token from the text editor or null for a whole-file choice without a text read. The original snapshot index identifies the path. Working stages the file on disk. Ours and theirs replace the file and stage that version. A submodule choice only updates its gitlink. Deletion requires the separate delete choice.

For continue, skip and abort, pass an action with that kind and a null token. Skip is for rebases only. The native confirmation button uses `data-git-conflict` with the action kind or the choice and index joined by a hyphen. The host checks the gesture once and assigns the receipt ID. Refresh after every reply. A conflict result means Git reached the next stop. An unknown result requires inspecting the operation, files and refs. Opening the checkout reads the last receipt without replaying a command.

Both `compareLocal` and `compareCommit` return ordered `edits` without context lines. Each edit replaces `removed` lines starting at `before` with `added` lines starting at `after`. Both positions are zero-based. A missing side counts as empty. LF, CRLF and a missing final newline are distinct. A final newline ends the last line.

An empty array means the texts match. `edits` is null if either side has a non-text marker, the two texts exceed 50,000 lines in total, or the result exceeds 4,096 edits. The file versions remain available.

### Reading history

After a checkout snapshot, call `graph(scope, repository.graphVersion)`. The host walks the snapshot's HEAD, local and remote-tracking branches and tags together in topological order. It reads original commit objects, ignoring replacement refs. Each row has a full object ID, ordered parent IDs, author, Unix timestamp in seconds and subject. Check the truncation flags before using the displayed text.

Pass the returned `next` once as the third argument to continue. Only `next === null` signals the end. A page may contain fewer than 128 rows because of the byte limit. Omitting the argument restarts the walk, even for the same graph version. Each scope has one unfiltered history walk. A continuation expires after 60 seconds of inactivity.

On `stale`, discard the obsolete response. If the view still needs that history, refresh the snapshot and restart from the current version. A failed history read with `unavailable` also permits a fresh walk. Both leave the working tree and subscription usable. On `changed` or `revoked`, rediscover the selection. Folder selections cannot read checkout history.

### Counting branch divergence

Call `branchSummary(scope, repository.graphVersion, target)` with the current HEAD commit ID in `target.head`. For `target.base`, pass `{ kind: "ref", name, oid }` with the exact local or remote-tracking branch name and ID from the same snapshot. To use a pinned commit such as `repository.creation.oid`, pass `{ kind: "commit", oid }` with the full lowercase ID. The plugin chooses the base. The host computes the summary from local objects only.

The result echoes the scope, graph version and target. `headOnly` counts commits in `base..head` and `baseOnly` counts commits in `head..base`, including merges. Only `mergeBase.kind === "unique"` supplies a common ancestor ID. Preserve the distinction between `none` and `multiple`. When `shallow` is true, counts and common ancestors describe only the available history.

A new summary supersedes the previous summary without consuming a history, search or comparison cursor. Drop late results when the graph version changes or the view releases its scope.

### Searching history

Call `search(scope, repository.graphVersion, query, next?)` to search the same tips independently of the visible pages. Use `{ kind: "text", text }` for a case-insensitive literal match in the recorded author name, email or full commit message, including text beyond the displayed fields. A query of four or more hexadecimal digits also matches a commit ID prefix up to the repository’s full ID length. Each matching commit appears once in topological order. Supply 1–4096 UTF-8 bytes without CR, LF or NUL.

The narrower queries remain available. Choose `{ kind: "message", text }` for the commit message, `{ kind: "author", text }` for author name or email, or `{ kind: "sha", text }` for a hexadecimal ID prefix. Use `{ kind: "path", path }` with a literal checkout-relative `GitName` for path history. This follows the path across merges without following renames. Results retain original parents, which may be absent from the matches.

Use `{ kind: "tip", oid }` to open a branch or tag outside the loaded pages. Use `GitReference.commit` for the graph badge and navigation, including nested tags. It is null for a tag without a known local commit. Keep `GitReference.oid` for the direct object ID, such as when copying the ID of an annotated tag. Only the current HEAD and commit targets from this snapshot are valid starting points. Tags on trees or blobs stay visible in the sidebar without a graph destination. A SHA search still matches commit IDs only.

Use `{ kind: "tagRange", to, from }` to list commits reachable from `to` after excluding those reachable from the starting tag. Each tag needs the exact `refs/tags/` name and direct `oid` from the snapshot. Set `from` to `{ kind: "tag", tag }` for an explicit start or `{ kind: "start" }` to include all history reachable from `to`.

With `{ kind: "auto" }`, the host follows all parents and picks the tagged ancestor with the fewest edges from the target commit. Ties use the full tag name in byte order. Other names for the target commit are skipped. The first page carries the confirmed `tagRange` even for an empty result. Its `from` is null when the walk includes all reachable history. Repeat the original query for the next page. If either endpoint moves, refresh the snapshot and restart.

To open the commits counted by `headOnly`, call `search` with `{ kind: "branchRange", target, filter: null }` using the same target as [the branch summary](#counting-branch-divergence). A nonempty `filter` applies the text search rules within `base..head`. Opening this range replaces the current search and leaves unfiltered history available.

Repeat the query with its single-use continuation. A new search or `{ kind: "clear" }` without a continuation cancels the last search. Clearing returns an empty page. The same 60-second inactivity limit and graph version rules apply to both walks.

### Browsing a commit

Call `tree(scope, repository.graphVersion, { commit, path })` on a checkout. Use a full commit ID or the full ID of a tag that resolves to a commit. An empty path selects the root. To descend, pass the directory entry's original `GitName`. Each page identifies the resolved commit and tree. Entries carry checkout-relative paths, modes, object IDs, kinds and blob sizes when available locally. A partial clone may return null sizes for one entry or the entire directory. Browsing does not download missing blobs. A gitlink has kind `commit` and belongs to a different repository.

Continue the same directory with its `next` token as the fourth argument. A new directory replaces only the previous directory walk. History keeps its own continuation. Both walks expire independently after 60 seconds of inactivity. Restart them on a new graph version. Each directory page holds at most 128 entries. A level exceeding 16 MiB of raw listing returns `unavailable` so a partial listing cannot appear complete.

Call `file(scope, repository.graphVersion, commit, path)` with the original path of an entry to read that file independently of the directory cursor. The host resolves the literal path in the commit and reads the resulting version under the same size and file type limits as local comparisons. A missing blob returns `unavailable`. The host never follows a link into the working tree or a submodule.

### Comparing a commit

Call `changes(scope, repository.graphVersion, { commit, parent })` with full commit IDs. Select an actual parent for a merge. Use null only for a root commit. A shallow boundary can hide parents from the graph, so a failed read there does not imply the commit added every file.

Continue with the same range and the page's `next` as the fourth argument. A page contains up to 128 changes. This cursor is independent of history and directory browsing. Each row has an absolute zero-based `index`, a kind, any similarity score and both available sides. The host keeps one comparison table for the selection. It rejects a comparison above 8,192 changes or 8 MiB of raw Git output instead of presenting incomplete results.

Call `compareCommit(scope, repository.graphVersion, page.selection, row.index)` for the two file versions. Previous pages remain readable after loading the last page or after 60 seconds of cursor inactivity. Opening another range or changing the graph version invalidates the selection. A new `file` or `compareCommit` supersedes the pending historical file read.

Git checks modified sources when detecting copies. A copy from an unchanged file may appear as an addition. If similarity detection fails, the host retries without rename detection. A rename may then appear as a deletion and an addition. Neither read fetches missing blobs.

### Refreshing a selection

The reader compares two observations. The version covers visible index entries, worktree metadata and the returned repository state. Use it for display invalidation only. It is not a content digest, a lock or authority to write. A busy response means another read is pending. On other failures rediscover before retrying.

Observation starts when the checkout opens. While the view is visible, take a snapshot, await `waitForChange(scope)`, then read again on `"changed"`. There is one outstanding read and one outstanding wait at most. A burst is grouped over 100 ms. A change during a read stays pending for the next wait. Only the signal crosses IPC, without a path. On `"lost"`, stop waiting and rediscover or refresh manually. Refresh when the window displaying the view regains focus. A rename above the watched directory can escape the watcher.

While discovery is pending, abort its optional `AbortSignal` when the view hides or changes targets. The host can retire this request before a scope exists. Aborting an older request leaves a newer selection alone. Once discovery succeeds, call `close(scope)` when the view lets go of its selection. It releases the subscription and revokes pending requests. Closing an earlier scope leaves the current one alone.

The handle can survive a new commit. A directory replacement, loss of a live attachment or plugin restart invalidates it. Discard invalid handles and discover the target again. These operations grant no write permission. Verification around a read cannot exclude a concurrent external write.

## The right dock

The [dock presentation](../../src/presentation/dock.ts) resolves the selected view and its location. Keep pin and selected view per workspace for this session. Hover and expansion are transient. A request to reveal a view is idempotent. Only the selected view may be shown, in one place at a time. A resident overlay has a separate lifetime and may cover it. Validate the destination before disturbing the current view.

| Intent | Result |
| --- | --- |
| Dwell on the edge or Tools icon | Preview the selected view without taking terminal focus. Leaving dismisses after the grace period unless editing or using a view-owned menu. |
| Pin or unpin | Change the pin choice only. Unpin hands the current panel back to hover. |
| Expand or restore | Change width only. Preserve the pin choice. |
| Reveal by command or notification | Resolve the exact workspace and view first. Leave the current tool alone on failure. For the same visible view, focus it where it is. For a different view, hide the old one and close its window before showing the requested panel. Keep the pin choice. Use the same dismissal rule as Panel. |
| Window | Move the current eligible view to the child. Keep the panel usable on failure. |
| Panel | Return the same view visibly to the panel. Keep its previous pin choice. If unpinned, wait for the first entry and subsequent exit, an outside press or dismissal before hiding. |
| Close panel | Clear the pin and expansion, dismiss owned portals and revoke input. Keep the logical instance. A stationary pointer must leave and return before a new hover. |

When a tool window is open, a hover cannot take it away. An explicit Tools press returns the view to the panel. Keep only the latest requested destination while an old window is closing. A delayed Panel action from a superseded window cannot displace the new tool. If the close is refused, leave the original view active and report the failure.

A tool window holds one DOM view. Use the same React subtree and a stable portal container. Keep the main webview as the sole owner of the app runtime and terminal claim. Each opening has its own identity correlated with the initiating request. Looking up the current window after an asynchronous request alone cannot establish that identity. On cancellation before the native answer, destroy only the opening that the late answer belongs to. Ignore stale close events. Route menu shortcuts by the focused native window. In the child, ⌘W closes the child and agent commands cannot reach the deck.

The dock overlays the stage. Its geometry affects clipping and hit testing only. An agent's first size and subsequent layouts use the full stage area, even in a hidden workspace. A fully covered tile releases keyboard input, including its find field. Visible neighboring tiles stay interactive. Restore focus only if the previous owner is visible and nobody else took focus. Keep the marker's painted width independent of its hover target and protect selection in the last terminal columns.

## First consumers

| Plugin | Working state to keep | What the plugin does when its view is hidden |
| --- | --- | --- |
| Files | Root, expanded paths, cursor and scroll anchor | Stop view-owned watches and timers. On return watch and reconcile expanded paths in the current root. If a selected file vanished, use the nearest surviving parent. Distinguish a read failure from a deleted path. |
| Git | Working directory, folded groups, sidebar visibility, draft and selected commit ID | Close the scope, release watches, drop the diff and discard active history walks. Rediscover the directory when the view returns. |
| Run | Command draft, selected run, terminal scroll and selection | Revoke input and retain the terminal view identity. Keep the run and its log alive. On return a running log accepts input when focused. |
| Terminal | Shells, selected session, starting folder and expanded layout | Detach the renderer and keep the shell running. Cancel pending focus and close confirmation. Restore input when interactive without taking focus. |
| Voice | Device choice, settings and log position | Pause view-only meters and listeners. Hotkeys, recording, downloads and the listening indicator follow their own lifetimes. |

Run and Terminal use the main terminal surface. A [retention owner](../../src/app/terminalRetention.ts) keeps the native `ViewId` for a workspace view and terminal session when the log hides or its renderer unmounts. The [surface](../../src/app/terminalSurface.ts) disconnects DOM handlers immediately. Omitting the view from the next layout hides it. Closing the terminal or disposing its owner sends `Gone`. Restoring a Run log uses the existing process without taking keyboard focus. A running log accepts input when the view is interactive and focused. An exited log remains readable.

Files and Git may move to a window. The Files viewer can open as an independent overlay. The Git diff belongs to its view. Open context menus in the view's current document and dismiss them when it loses interactivity.

Git lists the working directories supplied by the workspace and its teams. A single click selects a navigation row. Enter or a double click opens a directory or shows the commit at a branch or tag. Opening a reference leaves the checkout unchanged. Copy actions use the host clipboard service with `clipboardWrite`.

The Git contribution shares a bounded first-page cache across views. It holds up to four pages, each with at most 128 rows and 65,536 UTF-16 code units of text including the target and version. A cached page is eligible for preview only after the new snapshot confirms both. Disposal evicts that view's page.

## Migration and evidence

### Version and data boundary

- Check compatibility in discovery, before contributions affect history stores, download migrations, permissions, asset loading or activation. Keep the final activation check. Apply the same predicate when building and packing. Diagnostics can read an incompatible package's identity without registering its contributions.
- Serve the exact external source selected at discovery. If a folder and archive share an ID, never combine a validated manifest with a different source's scripts. Fail closed on ambiguous or replaced sources. Verify the protocol revision when connecting the guest. The initial `ready` message arrives after script execution, too late to be the first check.
- Preserve settings, muted notifications, workspace plugin slots, grants and enablement on disk. Revalidate effective permissions against the selected v2 package before allowing use. Existing consent alone cannot authorize new capabilities. An incompatible package remains installed and inactive. Removing the old code path must never invoke uninstall or delete the user's data.
- Keep agent type, session identity and both OpenCode variants' shared history store. Retain the existing Voice download migration. A missing agent adapter leaves its record recoverable. Never silently substitute another CLI.

### Verification checklist

1. Check the [built-in manifests](../../scripts/pluginManifests.test.mjs), [external bridge](../../src/plugins/external/externalView.test.tsx) and [discovery and consent](../../src/app/pluginManager.test.ts) together. Check rejection of old bundles before any plugin code runs. Keep incompatible installations visible with a reason and preserve their data.
2. Exercise the [view owner](../../src/app/pluginViews.ts) and [presentation](../../src/presentation/dock.ts) through the dock, commands, notifications and native window callbacks. Prove a single instance across transfers, cancellation and repeated reveal. With Files in a window, reveal Git by notification. Verify the Files window closes, its view becomes hidden once and Git is the only visible tool. Repeat with the tools reversed and with the requested plugin missing. A failed reveal must preserve the window.
3. Exercise [Files and Git](../../integration/dockViews.host.test.tsx). After one hover and close, edit a tracked file in a temporary repository with no diff open. Verify no hidden status refresh, directory reads or list walks on agent updates. Open a diff and repeat. Verify the hidden view releases the diff and its scope. Resume after an edit, deletion and a delayed directory read. Repeat twice and check that watch and listener counts return to baseline.
4. Exercise [Run](../../integration/runLog.host.test.ts) and [Voice](../../plugins/voice/src/feature.test.tsx). Hide and restore a running log, then switch away from its workspace and back. Verify the same process, preserved log and selection, blocked input while hidden and typing after refocusing the live terminal. Check live hotkeys and downloads with the Voice view asleep. Verify the window and terminal behavior on macOS in isolation, including closing a dropdown by pressing a tree row moved from the main document.
5. Check all ten built-ins together. Verify that plugin IDs, permissions, [workspace slots](../../src/domain/deck/persist.test.ts), [settings](../../src/domain/settings/settingsHydrate.test.ts), credential references, agent sessions and stored records remain readable. Verify an upgrade with old data and no execution of v1 code. Review the integrated branch before shipping.

Each step receives independent review under [the project rules](../../AGENTS.md). Follow [the test guide](testing.md). The release contains only the v2 runtime.
