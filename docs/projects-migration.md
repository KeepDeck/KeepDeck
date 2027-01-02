# Moving from workspaces to projects

What KeepDeck called a workspace is now a **project**. A project still holds
folders, teams and agents. A **folder** is one directory of a project, not the
project itself.

Only the names changed. Existing projects keep their IDs (`ws-1` and so on),
new ones get IDs that start with `project-`. Treat an ID as opaque.

## Before you update

The update is one way. Back up first.

1. Quit KeepDeck.
2. Copy the whole profile before you install the new build:

   ```sh
   cp -a ~/.config/keepdeck ~/keepdeck-profile-before-projects
   ```

   The profile is `$XDG_CONFIG_HOME/keepdeck` if you set that variable. The
   target folder must not exist yet.

**Never start an older build on a profile that the new build has opened.** An
older build cannot read the new record of an unfinished operation, such as a
team or a worktree being removed, and deletes it when it starts.

To go back:

1. Quit KeepDeck and do not start the older build yet.
2. Move the updated profile aside and keep it.
3. Copy your backup to `~/.config/keepdeck`.
4. Install the older build and start it.

The restored profile is the one you copied. What you did after the update is
not in it, though worktrees and files made since then stay on disk. An MCP
server you signed in to may ask you to sign in again.

## If KeepDeck does not start

The first start rewrites the saved session history (`journal.jsonl`) once and
renames these directories in the profile:

| Before | After |
|---|---|
| `skills/library/ws` | `skills/library/project` |
| `mcp/library/ws` | `mcp/library/project` |
| `artifacts/ws` | `artifacts/project` |
| `plugin-workspaces` | `plugin-projects` |

If both names of a pair exist, or a rename or the history rewrite fails,
KeepDeck does not start. It merges and replaces nothing, and a failed step
leaves its original in place. The log in `~/.config/keepdeck/logs` gives the
cause and the paths.

Delete neither directory. Copy the whole profile first. Then, if both exist,
work out which one holds your data and move the other one out of the profile.

Scripts and settings of your own that name a path on the left need the new
path. KeepDeck does not rewrite files in your folders.

## Agents, scripts and commands

The old names are gone. There are no aliases.

| Before | After |
|---|---|
| `workspace.list`, `workspace.switch`, `workspace.update` | `project.list`, `project.switch`, `project.update` |
| the `workspace` argument | `project` |
| `workspaceId` in an answer | `projectId` |
| `"scope": "workspace"` for skills and MCP servers | `"scope": "project"` |

In an agent's MCP tool list the three commands are `project_list`,
`project_switch` and `project_update`. The values of `task.create` and
`task.transfer` are as before: `to: "project"` still means no team.

```text
before: workspace.switch {"workspace": "web"}   answers {"workspaceId": "ws-1"}
after:  project.switch   {"project": "web"}     answers {"projectId": "ws-1"}
```

### Permissions in your agent CLI

A permission rule names a tool, so a rule for `workspace_list`,
`workspace_switch` or `workspace_update` no longer matches. In Claude Code,
`mcp__keepdeck__workspace_list` is now `mcp__keepdeck__project_list`. Check
your deny and ask rules first: one that no longer matches no longer holds the
tool back.

### Voice commands

Say "project" («проект»). "Workspace" and «воркспейс» are no longer words of a
command: "switch to web", "switch to project web" and "open project web" work,
"open workspace web" does not.

## Plugins

Plugin API, minimum revision and external wire are all 114. KeepDeck does not
load a plugin built for an earlier revision. It stays installed but off until
you update it, and its stored data is not touched.

To update a plugin, set `"minApiVersion": 114`, rebuild it against the new
`@keepdeck/plugin-api` or `@keepdeck/plugin-guest` and rename what it uses:

| Revision 113 | Revision 114 |
|---|---|
| `WorkspaceRef`, `WorkspaceSnapshot` | `ProjectRef`, `ProjectSnapshot` |
| a `workspace` field that held one of them | `project` |
| `ctx.workspaces` | `ctx.projects` |
| `storage.workspace()` | `storage.project()` |
| `onWorkspaceClosed` | `onProjectClosed` |
| `expectedWorkspace` | `expectedProject` |
| `GitProjectWorktree.workspace` | `GitProjectWorktree.projectFolder` |
| `"scope": "workspace"` of `fs` and `git` | `"scope": "project"` |
| `workspace.*` commands | `project.*`, as above |

In the manifest:

```json
"minApiVersion": 113,
"capabilities": [
  { "kind": "git", "scope": "workspace" },
  { "kind": "commands", "execute": ["workspace.list"] }
]
```

becomes

```json
"minApiVersion": 114,
"capabilities": [
  { "kind": "git", "scope": "project" },
  { "kind": "commands", "execute": ["project.list"] }
]
```

In code:

```ts
// before
const store = ctx.storage.workspace(workspace);
ctx.events.onWorkspaceClosed(({ workspace }) => forget(workspace.id));

// after
const store = ctx.storage.project(project);
ctx.events.onProjectClosed(({ project }) => forget(project.id));
```

A plugin's directory for a project moved with the rename above. A plugin that
saved the old absolute path has to ask `ctx.projects.dir()` again.

The [revision history](../packages/plugin-api/src/manifest/version.ts) keeps
the old names in the entries before 114, which describe the API of their time.
