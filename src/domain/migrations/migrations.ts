import { isJsonRecord } from "@keepdeck/plugin-api";
import { keyList } from "../json";
import { sameDirectory } from "../deck/teams/claims";
/**
 * Schema revisions and migrations for every durable JSON document — the one
 * file to touch when a document's shape changes.
 *
 * Two numbers ride every file, answering two DIFFERENT questions:
 *
 * - `version` — the REVISION: which shape wrote the file. Every schema
 *   change bumps it, additive ones included.
 * - `minVersion` — the COMPATIBILITY FLOOR: the oldest revision that can
 *   safely read this shape. Additive changes leave it alone (old readers
 *   just ignore — and preserve — the new fields); only a change to a
 *   field's meaning or form raises it.
 *
 * A reader accepts any file whose `minVersion` is at or below its own
 * revision: older files climb the migration ladder, NEWER files are read
 * as-is (tolerant readers + extras preservation carry the unknown parts
 * through a save round-trip untouched). A floor above the reader's revision
 * parks the session — the one honest option left. This is what makes an
 * additive release safe to run side by side with an older build.
 *
 * Naming: one step per revision hop, `migrate<Doc>FromV<old>toV<new>`.
 * Additive hops are recorded no-ops — the ledger stays honest and a future
 * shape-changing step slots in beside them.
 */


type RawDoc = Record<string, unknown>;
type Migration = (doc: RawDoc) => RawDoc;

/** What reading a document's version markers yields. */
export type MigrationOutcome =
  | { kind: "ok"; doc: RawDoc }
  /** The file needs a reader newer than this build — park, don't touch. */
  | { kind: "incompatible"; version: number; minVersion: number }
  /** The file is older than the oldest revision this build reads — set it
   * aside and say why. */
  | { kind: "tooOld"; version: number }
  /** No usable version markers, or a hole in the ladder — quarantine. */
  | { kind: "unusable" };

/**
 * deck.json — revision ledger:
 *   1 — workspaces, panes, session bindings, provisioning intents.
 *   2 — + `Workspace.run` (launch presets & setup command).
 *   3 — + `minVersion` compatibility floor, unknown keys preserved.
 *   4 — + `Workspace.plugins` (per-plugin persisted state bag).
 *   5 — `Workspace.run` retired: its `setup` moves to the core
 *       `Workspace.setup` field (provisioning owns it, not a plugin), its
 *       `presets` move to `plugins["keepdeck.run"]`; `run` itself is dropped.
 *       (`Workspace.setup` has since been retired in turn — nothing runs it —
 *       and the key now rides along in `extras`. The hop below is unchanged:
 *       a ledger records what a document went through, not what the current
 *       build still reads.)
 *   6 — + `PaneProvisioning.base` (the picked base branch a Retry recreates
 *       the worktree from).
 *   7 — + `Pane.yolo` (the agent runs with permission prompts disabled).
 *   8 — + `Pane.remoteEndpoint` (the agent runs against a remote
 *       native-server endpoint).
 *   9 — + `Pane.idle` carrying the `suspended` reason (a pane the user
 *       suspended stays suspended across a restart instead of waking).
 *  10 — + `Pane.team` (which team the agent belongs to and under what role,
 *       so messages can be addressed by role instead of by pane).
 *  11 — a team is an OBJECT: + `Workspace.teams` (id, name, and the one
 *       directory the team runs in, or the create heading for one), and
 *       `Pane.team` names it by ID — `{teamId, role}` in place of
 *       `{name, role}`. The floor rises to 11 with it: a v10 reader takes
 *       `{teamId, role}` for a half-written `{name, role}` and reads every
 *       membership as none, then SAVES — silently dismissing every team.
 *  12 — a workspace's view lives INSIDE it: + `Workspace.view` { focus,
 *       select, teamOpen }, − the top-level `focusByWs`, `selectByWs` and
 *       `teamOpenByWs` maps — what a workspace is and how it was left
 *       open go to disk together, and leave with it. Only the forward hop
 *       is kept (user): an older build opening a v12 file is not a path
 *       this ledger supports. The floor stays at 11 — such a build misreads
 *       nothing, it opens every workspace at its defaults.
 *  13 — `view.focus` is a LIST: each team keeps its own maximize spotlight
 *       (at most one per team) instead of one per workspace, so going to
 *       another team and back finds it as it was left. The floor stays at
 *       11: an older build reads no string there and opens the workspace
 *       with nothing maximized — it loses the spotlight, misreads nothing.
 *  14 — every pane names its agent: a pane written before `agentType`
 *       existed ran claude, the only agent there was, and is given it
 *       here, once. From now on an agent is never assumed — a new pane
 *       takes one from the catalog. The floor stays at 11: an older build
 *       reads the field it already wrote.
 *  15 — + `Workspace.archived` { at, phase, warnings? }: a workspace put
 *       away — kept whole, not drawn, nothing in it run. Additive in shape,
 *       and still the second kind of change that raises the floor, to 15:
 *       an older build reads no marker and so takes an archived workspace
 *       for one in use — opens it, starts its agents — and its next save
 *       drops the marker, undoing the archive without a word.
 *  16 — + `Pane.team.roleId`: the role on a member's place when it is not
 *       the one its address spells — a head of the user's own, `chief` at
 *       `lead`. Additive and sparse, and the third kind of change that
 *       raises the floor — but only for a document that holds one
 *       (floor 16): an older build reads no role there, takes
 *       the place for the built-in role its address spells, grants it that
 *       role's powers, and its next save drops what it did not read. A deck
 *       with no such place is one an older build reads right, so its floor
 *       stays at 15. And + `newer` { version, minVersion }: the revision and
 *       floor of a document a newer revision wrote, kept by this build's
 *       saves — which stamp this build's own revision, so that revision's
 *       ladder still repairs what this build wrote — so the floor that
 *       revision set outlives them. Sparse; a build at or above the revision
 *       it names drops it and sets its floor itself.
 *       Since pseudonyms, `roleId` also stands beside the address of any
 *       built-in's pseudonym another role implements (`deep-reviewer` at
 *       `reviewer-2`), with no revision of its own: they came before
 *       revision 16 shipped, so no released build reads 16 without them.
 *       `view.foldedGroups` — the status groups the Tasks list folds, by
 *       team — is additive with no revision of its own either: absent, a
 *       team reads the settings' old `tasksBoard.list.folded`, and an older
 *       build keeps the key it does not know.
 *       `view.recentTasks` — the tasks opened last, by uid — likewise; and
 *       so is `recentTeams` at the top, the teams that were on screen, by id.
 *  17 — a saved pane is stopped until explicitly started. Suspend is local
 *       to the session. A v16 reader can start a pane with no idle marker.
 *  18 — Pane.team.assignmentUuid identifies one assignment across launches.
 *  19 — project folders, team targets and immutable pane starts.
 *  20 — − Workspace.cwd: the folders are equal and there may be none.
 *       `Team.target` became `source`: the folder a team's directory was
 *       verified through, null for a directory outside every folder. An
 *       older reader takes the first folder for the project's own.
 *  21 — the top-level `workspaces` is `projects`. Nothing inside a record
 *       changes: ids, folders, teams, panes and plugin slots stay as stored.
 */
export const DECK_STATE_VERSION = 21;
/** An older reader looks for `workspaces` and finds no deck. */
export const DECK_MIN_READER = 21;

/**
 * The oldest deck revision this build reads. Every deck written since 0.22.0
 * (September 2026) is v11 or later; an older file is not climbed but set
 * aside, and the person is told why (`tooOld`). The ledger above stays the
 * history of what the documents went through.
 */
export const DECK_OLDEST_READ = 11;

/** The top-level per-workspace maps v12 moves inside each workspace, by
 * the field each becomes in `view`. */
const V11_VIEW_MAPS = { focusByWs: "focus", selectByWs: "select", teamOpenByWs: "teamOpen" } as const;

/**
 * v11 → v12: each workspace's entries in the top-level `focusByWs`,
 * `selectByWs` and `teamOpenByWs` maps move into that workspace's `view`,
 * and the maps are deleted. An entry is moved as stored — what still holds
 * is the reader's call, as it was; an entry for no workspace goes with its
 * map, and a workspace with no entry gets no view.
 */
function migrateDeckFromV11toV12(doc: RawDoc): RawDoc {
  const { focusByWs, selectByWs, teamOpenByWs, ...rest } = doc;
  const maps = { focusByWs, selectByWs, teamOpenByWs };
  const workspaces = doc.workspaces;
  if (!Array.isArray(workspaces)) return rest;
  return {
    ...rest,
    workspaces: workspaces.map((ws: unknown) => {
      if (!isJsonRecord(ws) || typeof ws.id !== "string") return ws;
      const view: RawDoc = {};
      for (const map of keyList<typeof V11_VIEW_MAPS>()(["focusByWs", "selectByWs", "teamOpenByWs"])) {
        const field = V11_VIEW_MAPS[map];
        const entries = maps[map];
        if (isJsonRecord(entries) && entries[ws.id] !== undefined) view[field] = entries[ws.id];
      }
      return Object.keys(view).length > 0 ? { ...ws, view } : ws;
    }),
  };
}

/**
 * v12 → v13: a workspace's one `view.focus` pane id becomes the list of
 * spotlights, holding that pane. Moved as stored — whether it still
 * resolves is the reader's call; a view without a string focus passes
 * through untouched.
 */
function migrateDeckFromV12toV13(doc: RawDoc): RawDoc {
  const workspaces = doc.workspaces;
  if (!Array.isArray(workspaces)) return doc;
  return {
    ...doc,
    workspaces: workspaces.map((ws: unknown) => {
      if (!isJsonRecord(ws) || !isJsonRecord(ws.view) || typeof ws.view.focus !== "string") return ws;
      return { ...ws, view: { ...ws.view, focus: [ws.view.focus] } };
    }),
  };
}

/** The agent every pane ran before panes named one — a fact of the deck
 * file's history, and the only place the host names an agent. */
const AGENT_OF_UNNAMED_PANES = "claude";

/**
 * v13 → v14: a pane without `agentType` is given the agent it ran. Only an
 * ABSENT field is filled; a pane naming any agent — one whose plugin is gone
 * included — keeps it.
 */
function migrateDeckFromV13toV14(doc: RawDoc): RawDoc {
  const workspaces = doc.workspaces;
  if (!Array.isArray(workspaces)) return doc;
  return {
    ...doc,
    workspaces: workspaces.map((ws: unknown) => {
      if (!isJsonRecord(ws) || !Array.isArray(ws.panes)) return ws;
      return {
        ...ws,
        panes: ws.panes.map((pane: unknown) =>
          isJsonRecord(pane) && pane.agentType === undefined ? { ...pane, agentType: AGENT_OF_UNNAMED_PANES } : pane,
        ),
      };
    }),
  };
}

/** v14 → v15: `Workspace.archived` added — additive, nothing to transform;
 * no document written before it has an archived workspace. */
function migrateDeckFromV14toV15(doc: RawDoc): RawDoc {
  return doc;
}

/** v15 → v16: `Pane.team.roleId` added — additive, nothing to transform; a
 * place with no role named beside its address holds the one it spells,
 * which is every place a document before it held. */
function migrateDeckFromV15toV16(doc: RawDoc): RawDoc {
  return doc;
}

/** Hydration parks every pane, including a previous session's suspensions.
 * Keep the original data intact until the deck reader has validated it. */
function migrateDeckFromV16toV17(doc: RawDoc): RawDoc {
  return doc;
}

/** Lifecycle supplies missing identities together after journal recovery. */
function migrateDeckFromV17toV18(doc: RawDoc): RawDoc {
  return doc;
}

/** v18 → v19: the one directory a project had becomes its one folder. Team
 * sources and pane starts need the session index and the operation journal:
 * lifecycle supplies them together before the first write. */
function migrateDeckFromV18toV19(doc: RawDoc): RawDoc {
  return eachWorkspace(doc, (ws) => typeof ws.cwd === "string"
    ? { ...ws, folders: ws.cwd.trim() ? [{ id: "root", path: ws.cwd }] : [] }
    : ws);
}

/**
 * v19 → v20: `cwd` only repeated the first folder, and a team's `target`
 * becomes its `source`. What does not agree with itself is left out, so the
 * reader refuses the deck and keeps the file instead of guessing a place.
 */
function migrateDeckFromV19toV20(doc: RawDoc): RawDoc {
  return eachWorkspace(doc, ({ cwd, ...ws }) => {
    const { folders, ...rest } = ws;
    const listed: unknown[] = Array.isArray(folders) ? folders : [];
    const [first] = listed;
    // An address with no folder for it is a lost folder, not an empty project.
    const agrees = Array.isArray(folders) && typeof cwd === "string"
      && (folders.length === 0 ? cwd.trim() === "" : isJsonRecord(first) && first.path === cwd);
    return {
      ...rest,
      ...(agrees && { folders }),
      ...(Array.isArray(ws.teams) && { teams: ws.teams.map((team: unknown) => isJsonRecord(team) ? teamFromV19(team) : team) }),
    };
  });
}

/** What a later build kept inside `target` stays under that name, as data
 * nobody reads: none of it may become part of the `source`. A target that
 * cannot be read gives a source the reader refuses, and the file is kept. */
function teamFromV19({ target, ...team }: RawDoc): RawDoc {
  if (target === undefined) return team;
  const unreadable = { ...team, source: false };
  if (!isJsonRecord(target)) return unreadable;
  const { kind, ...fields } = target;
  const settled = (source: RawDoc, unread: RawDoc): RawDoc =>
    ({ ...team, ...source, ...(Object.keys(unread).length > 0 && { target: unread }) });
  switch (kind) {
    case "pending":
      return settled({}, fields);
    case "legacy":
      return settled({ source: null }, fields);
    case "main": {
      const { folderId, ...unread } = fields;
      return settled({ source: { folderId } }, unread);
    }
    case "linked": {
      const { folderId, registration, path, ...unread } = fields;
      // Without its registration it would read as the folder itself.
      return isJsonRecord(registration) && typeof path === "string" && typeof team.cwd === "string" && sameDirectory(path, team.cwd)
        ? settled({ source: { folderId, registration } }, unread)
        : unreadable;
    }
    default:
      return unreadable;
  }
}

/** v20 → v21: the list of projects takes its own name. */
function migrateDeckFromV20toV21({ workspaces, ...doc }: RawDoc): RawDoc {
  return { ...doc, projects: workspaces };
}

function eachWorkspace(doc: RawDoc, step: (ws: RawDoc) => RawDoc): RawDoc {
  const { workspaces } = doc;
  return Array.isArray(workspaces)
    ? { ...doc, workspaces: workspaces.map((ws: unknown) => isJsonRecord(ws) ? step(ws) : ws) }
    : doc;
}

/** The ladder, from the oldest revision read: hops below it climbed files
 * this build no longer reads. */
const DECK_MIGRATIONS: Record<number, Migration> = {
  11: migrateDeckFromV11toV12,
  12: migrateDeckFromV12toV13,
  13: migrateDeckFromV13toV14,
  14: migrateDeckFromV14toV15,
  15: migrateDeckFromV15toV16,
  16: migrateDeckFromV16toV17,
  17: migrateDeckFromV17toV18,
  18: migrateDeckFromV18toV19,
  19: migrateDeckFromV19toV20,
  20: migrateDeckFromV20toV21,
};

/**
 * settings.json — revision ledger:
 *   1 — defaultAgent, scrollback.
 *   2 — + experimentRunPresets.
 *   3 — + `minVersion` compatibility floor.
 *   4 — + plugins (per-plugin enabled flags & values).
 *   5 — experimentRunPresets retired: an explicit stored `false` maps to
 *       plugins.enabled["keepdeck.run"]=false at read (the Run panel is the
 *       run plugin now); the key itself is consumed, never re-written.
 *   6 — + plugins.consented (per-external-plugin capability fingerprints).
 *   7 — + deckLayout (grid|list) and minimizeStyle (tray|strip|none): the
 *       deck's display mode and how a minimized agent is shown in the grid.
 *   8 — + notifications (enabled, mode system-and-app|system|app,
 *       mutedPlugins): delivery channels for the notification system.
 *   9 — + defaultYolo: YOLO mode preselected wherever an agent is created.
 *  10 — + usageDisplay (used|left): which direction the usage chips'
 *       percentages run.
 *  11 — + remoteAgents: the Experimental toggle for the remote
 *       launch/connect surface (off by default).
 *  12 — + parkAgentsOnLaunch: restore agents stopped instead of waking them.
 *  13 — + dockMode (docked|floating): whether the right-hand dock takes a
 *       column beside the deck or floats over it.
 *  14 — + mcpServer: the Experimental toggle for the local MCP command
 *       socket (off by default). Also + suspendedAgentPlacement
 *       (pane|tray), which shipped without its own entry.
 *  15 — ABSENCE became authoritative. Up to v14 a save wrote a key only when
 *       its value differed from that build's default, so an absent key was
 *       ambiguous: nobody chose it, OR somebody chose exactly what happened
 *       to be the default and the writer dropped it. From v15 a save writes
 *       every key the user chose, so absence means "never chosen" and
 *       nothing else. No value changed shape or meaning — hence no ladder
 *       step and no raised floor — but the DOCUMENT now asserts something it
 *       could not assert before, and the next release that improves a default
 *       needs the two cases apart: it may adopt a better default for a v15
 *       file's absent key, while a v≤14 file's absent key may still be
 *       hiding a deliberate choice.
 * 16 — + agentTeams: the Experimental toggle for agent teams — roles,
 *       addressing by role, and messages between teammates (off by
 *       default).
 * 17 — + artifacts and artifactAutoOpen: the Experimental toggle for the
 *       fleet artifacts feature (agent-published presentation pages, the
 *       localhost display server, the artifact_* commands — off by
 *       default) and its auto-open companion (first publish of a NEW
 *       artifact opens the browser; true by default, inert while
 *       artifacts is off).
 * 18 — − mcpServer: the MCP transport lost its switch — the socket is up
 *       from the page's start to its end. A stored value is CONSUMED: read
 *       for nothing and never written back, so a file that carried it is
 *       not rewritten forever; nothing maps onto it, because there is no
 *       longer anything to choose.
 * 19 — − minimizeStyle: the tray became the only shape for a minimized
 *       agent (strip and none are gone). Consumed like mcpServer.
 * 20 — − deckLayout: the grid became the only deck layout (the list
 *       accordion is gone). Consumed like mcpServer.
 * 21 — − agentTeams: agent teams graduated from Experimental — roles,
 *       addressing by role and mail between teammates are simply on.
 *       Consumed like mcpServer.
 * 22 — + tasks: the General toggle for the team-owned task board (the
 *       task_* commands and the Tasks dialog — off by default).
 * 23 — + tasksView (board|list): the view the Tasks dialog opens in, the
 *       last one picked.
 * 24 — + tasksBoard { view, list: { folded } }: the Tasks dialog's
 *       posture as one bag — its view, and each view's own arrangement
 *       (the list's folded status groups). − tasksView:
 *       graduated into tasksBoard.view (a stored choice carries across,
 *       like experimentRunPresets at v5), then consumed. Additive: an
 *       older reader keeps its own tasksView default — no raised floor.
 * 25 — − tasksBoard.view: the list became the Tasks dialog's only view
 *       (the columns are gone). A stored view is consumed like mcpServer;
 *       a stored tasksView has nothing left to graduate into and is
 *       consumed too. An older reader keeps its own default view.
 * 26 — + tasksBoard.list.foldedEpics: the epics whose tasks the list
 *       folds away, by uid, kept across openings and launches (they
 *       lived for the dialog's life). Additive: an absent key is none
 *       folded, and an older reader keeps the key it does not know.
 * 27 — − tasksBoard.list.foldedEpics: the folded epics are a workspace's
 *       view (deck.json v12, `Workspace.view.foldedEpics`) — they come
 *       and go with a board, which app-wide settings cannot follow. A
 *       stored list is consumed like mcpServer; it is not carried over,
 *       naming no workspace. An older reader keeps its own default.
 * 28 — − defaultAgent. The member dialog suggests an agent from the
 *       workspace and the catalog. A saved global choice is consumed.
 * 29 — − tasks: the task board lost its switch and is always there, for
 *       those who had turned it off too. Consumed like mcpServer.
 * 30 — the scrollback depth is now 10 000..1 000 000, default 100 000, and
 *       every choice made under the old 1 000..200 000 range is reset once:
 *       a pre-30 document's stored `scrollback` is consumed (not degraded)
 *       whatever its value, so the new default applies until the person
 *       chooses again at revision 30. Other settings are untouched.
 * 31 — − dockMode. The dock always overlays the stage.
 * 32 — − parkAgentsOnLaunch. Saved agents wait for an explicit start.
 * 33 — plugins.consented receipts name projects where they named workspaces
 *       ([`projectReceipt`]). The floor stays: an older build reads the file
 *       and asks for consent again.
 *
 * No ladder: the document is per-key tolerant (independent facts,
 * hand-editable), which IS its migration mechanism while changes stay
 * additive — a retired key is consumed, which is additive too. The first
 * step that changes a field's meaning gets a `migrateSettingsFromV*toV*`
 * here, a ladder like the deck's, and a raised floor.
 */
export const SETTINGS_VERSION = 33;
export const SETTINGS_MIN_READER = 1;

/** The revision that first wrote the 10 000..1 000 000 scrollback range; a
 * fixed threshold, not SETTINGS_VERSION, so a later bump of the current
 * revision never resets a choice made after the range changed. */
const SCROLLBACK_RANGE_SINCE = 30;

/** The revision whose consent receipts first name projects; fixed, like
 * [`SCROLLBACK_RANGE_SINCE`]. */
const PROJECT_RECEIPTS_SINCE = 33;

/** The access the project rename gave a new name, as a consent receipt spells
 * it: the two read scopes, and the host's own commands with their namespace. */
const PROJECT_SCOPES: ReadonlyMap<string, string> = new Map([
  ["fs:workspace", "fs:project"],
  ["git:workspace", "git:project"],
]);
const PROJECT_COMMANDS: ReadonlyMap<string, string> = new Map(
  ["*", "list", "switch", "update"].map((name) => [`workspace.${name}`, `project.${name}`]),
);
const COMMANDS_ENTRY = "commands:";
const PRINTABLE_ASCII = /^[ -~]*$/;

/** Whether `items` stand as `sort()` would leave them. */
const inOrder = (items: readonly string[]) => items.every((item, at) => at === 0 || items[at - 1] <= item);

/** Two lists, each in order, as one. */
function merged(left: readonly string[], right: readonly string[]): string[] {
  const out: string[] = [];
  let at = 0;
  for (const item of left) {
    while (at < right.length && right[at] < item) out.push(right[at++]);
    out.push(item);
  }
  while (at < right.length) out.push(right[at++]);
  return out;
}

/**
 * `items`, all ASCII, as `sort()` would leave them, in time linear in their
 * length: a group is split by the first character its items differ in, and
 * the groups are taken in the order of that character.
 */
function orderedAscii(items: readonly string[]): string[] {
  const out: string[] = [];
  // The groups still to order, the next one last; its items agree up to `from`.
  const pending = [{ group: items, from: 0 }];
  for (let next = pending.pop(); next; next = pending.pop()) {
    const { group } = next;
    const first = group[0];
    let at = next.from;
    while (at < first.length && group.every((item) => item[at] === first[at])) at++;
    const split: string[][] = [];
    for (const item of group) {
      if (item.length === at) out.push(item);
      else (split[item.charCodeAt(at)] ??= []).push(item);
    }
    for (let code = split.length - 1; code >= 0; code--) {
      if (split[code]) pending.push({ group: split[code], from: at + 1 });
    }
  }
  return out;
}

/**
 * An ordered list with the items `rename` has a new name for moved to where
 * that name sorts: the rest stand as they did, and the renamed are merged
 * back, ordered first where their new names changed their places among
 * themselves. `items` itself when none is renamed. `null` when `rename` says
 * so, or when the list is not in order or a new name is not ASCII: no gate
 * wrote that.
 */
function renamedInOrder(
  items: readonly string[],
  rename: (item: string) => string | null | undefined,
): readonly string[] | null {
  const kept: string[] = [];
  const moved: string[] = [];
  for (const item of items) {
    const name = rename(item);
    if (name === null) return null;
    if (name === undefined) kept.push(item);
    else moved.push(name);
  }
  if (moved.length === 0) return items;
  if (!inOrder(items) || !moved.every((name) => PRINTABLE_ASCII.test(name))) return null;
  return merged(kept, inOrder(moved) ? moved : orderedAscii(moved));
}

const commandsOf = (entry: string) =>
  entry.startsWith(COMMANDS_ENTRY) ? entry.slice(COMMANDS_ENTRY.length).split(",") : [];

/** The new spelling of one receipt entry, `undefined` when it keeps its own. */
function projectEntry(entry: string): string | null | undefined {
  const ids = commandsOf(entry);
  const renamed = renamedInOrder(ids, (id) => PROJECT_COMMANDS.get(id));
  if (renamed === ids) return PROJECT_SCOPES.get(entry);
  return renamed && COMMANDS_ENTRY + renamed.join(",");
}

/**
 * A stored consent receipt for the same access under the project names, in
 * the order the gate's fingerprint writes it. Only whole entries and whole
 * command ids are renamed: what else a receipt holds — programs, variables,
 * paths, hosts — is the plugin's. `null`, consenting to nothing, for one
 * that already names a `project` command — no build wrote the host's then,
 * so what it allowed was something else — and for one no gate wrote in this
 * order. What cannot be read as a receipt stays as stored — it matches no
 * fingerprint.
 */
function projectReceipt(stored: string): string | null {
  let entries: unknown;
  try {
    entries = JSON.parse(stored);
  } catch {
    return stored;
  }
  if (!Array.isArray(entries) || !entries.every((entry): entry is string => typeof entry === "string")) return stored;
  const renamedIds = new Set(PROJECT_COMMANDS.values());
  if (entries.some((entry) => commandsOf(entry).some((id) => renamedIds.has(id)))) return null;
  // The category leads; the capabilities follow in order.
  const [category, ...capabilities] = entries;
  const next = renamedInOrder(capabilities, projectEntry);
  if (next === null) return null;
  return next === capabilities ? stored : JSON.stringify([category, ...next]);
}

/** Carry the consent receipts of a document from before projects. */
function projectConsents(raw: RawDoc): RawDoc {
  if (typeof raw.version === "number" && raw.version >= PROJECT_RECEIPTS_SINCE) return raw;
  const plugins = raw.plugins;
  if (!isJsonRecord(plugins) || !isJsonRecord(plugins.consented)) return raw;
  const consented: Record<string, unknown> = {};
  for (const [id, stored] of Object.entries(plugins.consented)) {
    const receipt = typeof stored === "string" ? projectReceipt(stored) : stored;
    // A value that was no string stays, for the reader to report.
    if (receipt !== null || typeof stored !== "string") consented[id] = receipt;
  }
  return { ...raw, plugins: { ...plugins, consented } };
}

/**
 * `settings.json` v30's one-time reset of the stored scrollback depth. A
 * document written before that revision (or unstamped) had its value
 * interpreted in the old 1 000..200 000 range and must start at the new
 * 100 000 default; it is consumed like a retired key — read for nothing,
 * never reported as a discarded value. A document at that revision or a
 * newer one keeps its choice, so a value picked after the update survives
 * every later save and launch.
 */
function resetScrollback(raw: RawDoc): RawDoc {
  const version = raw.version;
  if (typeof version === "number" && version >= SCROLLBACK_RANGE_SINCE) return raw;
  if (!("scrollback" in raw)) return raw;
  const { scrollback: _retired, ...rest } = raw;
  return rest;
}

/** What a settings document from an earlier revision needs before its keys
 * are read one by one. */
export function migrateSettings(raw: RawDoc): RawDoc {
  return projectConsents(resetScrollback(raw));
}

/** The file's effective compatibility floor: what it declares, else its own
 * revision (files from before the floor existed can only promise "a reader
 * exactly as new as me") — and no lower than the floor a newer revision set
 * it at, which a save kept under `newer` (v16). One floor, for whether the
 * file is read at all and for what it is written back at: a file whose
 * kept floor is above this build is parked before anything is written. */
export function floorOf(raw: RawDoc, version: number): number {
  const declared = typeof raw.minVersion === "number" ? raw.minVersion : version;
  const kept = isJsonRecord(raw.newer) && typeof raw.newer.minVersion === "number" ? raw.newer.minVersion : declared;
  return Math.max(declared, kept);
}

/**
 * Resolve a parsed deck document against this build's revision: climb the
 * ladder for older files it still reads, pass newer-but-compatible files
 * through as-is (the tolerant reader takes it from there), park what's
 * above our head, and turn away what is below the oldest revision read.
 */
export function migrateDeck(raw: RawDoc): MigrationOutcome {
  const version = raw.version;
  // A revision is a whole number from 1: anything else no build wrote.
  if (typeof version !== "number" || !Number.isInteger(version) || version < 1) return { kind: "unusable" };
  const minVersion = floorOf(raw, version);
  if (minVersion > DECK_STATE_VERSION) {
    return { kind: "incompatible", version, minVersion };
  }
  if (version < DECK_OLDEST_READ) return { kind: "tooOld", version };
  if (version >= DECK_STATE_VERSION) {
    // Same revision, or a newer one whose floor admits us: read as-is.
    return { kind: "ok", doc: raw };
  }
  let doc = raw;
  for (let v = version; v < DECK_STATE_VERSION; v++) {
    const step = DECK_MIGRATIONS[v];
    if (!step) return { kind: "unusable" };
    doc = { ...step(doc), version: v + 1 };
  }
  return { kind: "ok", doc };
}

/** The settings floor check — the per-key tolerant reader handles the rest.
 * `null` = fine to read; a number = the floor that shuts this build out.
 *
 * Reads `minVersion` DIRECTLY, with no fall back to `version` (unlike the deck's
 * `floorOf`): settings hydration is per-key tolerant — unknown keys are
 * preserved and a bad value degrades to just its own default — so a file that
 * merely bumped its revision, including a hand-edited `version`, must read
 * tolerantly rather than quarantine every setting to defaults. Only an EXPLICIT
 * floor above our revision shuts us out; the deck, which can't read a newer
 * shape key-by-key, parks such a file instead. */
export function settingsFloorBreach(raw: RawDoc): number | null {
  const minVersion = raw.minVersion;
  if (typeof minVersion !== "number") return null; // no explicit floor: read tolerantly
  return minVersion > SETTINGS_VERSION ? minVersion : null;
}
