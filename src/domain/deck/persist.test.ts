import { describe, expect, it } from "vitest";
import { emptyJournal } from "../journal";
import { createWorkspaceInstance } from "../workspaceInstance";
import type { Pane } from "./panes";
import type { DeckState } from "./reducer";
import { deckState, teamedWorkspace } from "./reducer.testSupport";
import { paneExecutionCwd, paneProvisioning } from "./roots";
import type { Team } from "./teams";
import { restoreWorkspace } from "./workspaces";
import {
  DECK_STATE_VERSION,
  deckImmediateKey,
  hydrateDeck,
  serializeDeck,
  type HydratedDeck,
} from "./persist";
import { recordOf } from "../../testing/values.test-support";
import { DECK_MIN_READER } from "../migrations";

/** Unwrap an expected-ok hydration; fails the test loudly otherwise. */
function okDeck(json: string): HydratedDeck {
  const result = hydrateDeck(json);
  if (result.kind !== "ok") throw new Error(`expected ok, got ${result.kind}`);
  return result.deck;
}

/** A workspace as revisions 11 to 18 wrote it: its one directory is `cwd`,
 * and nothing records how a team's or a pane's place was settled. */
function beforeFolders({ folders: [{ path: cwd }], teams, panes, ...ws }: {
  folders: { path: string }[];
  teams?: { source?: unknown }[];
  panes: { start?: unknown }[];
}) {
  return {
    ...ws,
    cwd,
    ...(teams && { teams: teams.map(({ source: _source, ...team }) => team) }),
    panes: panes.map(({ start: _start, ...pane }) => pane),
  };
}

const state: DeckState = {
  workspaces: [
    {
      id: "ws-2",
      instance: createWorkspaceInstance(),
      name: "KeepDeck",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: "/repo/.wt",
      teams: [
        {
          id: "team-1",
          name: "auth",
          location: { kind: "attached", cwd: "/repo/wt-3", branch: "kd/ws/3" },
        },
        { id: "team-r", name: "KeepDeck", location: { kind: "attached", cwd: "/repo" } },
      ],
      panes: [
        {
          id: "pane-3",
          start: { kind: "fixed", cwd: "/repo/wt-3", branch: "kd/ws/3" },
          agentType: "claude",
          team: { teamId: "team-1", role: "lead", roleId: null },
          autoTitle: "fixing auth",
          session: { id: "abc-123", boundAt: "2026-07-02T00:00:00Z" },
        },
        {
          id: "pane-7",
          start: { kind: "fixed", cwd: "/repo" },
          agentType: "codex",
          team: { teamId: "team-r", role: "lead", roleId: null },
          location: { kind: "remote", endpoint: "ws://vps:4500" },
        },
      ],
    },
    {
      id: "ws-5",
      instance: createWorkspaceInstance(),
      name: "Site",
      folders: [{ id: "root", path: "/site" }],
      worktreeBaseDir: null,
      panes: [],
    },
  ],
  activeId: "ws-5",
  // Dock open on purpose: the round-trip must NOT carry it (session-only).
  recentTeams: [],
  journal: emptyJournal,
  viewByWs: {
    "ws-2": { focus: ["pane-3"], select: "pane-3", dock: true, teamOpen: "team-1" },
  },
};

describe("serializeDeck → hydrateDeck round-trip", () => {
  const restored = okDeck(serializeDeck(state));

  it("keeps a project's folders, their identities and order, and what each team was chosen by — of none as of several", () => {
    const folders = [
      { id: "kernel", path: "/repo", identity: "one", gitIdentity: { root: "/repo", common: "/repo/.git" } },
      { id: "ui", path: "/ui/sub", gitIdentity: { root: "/ui", common: "/ui/.git", identity: "two" } },
      { id: "notes", path: "/notes", extra: true },
    ];
    const attached = (cwd: string): Team["location"] => ({ kind: "attached", cwd });
    const teams: Team[] = [
      { id: "team-ui", name: "ui", source: { folderId: "ui" }, location: attached("/ui/sub") },
      { id: "team-wt", name: "wt", source: { folderId: "kernel", registration: { checkout: "1:3", admin: "1:4" } }, location: attached("/wt/a") },
      { id: "team-kept", name: "kept", source: null, location: attached("/elsewhere") },
    ];
    const ws = { ...state.workspaces[0], folders, teams, panes: [] };
    const bare = { ...state.workspaces[1], folders: [] };
    const [several, none] = okDeck(serializeDeck({ ...state, workspaces: [ws, bare] })).state.workspaces;
    expect(several.folders).toEqual(folders);
    expect(several.teams).toEqual(teams);
    expect(none.folders).toEqual([]);
  });

  it("sets a v19 deck aside whole when its records disagree, rather than choosing a place for a team", () => {
    const v19 = (over: { cwd?: string; folders?: unknown[]; target?: unknown }) => JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "k0", cwd: over.cwd ?? "/k0", worktreeBaseDir: null, panes: [],
        folders: over.folders ?? [{ id: "k0", path: "/k0" }, { id: "ui", path: "/ui" }],
        teams: [{ id: "team-1", name: "k0", cwd: "/k0", target: over.target ?? { kind: "main", folderId: "k0" } }],
      }],
    });
    expect(hydrateDeck(v19({})).kind).toBe("ok");
    const noFolders = { folders: [], target: { kind: "legacy" } };
    expect(okDeck(v19({ ...noFolders, cwd: "" })).state.workspaces[0].folders).toEqual([]);
    const key = { checkout: "1:3", admin: "1:4" };
    for (const damaged of [
      { cwd: "/ui" },
      noFolders,
      { target: { kind: "main", folderId: "ui" } },
      { target: { kind: "main", folderId: "gone" } },
      { target: { kind: "linked", folderId: "k0", path: "/wt/other", registration: key } },
      { target: { kind: "linked", folderId: "k0", path: "/k0" } },
    ]) {
      expect(hydrateDeck(v19(damaged)), JSON.stringify(damaged)).toEqual({ kind: "corrupt", preserve: true });
    }
  });

  it("keeps what a v19 target held beside its own fields, as data that ties no team to a folder", () => {
    const registration = { checkout: "1:3", admin: "1:4" };
    const later = { note: { by: "later" }, path: "/k0", source: { folderId: "k0" } };
    const creating = { provisioning: { repo: "/k0", path: "/wt/new", branch: "new", index: 1 } };
    const v19 = (teams: object[]) => JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "k0", cwd: "/k0", worktreeBaseDir: null, folders: [{ id: "k0", path: "/k0" }], panes: [],
        teams: teams.map((team, at) => ({ id: `team-${at}`, name: `t${at}`, ...team })),
      }],
    });
    const read = okDeck(v19([
      { cwd: "/wt/a", target: { kind: "legacy", ...later, folderId: "k0", registration } },
      { ...creating, target: { kind: "pending", ...later } },
      { cwd: "/k0", target: { kind: "main", folderId: "k0", ...later, registration } },
      { cwd: "/wt/b", target: { kind: "linked", folderId: "k0", registration, note: later.note, path: "/wt/b" } },
      { cwd: "/wt/c", target: { kind: "legacy" } },
    ])).state;
    const teams = read.workspaces[0].teams;
    expect(teams?.map(({ source }) => source)).toEqual([null, undefined, { folderId: "k0" }, { folderId: "k0", registration }, null]);
    expect(teams?.map(({ extras }) => extras?.target)).toEqual([
      { ...later, folderId: "k0", registration }, later, { ...later, registration }, { note: later.note }, undefined,
    ]);
    expect(okDeck(serializeDeck(read)).state.workspaces[0].teams).toEqual(teams);

    // A way this build does not know stops the reading: the file is kept.
    expect(hydrateDeck(v19([{ ...creating, target: { kind: "later", ...later } }]))).toEqual({ kind: "corrupt", preserve: true });
  });

  it("retains assignment identities across launches and leaves legacy seats for lifecycle", () => {
    const before = JSON.parse(serializeDeck(state));
    const old = okDeck(JSON.stringify({ ...before, workspaces: before.workspaces.map(beforeFolders), version: 17, minVersion: 17 })).state;
    const pane = old.workspaces[0].panes[0];
    expect(pane.team.assignmentUuid).toBeUndefined();
    const key = deckImmediateKey(old);
    pane.team.assignmentUuid = "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f";
    expect(deckImmediateKey(old)).not.toBe(key);
    const saved = serializeDeck(old);
    expect(JSON.parse(saved)).toMatchObject({ version: DECK_STATE_VERSION, minVersion: DECK_MIN_READER });
    expect(okDeck(saved).state.workspaces[0].panes[0].team).toEqual(pane.team);
    const invalid = saved.replace(JSON.stringify(pane.team.assignmentUuid), "false");
    expect(okDeck(invalid).state.workspaces[0].panes[0].team.assignmentUuid).toBe("");
  });

  it("gives back the document it was given, byte for byte, for every placement", () => {
    // A team's location goes to disk as the fields it replaced, in the
    // slots they always held; a pane's own placement is its endpoint or
    // nothing. A second serialize of the hydrated deck must therefore
    // reproduce the first — key for key, in order — or the shape of
    // somebody's deck.json would change the first time this build saved.
    const placements: Team["location"][] = [
      { kind: "attached", cwd: "/repo/wt-a" },
      { kind: "attached", cwd: "/repo/wt-b", branch: "kd/ws/2" },
      {
        kind: "provisioning",
        intent: { repo: "/repo", path: "/repo/wt-c", base: "develop", index: 3 },
      },
    ];
    const own: (Pane["location"] | undefined)[] = [
      undefined,
      { kind: "remote", endpoint: "ws://vps:4500" },
    ];
    const doc: DeckState = {
      ...state,
      workspaces: [
        {
          ...state.workspaces[0],
          teams: placements.map((location, i) => ({ id: `team-${i}`, name: `t${i}`, location })),
          panes: [
            ...placements.map((_location, i) => ({
              id: `pane-${i}`,
              agentType: "claude",
              team: { teamId: `team-${i}`, role: "lead", roleId: null },
            })),
            ...own.map((location, i) => ({
              id: `pane-own-${i}`,
              agentType: "claude",
              team: { teamId: "team-0", role: `own-${i}`, roleId: null },
              ...(location !== undefined && { location }),
            })),
          ],
        },
      ],
      // Only the durable half of the view survives a round-trip, and the
      // active id is normalised to a workspace that exists — keep the input
      // to what comes back.
      activeId: "ws-2",
      viewByWs: {},
    };
    const once = serializeDeck(doc);
    const twice = serializeDeck(okDeck(once).state);
    expect(twice).toBe(once);
    // And the four fields really are what landed — not a `location` key.
    expect(once).not.toContain('"location"');
    expect(once).toContain('"cwd":"/repo/wt-a"');
    expect(once).toContain('"remoteEndpoint":"ws://vps:4500"');
  });

  it("restores workspaces, view state and the active id", () => {
    expect(restored.state.activeId).toBe("ws-5");
    // Only the durable half (focus/select, and the team the stage had
    // open) comes back; dock is session-only. The spotlight is on a team of
    // one, which never maximizes, so it is read as none.
    expect(restored.state.viewByWs).toEqual({
      "ws-2": { select: "pane-3", teamOpen: "team-1" },
    });
    expect(restored.state.workspaces.map((w) => w.id)).toEqual(["ws-2", "ws-5"]);
    const [pane, remote] = restored.state.workspaces[0].panes;
    expect(pane.team).toEqual({ teamId: "team-1", role: "lead", roleId: null });
    expect(paneExecutionCwd(restored.state.workspaces[0], pane)).toBe("/repo/wt-3");
    expect(pane.autoTitle).toBe("fixing auth");
    expect(remote.location).toEqual({ kind: "remote", endpoint: "ws://vps:4500" });
    expect(pane.session).toEqual({ id: "abc-123", boundAt: "2026-07-02T00:00:00Z" });
  });

  it("parks every restored pane, including remote panes", () => {
    for (const ws of restored.state.workspaces) {
      for (const pane of ws.panes) expect(pane.idle).toEqual({ reason: "parked" });
    }
  });

  it("recreates runtime workspace identities instead of persisting them", () => {
    const json = serializeDeck(state);
    expect(json).not.toContain('"instance"');
    expect(restored.state.workspaces[0].instance).not.toBe(
      state.workspaces[0].instance,
    );
  });

  it("ignores a stale persisted instance instead of preserving it as an extra", () => {
    const raw = JSON.parse(serializeDeck(state));
    raw.workspaces[0].instance = "stale-runtime-token";
    const hydrated = okDeck(JSON.stringify(raw));

    expect(typeof hydrated.state.workspaces[0].instance).toBe("string");
    expect(serializeDeck(hydrated.state, hydrated.docExtras)).not.toContain(
      '"instance"',
    );
  });

  it("starts closed and leaves the tool unset for a workspace without a choice", () => {
    const json = serializeDeck(state);
    expect(json).not.toContain("dockByWs");
    expect(json).not.toContain("dockTab");
    expect(restored.state.viewByWs["ws-2"].dock).toBeUndefined();
    expect(restored.state.viewByWs["ws-2"].dockTab).toBeUndefined();
  });

  it("restores each workspace's tool without opening the dock or saving transient visibility", () => {
    const choices = {
      "ws-5": { dockTab: "keepdeck.files:tree" },
      "ws-2": { dockTab: "keepdeck.git:git" },
    };
    const json = serializeDeck({ ...state, viewByWs: choices });
    expect(serializeDeck({
      ...state,
      viewByWs: { ...choices, "ws-2": { ...choices["ws-2"], dock: true } },
    })).toBe(json);
    expect(okDeck(json).state.viewByWs).toEqual(choices);
  });

  it("keeps the conversation while dropping pauses and in-flight wakes on restart", () => {
    const paused = { reason: "suspended", at: "2026-07-25T09:00:00.000Z" } as const;
    const ws = state.workspaces[0];
    const pane = ws.panes[0];
    for (const idle of [paused, { reason: "parked" }, { reason: "waking", origin: "manual", from: paused }] as const) {
      const json = serializeDeck({ ...state, workspaces: [{ ...ws, panes: [{ ...pane, idle }] }] });
      expect(JSON.parse(json).workspaces[0].panes[0].idle).toBeUndefined();
      expect(okDeck(json).state.workspaces[0].panes[0]).toEqual({ ...pane, idle: { reason: "parked" } });
    }
  });

  it("consumes old and unknown pause markers while preserving unrelated pane fields", () => {
    for (const idle of [
      { reason: "suspended", at: "2026-07-25T09:00:00.000Z" },
      { reason: "suspended", at: "yesterday" },
      { reason: "frozen", until: "2026-08-01" },
      "nonsense",
    ]) {
      const doc = JSON.parse(serializeDeck(state));
      const pane = doc.workspaces[0].panes[0];
      const original = { ...pane, future: true };
      doc.workspaces[0].panes[0] = { ...original, idle };
      const loaded = okDeck(JSON.stringify(doc));
      expect(loaded.state.workspaces[0].panes[0].idle).toEqual({ reason: "parked" });
      expect(JSON.parse(serializeDeck(loaded.state)).workspaces[0].panes[0]).toEqual(original);
    }
  });

  it("keeps an archived workspace and restores its agents stopped after a cold launch", () => {
    const doc = JSON.parse(serializeDeck(state));
    const ws = doc.workspaces[0];
    const at = "2026-07-25T09:00:00.000Z";
    ws.archived = { at, phase: "archived" };
    ws.panes[0].idle = { reason: "suspended", at };
    const loaded = okDeck(JSON.stringify(doc)).state;
    expect(loaded.workspaces[0].archived).toEqual(ws.archived);
    const [back] = restoreWorkspace(loaded.workspaces, ws.id);
    expect(back.archived).toBeUndefined();
    expect(back.panes).toEqual(state.workspaces[0].panes.map((pane) => ({ ...pane, idle: { reason: "parked" } })));
  });

  it("stays stable when the pane is woken between two saves", () => {
    // The regression this replaced: a marker parked in extras survived the
    // wake and re-marked a RUNNING pane as idle on the next save.
    const doc = JSON.parse(serializeDeck(state));
    doc.workspaces[0].panes[0].idle = { reason: "frozen", until: "2026-08-01" };
    const hydrated = okDeck(JSON.stringify(doc));
    const woken: DeckState = {
      ...hydrated.state,
      workspaces: hydrated.state.workspaces.map((ws, i) =>
        i === 0
          ? {
              ...ws,
              panes: ws.panes.map((p, j) =>
                j === 0 ? { ...p, idle: undefined } : p,
              ),
            }
          : ws,
      ),
    };
    const saved = JSON.parse(serializeDeck(woken, hydrated.docExtras));
    expect(saved.workspaces[0].panes[0].idle).toBeUndefined();
  });
});

describe("pane YOLO mode across a restart", () => {
  const yoloState: DeckState = {
    workspaces: [
      {
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "a",
        folders: [{ id: "root", path: "/r" }],
        worktreeBaseDir: null,
        teams: [{ id: "team-r", name: "a", location: { kind: "attached", cwd: "/r" } }],
        panes: [
          { id: "pane-1", agentType: "claude", team: { teamId: "team-r", role: "lead", roleId: null }, yolo: true },
          { id: "pane-2", agentType: "claude", team: { teamId: "team-r", role: "impl-1", roleId: null } },
        ],
      },
    ],
    activeId: "ws-1",
    recentTeams: [],
    journal: emptyJournal,
    viewByWs: {},
  };

  it("round-trips the armed mode and keeps the off state sparse", () => {
    const json = serializeDeck(yoloState);
    // Exactly one pane carries the key on disk — false never lands.
    expect(json.match(/"yolo"/g)).toHaveLength(1);
    const [armed, plain] = okDeck(json).state.workspaces[0].panes;
    expect(armed.yolo).toBe(true);
    expect(plain.yolo).toBeUndefined();
  });

  it("degrades any non-true persisted value to off", () => {
    const json = serializeDeck(yoloState)
      .replace('"yolo":true', '"yolo":"yes"');
    const [pane] = okDeck(json).state.workspaces[0].panes;
    expect(pane.yolo).toBeUndefined();
  });
});

describe("a pane's model across a restart", () => {
  const stored = (extra: Record<string, unknown>) => {
    const doc = JSON.parse(serializeDeck(deckState({ workspaces: [teamedWorkspace("ws-1", ["pane-1"])], activeId: "ws-1" })));
    Object.assign(doc.workspaces[0].panes[0], extra);
    return okDeck(JSON.stringify(doc)).state;
  };

  it("keeps the one it was made with", () => {
    const modelChoice = { id: "alpha", effort: "high" };
    const state = stored({ modelChoice });
    expect(state.workspaces[0].panes[0].modelChoice).toEqual(modelChoice);
    expect(okDeck(serializeDeck(state)).state.workspaces[0].panes[0].modelChoice).toEqual(modelChoice);
  });

  it("loads the pane without one that is damaged, or that stands on a remote pane, and never saves it again", () => {
    for (const extra of [{ modelChoice: "alpha" }, { modelChoice: { id: "alpha", effort: 3 } }, { modelChoice: { id: "alpha" }, remoteEndpoint: "ws://vps:4500" }]) {
      const state = stored(extra);
      expect(state.workspaces[0].panes[0]).not.toHaveProperty("modelChoice");
      expect(serializeDeck(state)).not.toContain("modelChoice");
    }
  });
});

describe("team membership across a restart", () => {
  const teamState: DeckState = {
    workspaces: [
      {
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "a",
        folders: [{ id: "root", path: "/r" }],
        worktreeBaseDir: null,
        panes: [
          { id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead", roleId: null } },
          { id: "pane-2", agentType: "claude", team: { teamId: "team-1", role: "impl-1", roleId: null } },
        ],
        teams: [{ id: "team-1", name: "api", source: { folderId: "root" }, location: { kind: "attached", cwd: "/r" } }],
      },
    ],
    activeId: "ws-1",
    recentTeams: [],
    journal: emptyJournal,
    viewByWs: {},
  };
  /** team-1 as the document spells it. */
  const API = '{"id":"team-1","name":"api","source":{"folderId":"root"},"cwd":"/r"}';

  it("brings the team back, because nobody dismissed it", () => {
    // A deck that returned with everyone anonymous would have silently
    // disbanded a team the user never disbanded — and taken the roles
    // teammates address each other by with it.
    const restored = okDeck(serializeDeck(teamState)).state.workspaces[0];
    const [lead, impl] = restored.panes;
    expect(lead.team).toEqual({ teamId: "team-1", role: "lead", roleId: null });
    expect(impl.team).toEqual({ teamId: "team-1", role: "impl-1", roleId: null });
    expect(restored.teams).toEqual([{ id: "team-1", name: "api", source: { folderId: "root" }, location: { kind: "attached", cwd: "/r" } }]);
  });

  it("writes the team as an object and the membership by id — the v11 shape", () => {
    const json = serializeDeck(teamState);
    expect(json).toContain(`"teams":[${API}]`);
    expect(json).toContain('"team":{"teamId":"team-1","role":"lead"}');
    expect(json.match(/"team"/g)).toHaveLength(2);
    // Round-trips byte for byte: the reader's field order is the writer's.
    expect(serializeDeck(okDeck(json).state)).toBe(json);
  });

  it("keeps a team's directory, or the create heading for one, across a restart", () => {
    // The directory is what a team is FOR. A create still in flight comes
    // back as it was: the lifecycle machine settles it at boot.
    const intent = { repo: "/r", path: "/r/.wt/kd-3", branch: "kd/3", index: 3 };
    const json = serializeDeck({
      ...teamState,
      workspaces: [
        {
          ...teamState.workspaces[0],
          teams: [
            { id: "team-1", name: "api", location: { kind: "attached", cwd: "/r/.wt/kd-1", branch: "kd/1" } },
            { id: "team-2", name: "root", source: { folderId: "root" }, location: { kind: "attached", cwd: "/r" } },
            { id: "team-3", name: "web", location: { kind: "provisioning", intent, error: "this run's" } },
          ],
        },
      ],
    });
    expect(json).toContain('{"id":"team-1","name":"api","source":null,"cwd":"/r/.wt/kd-1","branch":"kd/1"}');
    expect(json).toContain('{"id":"team-2","name":"root","source":{"folderId":"root"},"cwd":"/r"}');
    // The intent only: a card's status is this run's.
    expect(json).not.toContain("this run's");
    const restored = okDeck(json).state.workspaces[0];
    expect(restored.teams?.map((team) => team.location)).toEqual([
      { kind: "attached", cwd: "/r/.wt/kd-1", branch: "kd/1" },
      { kind: "attached", cwd: "/r" },
      { kind: "provisioning", intent },
    ]);
    expect(serializeDeck(okDeck(json).state)).toBe(json);
  });

  it("carries a team's unknown keys through a save, and quarantines a duplicate id", () => {
    const json = serializeDeck(teamState).replace(API, '{"id":"team-1","name":"api","source":{"folderId":"root"},"cwd":"/r","future":true}');
    const restored = okDeck(json).state;
    expect(restored.workspaces[0].teams?.[0].extras).toEqual({ future: true });
    expect(serializeDeck(restored)).toContain('"future":true');
    const doubled = serializeDeck(teamState).replace(`"teams":[${API}]`, `"teams":[${API},{"id":"team-1","name":"web","source":{"folderId":"root"},"cwd":"/r"}]`);
    expect(hydrateDeck(doubled).kind).toBe("corrupt");
  });

  it("quarantines a team id two WORKSPACES share — it would route mail to whichever came first", () => {
    const [ws] = teamState.workspaces;
    const twin = { ...ws, id: "ws-2", instance: createWorkspaceInstance(), folders: [{ id: "root", path: "/s" }], panes: [] };
    const deck = { ...teamState, workspaces: [ws, twin] };
    expect(hydrateDeck(serializeDeck(deck)).kind).toBe("corrupt");
    // The same deck with the twin's team re-keyed is a deck like any other.
    const fine = { ...deck, workspaces: [ws, { ...twin, teams: [{ id: "team-2", name: "api", location: { kind: "attached" as const, cwd: "/s" } }] }] };
    expect(hydrateDeck(serializeDeck(fine)).kind).not.toBe("corrupt");
  });

  it("measures the cap per team, not per workspace", () => {
    // The grid is the team's: two full teams in one workspace are two
    // grids of sixteen, not a document to quarantine — while a seventeenth
    // member on one team is a roster no grid can lay out.
    const roster = (teamId: string, from: number, count: number): Pane[] =>
      Array.from({ length: count }, (_, i) => ({
        id: `pane-${from + i}`,
        agentType: "claude",
        team: { teamId, role: `r${from + i}`, roleId: null },
      }));
    const twoFull = serializeDeck({
      ...teamState,
      workspaces: [
        {
          ...teamState.workspaces[0],
          panes: [...roster("team-1", 1, 16), ...roster("team-2", 17, 16)],
          teams: [
            { id: "team-1", name: "api", location: { kind: "attached", cwd: "/r" } },
            { id: "team-2", name: "web", location: { kind: "attached", cwd: "/r/.wt/web" } },
          ],
        },
      ],
    });
    expect(okDeck(twoFull).state.workspaces[0].panes).toHaveLength(32);
    const oneOver = serializeDeck({
      ...teamState,
      workspaces: [
        { ...teamState.workspaces[0], panes: roster("team-1", 1, 17) },
      ],
    });
    expect(hydrateDeck(oneOver).kind).toBe("corrupt");
  });

  it("a membership naming another workspace's team makes the deck damaged", () => {
    // A team never spans workspaces: an id the OTHER workspace holds is a
    // dangling id in this one — no deck writes that, so the file is not one
    // this deck wrote, and it is set aside whole.
    const json = serializeDeck({
      ...teamState,
      workspaces: [
        teamState.workspaces[0],
        {
          ...teamState.workspaces[0],
          id: "ws-2",
          teams: [{ id: "team-2", name: "web", location: { kind: "attached", cwd: "/r/.wt/web" } }],
          panes: [{ id: "pane-9", agentType: "claude", team: { teamId: "team-2", role: "lead", roleId: null } }],
        },
      ],
    }).replace('"pane-9","agentType":"claude","team":{"teamId":"team-2"', '"pane-9","agentType":"claude","team":{"teamId":"team-1"');
    expect(hydrateDeck(json).kind).toBe("corrupt");
  });

  it("writes every membership as the deck holds it — a dangling one is caught where it is read", () => {
    // The writer keeps no fallback that would quietly take a pane off its
    // team: a membership nobody can resolve is damage, and the reader is
    // where damage is told apart.
    const json = serializeDeck({
      ...teamState,
      workspaces: [
        {
          ...teamState.workspaces[0],
          panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-9", role: "lead", roleId: null } }],
        },
      ],
    });
    expect(json).toContain('"team":{"teamId":"team-9","role":"lead"}');
    expect(hydrateDeck(json).kind).toBe("corrupt");
  });

  it("takes a pane with no team, or with half of one, as damage — every agent is on a team", () => {
    // v11 seated every stored pane on a team and nothing since writes one
    // off it, so a pane without a whole membership is not one this deck
    // wrote: the file is set aside, as for any other malformed shape.
    for (const broken of [
      '{"teamId":"team-1"}',
      '{"role":"lead"}',
      // An id that names no team here is a member of nothing.
      '{"teamId":"team-9","role":"lead"}',
      // Only space is no role.
      '{"teamId":"team-1","role":" "}',
      "null",
    ]) {
      const json = serializeDeck(teamState).replace(
        '{"teamId":"team-1","role":"lead"}',
        broken,
      );
      expect(hydrateDeck(json).kind, broken).toBe("corrupt");
    }
    const doc = JSON.parse(serializeDeck(teamState));
    delete doc.workspaces[0].panes[0].team;
    expect(hydrateDeck(JSON.stringify(doc)).kind).toBe("corrupt");
    // The same deck whole reads, so it is the membership that set it aside.
    expect(hydrateDeck(serializeDeck(teamState)).kind).toBe("ok");
  });

  it("keeps the role a place names beside its address across a restart, writing it only where it is named", () => {
    const chief: DeckState = {
      ...teamState,
      workspaces: [
        {
          ...teamState.workspaces[0],
          panes: teamState.workspaces[0].panes.map((pane, i) => (i === 0 ? { ...pane, team: { ...pane.team, roleId: "chief" } } : pane)),
        },
      ],
    };
    const json = serializeDeck(chief);
    expect(json).toContain('{"teamId":"team-1","role":"lead","roleId":"chief"}');
    expect(json).toContain('{"teamId":"team-1","role":"impl-1"}');
    expect(okDeck(json).state.workspaces[0].panes.map((pane) => pane.team.roleId)).toEqual(["chief", null]);
    // Both forms must keep out v16, which can auto-start restored panes.
    for (const saved of [json, serializeDeck(teamState)]) {
      expect(JSON.parse(saved).minVersion).toBeGreaterThan(16);
    }
    expect(serializeDeck(teamState)).not.toContain("roleId");
  });

  it("keeps the floor a newer revision set, launch after launch, while the file says this build's shape — and lets a floor of its own follow what the deck holds", () => {
    const base = JSON.parse(serializeDeck(teamState));
    const later = DECK_STATE_VERSION + 1;
    const first = okDeck(JSON.stringify({ ...base, version: later, minVersion: DECK_MIN_READER }));
    expect(first.newer).toEqual({ version: later, floor: DECK_MIN_READER });
    const saved = serializeDeck(first.state, first.docExtras, first.newer);
    // Stamped as this build wrote it, so the newer build's ladder repairs it;
    // the floor that build set kept beside.
    expect(JSON.parse(saved)).toMatchObject({ version: DECK_STATE_VERSION, minVersion: DECK_MIN_READER, newer: { version: later, minVersion: DECK_MIN_READER } });
    // The next launch reads what this one wrote, and keeps both again.
    const second = okDeck(saved);
    expect(second.newer).toEqual({ version: later, floor: DECK_MIN_READER });
    expect(JSON.parse(serializeDeck(second.state, second.docExtras, second.newer))).toMatchObject({ minVersion: DECK_MIN_READER, newer: { version: later } });
    // A newer document that itself kept a pair from further up the line
    // names the highest revision it has been under.
    // So it survives a write by this build, older than both, and the build
    // between finds a pair naming a revision above its own. The floor is
    // the highest any of them set.
    const relayed = okDeck(JSON.stringify({ ...base, version: later, minVersion: 15, newer: { version: later + 20, minVersion: DECK_MIN_READER } }));
    expect(relayed.newer).toEqual({ version: later + 20, floor: DECK_MIN_READER });
    expect(JSON.parse(serializeDeck(relayed.state, relayed.docExtras, relayed.newer))).toMatchObject({
      version: DECK_STATE_VERSION,
      minVersion: DECK_MIN_READER,
      newer: { version: later + 20, minVersion: DECK_MIN_READER },
    });
    // A previous writer's lower floor cannot supersede the current floor.
    // Once we understand a revision its saved version pair can go.
    for (const own of [{ ...base, workspaces: base.workspaces.map(beforeFolders), version: 16, minVersion: 16 }, { ...base, newer: { version: DECK_STATE_VERSION, minVersion: DECK_MIN_READER } }]) {
      const read = okDeck(JSON.stringify(own));
      expect(read.newer).toBeNull();
      const written = JSON.parse(serializeDeck(read.state, read.docExtras, read.newer));
      expect(written).toMatchObject({ version: DECK_STATE_VERSION, minVersion: DECK_MIN_READER });
      expect(written).not.toHaveProperty("newer");
    }
  });

  it("writes the revision and floor it owns over any extra of those names", () => {
    const chief: DeckState = {
      ...teamState,
      workspaces: [{ ...teamState.workspaces[0], panes: [{ ...teamState.workspaces[0].panes[0], team: { teamId: "team-1", role: "lead", roleId: "chief" } }] }],
    };
    const written = JSON.parse(serializeDeck(chief, { version: 99, minVersion: 1, kept: true }));
    expect([written.version, written.minVersion, written.kept]).toEqual([DECK_STATE_VERSION, DECK_MIN_READER, true]);
  });

  it("takes a role beside an address written as anything but a role's id as damage, and null as none", () => {
    // Nobody can say what such a value named, and read as none the place
    // would sit as the built-in its address spells, with that role's powers.
    const written = (roleId: string) => serializeDeck(teamState).replace('{"teamId":"team-1","role":"lead"}', `{"teamId":"team-1","role":"lead","roleId":${roleId}}`);
    for (const broken of ["7", '" "', '["chief"]']) {
      expect(hydrateDeck(written(broken)).kind, broken).toBe("corrupt");
    }
    // Null can only mean none — what the deck holds for such a place.
    expect(okDeck(written("null")).state.workspaces[0].panes[0].team.roleId).toBeNull();
    expect(okDeck(written('" chief "')).state.workspaces[0].panes[0].team.roleId).toBe("chief");
  });

  it("trims a hand-edited name and role on the way in, and saves them trimmed", () => {
    // Every write stores a name and a role trimmed; a document edited by
    // hand did not go through one. Read trimmed, " api " is the team called "api" to every
    // reader — and the next save writes what was read, so the padding is
    // gone from the file rather than kept as a second spelling. A team whose
    // name is only space has no name, and is no team: the file quarantines.
    const json = serializeDeck(teamState)
      .replace(API, '{"id":"team-1","name":" api ","source":{"folderId":"root"},"cwd":"/r"}')
      .replace('{"teamId":"team-1","role":"lead"}', '{"teamId":"team-1","role":" lead "}');
    const restored = okDeck(json).state;
    expect(restored.workspaces[0].panes[0].team).toEqual({ teamId: "team-1", role: "lead", roleId: null });
    expect(restored.workspaces[0].teams).toEqual([{ id: "team-1", name: "api", source: { folderId: "root" }, location: { kind: "attached", cwd: "/r" } }]);
    expect(serializeDeck(restored)).toContain(API);
    expect(serializeDeck(restored)).toContain('{"teamId":"team-1","role":"lead"}');
    const nameless = serializeDeck(teamState).replace(API, '{"id":"team-1","name":"  ","source":{"folderId":"root"},"cwd":"/r"}');
    expect(hydrateDeck(nameless).kind).toBe("corrupt");
  });

  it("takes a team with no directory and no create as damage — every team is born with one", () => {
    for (const placeless of [
      '{"id":"team-1","name":"api","source":null}',
      // A branch alone names no directory.
      '{"id":"team-1","name":"api","source":null,"branch":"kd/1"}',
    ]) {
      expect(hydrateDeck(serializeDeck(teamState).replace(API, placeless)).kind, placeless).toBe("corrupt");
    }
    // A create in flight is a placement: it comes back as it was.
    const creating = '{"id":"team-1","name":"api","provisioning":{"repo":"/r","path":"/r/.wt/1","index":1}}';
    expect(hydrateDeck(serializeDeck(teamState).replace(API, creating)).kind).toBe("ok");
  });

  it("turns away a v10 file — older than this build reads — rather than climbing it", () => {
    // The document a v10 build wrote, verbatim: membership by name, the
    // directory on each pane. Every deck since 0.22.0 is v11 or later.
    const v10 = JSON.stringify({
      version: 10,
      minVersion: 1,
      activeId: "ws-1",
      focusByWs: {},
      selectByWs: {},
      workspaces: [
        {
          id: "ws-1",
          name: "a",
          cwd: "/r",
          worktreeBaseDir: null,
          panes: [{ id: "pane-1", agentType: "claude", branch: "main", team: { name: "api", role: "lead" } }],
        },
      ],
    });
    expect(hydrateDeck(v10)).toEqual({ kind: "tooOld", version: 10 });
    // The oldest it reads comes back like any other.
    const v11 = JSON.stringify({
      version: 11,
      minVersion: 11,
      activeId: "ws-1",
      workspaces: [
        {
          id: "ws-1",
          name: "a",
          cwd: "/r",
          worktreeBaseDir: null,
          teams: [{ id: "team-1", name: "api", cwd: "/r", branch: "main" }],
          panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead" } }],
        },
      ],
    });
    const saved = JSON.parse(serializeDeck(okDeck(v11).state));
    expect(saved.version).toBe(DECK_STATE_VERSION);
    expect(saved.minVersion).toBe(DECK_MIN_READER);
  });
});

describe("pane remote endpoint across a restart", () => {
  const remoteState: DeckState = {
    workspaces: [
      {
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "a",
        folders: [{ id: "root", path: "/r" }],
        worktreeBaseDir: null,
        teams: [{ id: "team-r", name: "a", location: { kind: "attached", cwd: "/r" } }],
        panes: [
          {
            id: "pane-1",
            agentType: "codex",
            team: { teamId: "team-r", role: "lead", roleId: null },
            location: { kind: "remote", endpoint: "ws://vps:4500" },
          },
          { id: "pane-2", agentType: "claude", team: { teamId: "team-r", role: "impl-1", roleId: null } },
        ],
      },
    ],
    activeId: "ws-1",
    recentTeams: [],
    journal: emptyJournal,
    viewByWs: {},
  };

  it("round-trips the endpoint and keeps a local pane sparse", () => {
    const json = serializeDeck(remoteState);
    // Exactly one pane carries the key on disk — undefined never lands.
    expect(json.match(/"remoteEndpoint"/g)).toHaveLength(1);
    const [remote, local] = okDeck(json).state.workspaces[0].panes;
    expect(remote.location).toEqual({ kind: "remote", endpoint: "ws://vps:4500" });
    expect(local.location).toBeUndefined();
  });

  it("drops a non-string endpoint to absent (tolerant read)", () => {
    const json = serializeDeck(remoteState).replace(
      '"remoteEndpoint":"ws://vps:4500"',
      '"remoteEndpoint":123',
    );
    const [pane] = okDeck(json).state.workspaces[0].panes;
    expect(pane.location).toBeUndefined();
  });
});

describe("hydrateDeck — unusable input", () => {
  it("rejects non-JSON, wrong versions and malformed shapes", () => {
    expect(hydrateDeck("not json").kind).toBe("corrupt");
    // No usable floor declared and no numeric... a bare version 99 declares
    // floor 99 → parked, not corrupted.
    expect(
      hydrateDeck(JSON.stringify({ version: 99, workspaces: [] })).kind,
    ).toBe("incompatible");
    expect(hydrateDeck(JSON.stringify({ version: DECK_STATE_VERSION, minVersion: 15 })).kind).toBe("corrupt");
    // A workspace without its list of folders is unusable — quarantine the whole file.
    expect(
      hydrateDeck(
        JSON.stringify({
          version: DECK_STATE_VERSION,
          minVersion: 15,
          activeId: "",
          workspaces: [{ id: "ws-1", name: "x", panes: [] }],
        }),
      ).kind,
    ).toBe("corrupt");
  });

  it("rejects a workspace with more panes on a team than a team holds", () => {
    // Every way onto a team stops at MAX_PANES, so a team past it is a
    // hand-edited deck no build wrote. Unusable → quarantine, like any
    // malformed shape.
    const panes = Array.from({ length: 17 }, (_, i) => ({
      id: `pane-${i + 1}`,
      agentType: "claude",
      start: { kind: "fixed", cwd: "/x" },
      team: { teamId: "team-1", role: `r${i + 1}` },
    }));
    expect(
      hydrateDeck(
        JSON.stringify({
          version: DECK_STATE_VERSION,
          minVersion: 15,
          activeId: "ws-1",
          workspaces: [
            { id: "ws-1", name: "x", folders: [{ id: "root", path: "/x" }], worktreeBaseDir: null, teams: [{ id: "team-1", name: "x", source: { folderId: "root" }, cwd: "/x" }], panes },
          ],
        }),
      ).kind,
    ).toBe("corrupt");
  });

  it("rejects duplicate workspace ids", () => {
    expect(
      hydrateDeck(
        JSON.stringify({
          version: DECK_STATE_VERSION,
          minVersion: 15,
          activeId: "ws-1",
          workspaces: [
            {
              id: "ws-1",
              name: "first",
              folders: [{ id: "root", path: "/first" }],
              worktreeBaseDir: null,
              panes: [],
            },
            {
              id: "ws-1",
              name: "duplicate",
              folders: [{ id: "root", path: "/second" }],
              worktreeBaseDir: null,
              panes: [],
            },
          ],
        }),
      ).kind,
    ).toBe("corrupt");
  });

  it("restores a pane of EVERY cataloged agent type", () => {
    // The id set is open (any string restores) — this pins the three
    // built-in ids' round-trip explicitly all the same.
    for (const id of ["claude", "opencode", "codex"]) {
      const restored = okDeck(deckOf(DECK_STATE_VERSION, [{ id: "pane-1", agentType: id }]));
      expect(restored.state.workspaces[0].panes[0].agentType).toBe(id);
    }
  });

  /** A document of `version` whose panes sit on its root team, as every
   * build from v11 on wrote them. */
  function deckOf(version: number, panes: Record<string, unknown>[]): string {
    const ws = {
      id: "ws-1",
      name: "x",
      folders: [{ id: "root", path: "/x" }],
      worktreeBaseDir: null,
      teams: [{ id: "team-r", name: "x", cwd: "/x", source: { folderId: "root" } }],
      panes: panes.map((pane, i) => ({ start: { kind: "fixed", cwd: "/x" }, team: { teamId: "team-r", role: `r${i}` }, ...pane })),
    };
    return JSON.stringify({ version, minVersion: 11, activeId: "ws-1", workspaces: [version < 19 ? beforeFolders(ws) : ws] });
  }

  it("restores a pane an older build wrote without an agent as the one it meant", () => {
    const restored = okDeck(deckOf(13, [{ id: "pane-1" }]));
    expect(restored.state.workspaces[0].panes).toEqual([
      expect.objectContaining({ id: "pane-1", agentType: "claude" }),
    ]);
  });

  it("reads a current pane that names no agent as a malformed one — no agent is assumed for it", () => {
    // The same verdict as a pane without an id: since v14 the file itself
    // names every pane's agent, so one that does not was not written so.
    for (const agentType of [undefined, "", 7]) {
      const json = deckOf(DECK_STATE_VERSION, [{ id: "pane-1", agentType }, { id: "pane-2", agentType: "codex" }]);
      expect(hydrateDeck(json).kind).toBe("corrupt");
    }
  });

  it("always writes the pane's agent", () => {
    const written = JSON.parse(serializeDeck(state));
    for (const ws of written.workspaces) {
      for (const pane of ws.panes) expect(typeof pane.agentType).toBe("string");
    }
  });
});

describe("hydrateDeck — tolerated degradations", () => {
  // A v11 document: its top-level view maps move inside the workspace on
  // the way in (v12), and are then read against what the workspace holds.
  const json = JSON.stringify({
    version: 11,
    minVersion: 11,
    activeId: "ws-gone",
    focusByWs: { "ws-1": "pane-gone", "ws-gone": "pane-1" },
    selectByWs: { "ws-1": "pane-1" },
    // A team the workspace no longer has: read as the cards level, not as
    // an open nothing.
    teamOpenByWs: { "ws-1": "team-gone", "ws-gone": "team-1" },
    workspaces: [
      {
        id: "ws-1",
        name: "x",
        cwd: "/x",
        worktreeBaseDir: null,
        teams: [{ id: "team-r", name: "x", cwd: "/x" }],
        panes: [{ id: "pane-1", agentType: "some-future-agent", team: { teamId: "team-r", role: "lead" } }],
      },
    ],
  });
  const restored = okDeck(json);

  it("resolves a stale activeId to an existing workspace", () => {
    expect(restored.state.activeId).toBe("ws-1");
  });

  it("drops focus/selection/open-team entries pointing at unknown ids", () => {
    // Both focus entries and both open-team entries point at unknown ids
    // and vanish; the valid selection remains, so ws-1's view is select-only.
    expect(restored.state.viewByWs).toEqual({ "ws-1": { select: "pane-1" } });
  });

  it("keeps an unknown agentType verbatim — the id set is open", () => {
    // Hydration runs before plugin bootstrap, so it cannot know the catalog.
    // The id survives; a pane whose plugin is absent explains itself at
    // render time instead of silently resuming a default agent.
    expect(restored.state.workspaces[0].panes[0].agentType).toBe(
      "some-future-agent",
    );
  });

  it("drops a persisted maximize that no longer resolves (solo workspace)", () => {
    // Decks written before the closeAgent fix can carry a focus key on a
    // solo workspace; restoring it verbatim would maximize the wrong pane
    // as soon as a second pane is added.
    const stale = okDeck(
      JSON.stringify({
        version: 11,
        minVersion: 11,
        activeId: "ws-1",
        focusByWs: { "ws-1": "pane-1" },
        selectByWs: {},
        workspaces: [
          {
            id: "ws-1",
            name: "x",
            cwd: "/x",
            worktreeBaseDir: null,
            teams: [{ id: "team-r", name: "x", cwd: "/x" }],
            panes: [{ id: "pane-1", team: { teamId: "team-r", role: "lead" } }],
          },
        ],
      }),
    );
    expect(stale.state.viewByWs).toEqual({});
  });
});

describe("a workspace's view, inside it (v12)", () => {
  const ws = (id: string, view?: unknown) => ({
    id,
    name: id,
    folders: [{ id: "root", path: `/${id}` }],
    worktreeBaseDir: null,
    teams: [{ id: `team-${id}`, name: "t", cwd: `/${id}`, source: { folderId: "root" } }],
    panes: [
      { id: `pane-${id}-a`, agentType: "claude", start: { kind: "fixed", cwd: `/${id}` }, team: { teamId: `team-${id}`, role: "lead" } },
      { id: `pane-${id}-b`, agentType: "claude", start: { kind: "fixed", cwd: `/${id}` }, team: { teamId: `team-${id}`, role: "impl-1" } },
    ],
    ...(view !== undefined && { view }),
  });
  const doc = (workspaces: unknown[], top: Record<string, unknown> = {}) =>
    JSON.stringify({ version: DECK_STATE_VERSION, minVersion: 11, activeId: "ws-1", ...top, workspaces });

  it("writes each workspace's durable view inside it, sparse — and no top-level map", () => {
    const deck = okDeck(doc([ws("ws-1", { focus: ["pane-ws-1-a"], select: "pane-ws-1-b", teamOpen: "team-ws-1" }), ws("ws-2")]));
    const saved = JSON.parse(
      serializeDeck({ ...deck.state, viewByWs: { ...deck.state.viewByWs, "ws-2": { dock: true, minimized: ["pane-ws-2-a"] } } }),
    );
    expect(saved.workspaces[0].view).toEqual({ focus: ["pane-ws-1-a"], select: "pane-ws-1-b", teamOpen: "team-ws-1" });
    // Only session state: no view written at all.
    expect(saved.workspaces[1]).not.toHaveProperty("view");
    for (const map of ["focusByWs", "selectByWs", "teamOpenByWs"]) expect(saved).not.toHaveProperty(map);
  });

  it("reads each workspace's view against what it holds — a pane or team it lacks is dropped, a focus that no longer resolves too", () => {
    const deck = okDeck(
      doc([
        ws("ws-1", { focus: ["pane-ws-2-a"], select: "pane-ws-1-a", teamOpen: "team-gone" }),
        ws("ws-2", { teamOpen: "team-ws-2", focus: ["pane-ws-2-b"], select: "pane-ws-1-a" }),
        ws("ws-3", "not a view"),
      ]),
    );
    expect(deck.state.viewByWs).toEqual({
      "ws-1": { select: "pane-ws-1-a" },
      "ws-2": { teamOpen: "team-ws-2", focus: ["pane-ws-2-b"] },
    });
    // A spotlight on a team of one never maximizes, so it is read as none.
    const solo = okDeck(
      doc([{ ...ws("ws-1", { focus: ["pane-ws-1-a"] }), panes: [ws("ws-1").panes[0]] }]),
    );
    expect(solo.state.viewByWs).toEqual({});
  });

  it("keeps each team's spotlight across a restart, one per team, and drops one on a team of one", () => {
    const twoTeams = {
      ...ws("ws-1"),
      teams: [
        { id: "team-a", name: "a", cwd: "/a", source: null },
        { id: "team-b", name: "b", cwd: "/b", source: null },
        { id: "team-c", name: "c", cwd: "/c", source: null },
      ],
      panes: [
        { id: "a-1", start: { kind: "fixed", cwd: "/a" }, agentType: "claude", team: { teamId: "team-a", role: "lead" } },
        { id: "a-2", start: { kind: "fixed", cwd: "/a" }, agentType: "claude", team: { teamId: "team-a", role: "impl-1" } },
        { id: "b-1", start: { kind: "fixed", cwd: "/b" }, agentType: "claude", team: { teamId: "team-b", role: "lead" } },
        { id: "b-2", start: { kind: "fixed", cwd: "/b" }, agentType: "claude", team: { teamId: "team-b", role: "impl-1" } },
        { id: "c-1", start: { kind: "fixed", cwd: "/c" }, agentType: "claude", team: { teamId: "team-c", role: "lead" } },
      ],
    };
    // b-2 is a second spotlight on team-b, written by hand: the first stands.
    const deck = okDeck(doc([{ ...twoTeams, view: { focus: ["a-2", "b-1", "b-2", "c-1", 7], teamOpen: "team-b" } }]));
    expect(deck.state.viewByWs).toEqual({ "ws-1": { focus: ["a-2", "b-1"], teamOpen: "team-b" } });
    expect(JSON.parse(serializeDeck(deck.state)).workspaces[0].view).toEqual({ focus: ["a-2", "b-1"], teamOpen: "team-b" });
  });

  it("takes a v12 file's one focus as that team's spotlight", () => {
    const deck = okDeck(
      JSON.stringify({ version: 12, minVersion: 11, activeId: "ws-1", workspaces: [beforeFolders(ws("ws-1", { focus: "pane-ws-1-b" }))] }),
    );
    expect(deck.state.viewByWs).toEqual({ "ws-1": { focus: ["pane-ws-1-b"] } });
  });

  it("carries a newer revision's view fields through a save, and drops session-only ones a hand edit wrote", () => {
    const deck = okDeck(doc([ws("ws-1", { select: "pane-ws-1-a", future: { x: 1 }, dock: true, dockTab: {} })]));
    expect(deck.state.viewByWs["ws-1"]).toEqual({ select: "pane-ws-1-a", extras: { future: { x: 1 } } });
    expect(JSON.parse(serializeDeck(deck.state)).workspaces[0].view).toEqual({ future: { x: 1 }, select: "pane-ws-1-a" });
    // A view that holds only a newer field stands on its own.
    expect(okDeck(doc([ws("ws-1", { future: 2 })])).state.viewByWs).toEqual({ "ws-1": { extras: { future: 2 } } });
  });

  it("keeps the folded epics in the view — non-empty strings, each once at its latest place — and writes none when none is folded", () => {
    // Whether a string names an epic is the board's: kept, it matches none.
    const deck = okDeck(doc([ws("ws-1", { foldedEpics: ["u-1", 7, "", "no uid!", "u-2", "u-1"] }), ws("ws-2", { foldedEpics: "u-1" })]));
    expect(deck.state.viewByWs).toEqual({ "ws-1": { foldedEpics: ["no uid!", "u-2", "u-1"] } });
    const saved = JSON.parse(serializeDeck(deck.state));
    expect(saved.workspaces[0].view).toEqual({ foldedEpics: ["no uid!", "u-2", "u-1"] });
    expect(saved.workspaces[1]).not.toHaveProperty("view");
  });

  it("keeps the tasks opened last in the view; a file from before reads as none, and a build that does not know them keeps them", () => {
    const deck = okDeck(doc([ws("ws-1", { recentTasks: ["u-1", 7, "", "u-2"], fromLater: { kept: true } }), ws("ws-2", { foldedEpics: ["u-3"] })]));
    expect(deck.state.viewByWs).toEqual({ "ws-1": { recentTasks: ["u-1", "u-2"], extras: { fromLater: { kept: true } } }, "ws-2": { foldedEpics: ["u-3"] } });
    // An unknown field of a view is written back: what an older build does
    // with this one.
    expect(JSON.parse(serializeDeck(deck.state)).workspaces[0].view).toEqual({ recentTasks: ["u-1", "u-2"], fromLater: { kept: true } });
  });

  it("keeps the teams last on screen at the top, those the deck has; a file from before has none, and none writes no key", () => {
    const recentTeams = ["team-ws-2", 7, "team-gone", "team-ws-1"];
    const deck = okDeck(doc([ws("ws-1"), ws("ws-2")], { recentTeams }));
    expect([deck.state.recentTeams, deck.docExtras]).toEqual([["team-ws-2", "team-ws-1"], {}]);
    expect(okDeck(serializeDeck(deck.state, deck.docExtras)).state.recentTeams).toEqual(["team-ws-2", "team-ws-1"]);
    const before = okDeck(doc([ws("ws-1")]));
    expect(before.state.recentTeams).toEqual([]);
    expect(JSON.parse(serializeDeck(before.state))).not.toHaveProperty("recentTeams");
  });

  it("keeps what the Tasks list is grouped by; a file from before, and a word it does not know, read as by status", () => {
    const deck = okDeck(doc([ws("ws-1", { tasksBy: "parent" }), ws("ws-2", { foldedEpics: ["u-3"] }), ws("ws-3", { tasksBy: "moon" }), ws("ws-4", { tasksBy: "status" })]));
    expect(deck.state.viewByWs).toEqual({ "ws-1": { tasksBy: "parent" }, "ws-2": { foldedEpics: ["u-3"] } });
    const saved = JSON.parse(serializeDeck(deck.state)).workspaces.map((one: { view?: unknown }) => one.view);
    expect(saved).toEqual([{ tasksBy: "parent" }, { foldedEpics: ["u-3"] }, undefined, undefined]);
  });

  it("keeps the groups folded on each team's board — none folded is a choice too — and drops a team the workspace has not", () => {
    const folded = { "team-ws-1": ["todo", 7, "", "parked", "todo"], "team-gone": ["done"] };
    const deck = okDeck(doc([ws("ws-1", { foldedGroups: folded }), ws("ws-2", { foldedGroups: { "team-ws-2": [], all: ["done"] } })]));
    expect(deck.state.viewByWs).toEqual({
      "ws-1": { foldedGroups: { "team-ws-1": ["parked", "todo"] } },
      "ws-2": { foldedGroups: { "team-ws-2": [], all: ["done"] } },
    });
    expect(okDeck(serializeDeck(deck.state)).state.viewByWs).toEqual(deck.state.viewByWs);
    // Nothing that can be read is nothing chosen.
    for (const junk of ["todo", ["todo"], { "team-ws-1": "todo" }, { "team-gone": ["done"] }]) {
      expect(okDeck(doc([ws("ws-1", { foldedGroups: junk })])).state.viewByWs).toEqual({});
    }
  });

  it("takes a v11 file's top-level maps into the workspaces they name", () => {
    const deck = okDeck(
      JSON.stringify({
        version: 11,
        minVersion: 11,
        activeId: "ws-1",
        focusByWs: { "ws-1": "pane-ws-1-a" },
        selectByWs: { "ws-1": "pane-ws-1-b", "ws-2": "pane-ws-2-a", "ws-gone": "pane-x" },
        teamOpenByWs: { "ws-2": "team-ws-2" },
        workspaces: [ws("ws-1"), ws("ws-2")].map(beforeFolders),
      }),
    );
    expect(deck.state.viewByWs).toEqual({
      "ws-1": { focus: ["pane-ws-1-a"], select: "pane-ws-1-b" },
      "ws-2": { select: "pane-ws-2-a", teamOpen: "team-ws-2" },
    });
    expect(deck.docExtras).toEqual({});
  });

  it("drops a top-level view map beside a v12 document — never carried as an extra, never written back", () => {
    const deck = okDeck(doc([ws("ws-1", { select: "pane-ws-1-a" })], { focusByWs: { "ws-1": "pane-ws-1-b" }, selectByWs: {}, teamOpenByWs: {} }));
    expect(deck.docExtras).toEqual({});
    expect(deck.state.viewByWs).toEqual({ "ws-1": { select: "pane-ws-1-a" } });
    const saved = JSON.parse(serializeDeck(deck.state, deck.docExtras));
    for (const map of ["focusByWs", "selectByWs", "teamOpenByWs"]) expect(saved).not.toHaveProperty(map);
  });
});

describe("provisioning panes across a restart", () => {
  const provisioningState: DeckState = {
    workspaces: [
      {
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "deck",
        folders: [{ id: "root", path: "/repo" }],
        worktreeBaseDir: "/wt",
        teams: [
          {
            id: "team-1",
            name: "deck",
            location: {
              kind: "provisioning",
              intent: { repo: "/repo", path: "/wt/deck-1", base: "develop", index: 1 },
              error: "fatal: mid-create failure",
            },
          },
        ],
        panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead", roleId: null } }],
      },
    ],
    activeId: "ws-1",
    recentTeams: [],
    journal: emptyJournal,
    viewByWs: {},
  };
  const teamCard = (deck: HydratedDeck) => {
    const ws = deck.state.workspaces[0];
    return paneProvisioning(ws, ws.panes[0]);
  };

  it("persists the intent, never the runtime error, and restores a create in flight as it was", () => {
    const json = serializeDeck(provisioningState);
    expect(json).not.toContain("mid-create failure");
    const deck = okDeck(json);
    expect(teamCard(deck)).toEqual({
      kind: "provisioning",
      // The picked base survives the restart, so the machine's settling
      // recreates the worktree from the same fork point.
      intent: { repo: "/repo", path: "/wt/deck-1", base: "develop", index: 1 },
    });
    expect(deck.state.workspaces[0].panes[0].idle).toEqual({ reason: "parked" });
  });

  it("reads an intent an older build saved with the workspace name inside, and drops it on the next save", () => {
    // Every intent used to carry the workspace's name for the auto branch
    // name. The name is read live at create time now, so the stored one is
    // not a source for anything: it must neither reject the card nor come
    // back as part of it — and it leaves the file the first time this build
    // saves, rather than riding along as an extra.
    const doc = JSON.parse(serializeDeck(provisioningState));
    doc.workspaces[0].teams[0].provisioning.workspace = "deck";
    const deck = okDeck(JSON.stringify(doc));
    expect(teamCard(deck)).not.toBeNull();
    expect(teamCard(deck)?.intent).not.toHaveProperty("workspace");
    expect(deck.state.workspaces[0].teams?.[0].extras).toBeUndefined();
    expect(serializeDeck(deck.state)).not.toContain('"workspace":');
  });

  it("keeps a fork card in flight, team and member, for the machine to settle", () => {
    // A fork in flight is in the lifecycle's journal, and the machine rolls
    // it back at boot — its team and pane go by the machine's own deck
    // commands. The deck keeps what it has until then.
    const forkState: DeckState = {
      ...provisioningState,
      workspaces: [
        {
          ...provisioningState.workspaces[0],
          teams: [
            {
              id: "team-1",
              name: "fork",
              location: {
                kind: "provisioning",
                intent: { repo: "/repo", path: "/wt/fork-1", branch: "fork/x", index: 1 },
                fork: true,
              },
            },
          ],
          panes: [{ id: "pane-1", agentType: "opencode", team: { teamId: "team-1", role: "lead", roleId: null } }],
        },
      ],
    };
    expect(serializeDeck(forkState)).toContain("fork-1");
    const restored = okDeck(serializeDeck(forkState)).state.workspaces[0];
    expect(restored.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
    expect(restored.teams?.map((team) => team.id)).toEqual(["team-1"]);
  });

  it("a RESOLVED fork team (no provisioning) persists normally — the filter isn't over-broad", () => {
    const resolved: DeckState = {
      ...provisioningState,
      workspaces: [
        {
          ...provisioningState.workspaces[0],
          teams: [
            { id: "team-1", name: "fork", location: { kind: "attached", cwd: "/wt/fork-1", branch: "fork/z" } },
          ],
          panes: [{ id: "pane-1", agentType: "opencode", team: { teamId: "team-1", role: "lead", roleId: null } }],
        },
      ],
    };
    const restored = okDeck(serializeDeck(resolved)).state.workspaces[0];
    expect(restored.panes[0]).toMatchObject({
      agentType: "opencode",
      team: { teamId: "team-1", role: "lead" },
    });
    expect(restored.teams?.[0].location).toEqual({ kind: "attached", cwd: "/wt/fork-1", branch: "fork/z" });
  });

  it("takes a team whose only placement is a malformed intent as damage — it would run nowhere", () => {
    const doc = JSON.parse(serializeDeck(provisioningState));
    doc.workspaces[0].teams[0].provisioning = { repo: 42 };
    expect(hydrateDeck(JSON.stringify(doc)).kind).toBe("corrupt");
  });

  it("does not read a directory written on a PANE — the directory is the team's", () => {
    // No deck this build reads puts a directory on a pane (v11 moved it onto
    // the team): such a field is a key this build does not know, kept
    // verbatim like any other, and the pane runs where its team runs.
    const doc = JSON.parse(serializeDeck(state));
    doc.workspaces[0].panes[0].cwd = "/stale/dir";
    const restored = okDeck(JSON.stringify(doc)).state.workspaces[0];
    expect(restored.panes[0].location).toBeUndefined();
    expect(restored.panes[0].extras).toEqual({ cwd: "/stale/dir" });
    expect(paneExecutionCwd(restored, restored.panes[0])).toBe("/repo/wt-3");
  });
});

describe("workspace plugin slots round-trip", () => {
  const pluginState: DeckState = {
    workspaces: [
      {
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "app",
        folders: [{ id: "root", path: "/repo" }],
        worktreeBaseDir: null,
        // An arbitrary, deeply nested value — the slot's content is the
        // owning plugin's business, never validated by this layer.
        plugins: {
          git: {
            remote: "origin",
            nested: { branches: ["main", "dev"], count: 2 },
          },
        },
        teams: [{ id: "team-r", name: "app", location: { kind: "attached", cwd: "/repo" } }],
        panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-r", role: "lead", roleId: null } }],
      },
    ],
    activeId: "ws-1",
    recentTeams: [],
    journal: emptyJournal,
    viewByWs: {},
  };

  it("persists and restores an arbitrary nested slot value verbatim", () => {
    const restored = okDeck(serializeDeck(pluginState));
    expect(restored.state.workspaces[0].plugins).toEqual(
      pluginState.workspaces[0].plugins,
    );
  });

  it("a workspace without any plugin state stays without the field (sparse)", () => {
    const bare: DeckState = {
      ...pluginState,
      workspaces: [{ ...pluginState.workspaces[0], plugins: undefined }],
    };
    expect(serializeDeck(bare)).not.toContain('"plugins"');
    expect(
      okDeck(serializeDeck(bare)).state.workspaces[0].plugins,
    ).toBeUndefined();
  });

  it("drops a non-object plugins bag while the rest of the workspace survives", () => {
    const doc = JSON.parse(serializeDeck(pluginState));
    doc.workspaces[0].plugins = "not an object";
    const restored = okDeck(JSON.stringify(doc));
    expect(restored.state.workspaces[0].plugins).toBeUndefined();
    expect(restored.state.workspaces[0].panes[0].id).toBe("pane-1");
  });
});

describe("a workspace's retired setup command", () => {
  it("a retired setup command rides along untouched, whatever its shape", () => {
    // Nothing runs it any more — the create-time agent batch was its only
    // runner — but it is still the user's file. Unknown to the build, of any
    // type, it survives load-and-save verbatim and takes no workspace with it.
    const doc = {
      version: 18,
      minVersion: 1,
      activeId: "ws-1",
      focusByWs: {},
      selectByWs: {},
      workspaces: [
        {
          id: "ws-1",
          name: "app",
          cwd: "/repo",
          worktreeBaseDir: null,
          setup: "pnpm i",
          teams: [{ id: "team-a", name: "app", cwd: "/repo" }],
          panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-a", role: "lead" } }],
        },
        {
          id: "ws-2",
          name: "site",
          cwd: "/site",
          worktreeBaseDir: null,
          setup: 42,
          teams: [{ id: "team-s", name: "site", cwd: "/site" }],
          panes: [{ id: "pane-2", agentType: "claude", team: { teamId: "team-s", role: "lead" } }],
        },
      ],
    };
    const restored = okDeck(JSON.stringify(doc));
    expect(restored.state.workspaces[0].extras?.setup).toBe("pnpm i");
    expect(restored.state.workspaces[0].panes[0].id).toBe("pane-1");
    expect(restored.state.workspaces[1].extras?.setup).toBe(42);

    const again = okDeck(serializeDeck(restored.state, restored.docExtras));
    expect(again.state.workspaces[0].extras?.setup).toBe("pnpm i");
    expect(again.state.workspaces[1].extras?.setup).toBe(42);
  });

  it("a workspace that never had one is never given one", () => {
    const bareState: DeckState = {
      workspaces: [
        {
          id: "ws-1",
          instance: createWorkspaceInstance(),
          name: "app",
          folders: [{ id: "root", path: "/repo" }],
          worktreeBaseDir: null,
          panes: [],
        },
      ],
      activeId: "ws-1",
      recentTeams: [],
      journal: emptyJournal,
      viewByWs: {},
    };
    expect(serializeDeck(bareState)).not.toContain('"setup"');
  });

});

describe("schema revisions and the compatibility floor", () => {
  it("writes the current revision and its floor", () => {
    const out = JSON.parse(serializeDeck(state));
    expect(out.version).toBe(DECK_STATE_VERSION);
    expect(out.minVersion).toBe(DECK_MIN_READER);
  });

  it("round-trips a NEWER revision's unknown fields at every level", () => {
    const future = {
      version: DECK_STATE_VERSION + 1,
      minVersion: 15,
      activeId: "ws-1",
      futureDocField: [1, 2],
      workspaces: [
        {
          id: "ws-1",
          name: "x",
          folders: [{ id: "root", path: "/x" }],
          worktreeBaseDir: null,
          futureWsField: { a: 1 },
          teams: [{ id: "team-r", name: "x", cwd: "/x", source: { folderId: "root" } }],
          panes: [{ id: "pane-1", agentType: "claude", team: { teamId: "team-r", role: "lead" }, start: { kind: "fixed", cwd: "/x" }, futurePaneField: "keep me" }],
        },
      ],
    };
    const restored = okDeck(JSON.stringify(future));
    const saved = JSON.parse(
      serializeDeck(restored.state, restored.docExtras),
    );
    // Saved by THIS build (its revision), with the future's fields intact.
    expect(saved.version).toBe(DECK_STATE_VERSION);
    expect(saved.futureDocField).toEqual([1, 2]);
    expect(saved.workspaces[0].futureWsField).toEqual({ a: 1 });
    expect(saved.workspaces[0].panes[0].futurePaneField).toBe("keep me");
  });

  it("parks (not corrupts) a deck whose floor is above this build", () => {
    // Derived from the current revision, not a literal: a hard-coded "next"
    // version silently becomes readable the moment the ladder catches up.
    const future = DECK_STATE_VERSION + 1;
    const result = hydrateDeck(
      JSON.stringify({
        version: future,
        minVersion: future,
        activeId: "",
        focusByWs: {},
        selectByWs: {},
        workspaces: [],
      }),
    );
    expect(result).toEqual({
      kind: "incompatible",
      version: future,
      minVersion: future,
    });
  });

  it("a missing or non-numeric version is corrupt", () => {
    expect(
      hydrateDeck(
        JSON.stringify({ activeId: "", focusByWs: {}, selectByWs: {}, workspaces: [] }),
      ).kind,
    ).toBe("corrupt");
    expect(
      hydrateDeck(
        JSON.stringify({ version: "1", activeId: "", focusByWs: {}, selectByWs: {}, workspaces: [] }),
      ).kind,
    ).toBe("corrupt");
  });
});

describe("the retired rail expansion map", () => {
  it("is dropped on read and never written back", () => {
    // Which workspaces the old rail listed teams under means nothing to the
    // strip; an older file's map must not ride along as an unknown extra.
    const doc = recordOf(JSON.parse(serializeDeck(state)), "record");
    doc.railExpandedByWs = { [state.workspaces[0].id]: true };
    const restored = okDeck(JSON.stringify(doc));
    expect(serializeDeck(restored.state, restored.docExtras)).not.toContain("railExpandedByWs");
  });
});

describe("deckImmediateKey", () => {
  const pane = (over: Partial<Pane> = {}): Pane => ({
    id: "pane-1",
    agentType: "claude",
    team: { teamId: "team-r", role: "lead", roleId: null },
    ...over,
  });
  const deckOf = (panes: Pane[], over: Partial<DeckState["workspaces"][number]> = {}) => ({
    workspaces: [
      {
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "keepdeck",
        folders: [{ id: "root", path: "/repo" }],
        worktreeBaseDir: null,
        teams: [{ id: "team-r", name: "keepdeck", location: { kind: "attached" as const, cwd: "/repo" } }],
        panes,
        ...over,
      },
    ],
  });
  const base = deckImmediateKey(deckOf([pane()]));

  it("changes when a session binding changes", () => {
    const bound = deckImmediateKey(deckOf([pane({ session: { id: "s-1", boundAt: "2026-11-16T00:00:00.000Z" } })]));
    expect(bound).not.toBe(base);
    expect(deckImmediateKey(deckOf([pane({ session: { id: "s-2", boundAt: "2026-11-16T00:00:00.000Z" } })]))).not.toBe(bound);
  });

  it("changes when a worktree create is in flight for the pane's team", () => {
    const teams: Team[] = [
      {
        id: "team-1",
        name: "api",
        location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/1", index: 1 } },
      },
    ];
    const creating = deckOf([pane({ team: { teamId: "team-1", role: "lead", roleId: null } })], { teams });
    const settled = deckOf([pane({ team: { teamId: "team-1", role: "lead", roleId: null } })], {
      teams: [{ ...teams[0], location: { kind: "attached", cwd: "/wt/1" } }],
    });
    expect(deckImmediateKey(creating)).not.toBe(deckImmediateKey(settled));
  });

  it("ignores renames and session-only idle markers", () => {
    expect(deckImmediateKey(deckOf([pane({ idle: { reason: "suspended", at: "2026-11-16T00:00:00.000Z" } })]))).toBe(base);
    expect(deckImmediateKey(deckOf([pane()], { name: "renamed" }))).toBe(base);
    expect(deckImmediateKey(deckOf([pane({ idle: { reason: "parked" } })]))).toBe(base);
  });
});

describe("the archive marker on disk", () => {
  const AT = "2026-11-16T10:00:00.000Z";
  const doc = (archived: unknown, extra: Record<string, unknown> = {}) =>
    JSON.stringify({
      version: DECK_STATE_VERSION,
      activeId: "ws-1",
      workspaces: [
        { id: "ws-1", name: "put away", folders: [{ id: "root", path: "/a" }], worktreeBaseDir: null, panes: [], ...(archived !== undefined && { archived }) },
        { id: "ws-2", name: "in use", folders: [{ id: "root", path: "/b" }], worktreeBaseDir: null, panes: [] },
      ],
      ...extra,
    });
  const markerOf = (json: string) => okDeck(json).state.workspaces[0].archived;

  it("round-trips whole, warnings included", () => {
    const marker = { at: AT, phase: "archived", warnings: { reaps: ["pane-1"], disarm: true } };
    const hydrated = okDeck(doc(marker));
    expect(hydrated.state.workspaces[0].archived).toEqual(marker);
    const saved = JSON.parse(serializeDeck(hydrated.state));
    expect(saved.workspaces[0].archived).toEqual(marker);
    // Owned, not carried: it does not also ride the extras.
    expect(hydrated.state.workspaces[0].extras).toBeUndefined();
  });

  it("a workspace in use writes no marker at all", () => {
    const saved = JSON.parse(serializeDeck(okDeck(doc(undefined)).state));
    expect(saved.workspaces.map((ws: Record<string, unknown>) => "archived" in ws)).toEqual([false, false]);
  });

  it("a marker this build cannot read fails CLOSED: put away, still archiving", () => {
    expect(markerOf(doc({ at: AT, phase: "restoring" }))).toEqual({ at: AT, phase: "archiving" });
    expect(markerOf(doc({ at: "yesterday", phase: "archived" }))).toEqual({
      at: new Date(0).toISOString(),
      phase: "archiving",
    });
    expect(markerOf(doc({ at: AT, phase: "archived", warnings: { reaps: "pane-1", disarm: false } }))).toEqual({
      at: AT,
      phase: "archiving",
    });
    expect(markerOf(doc({ at: AT, phase: "archived", warnings: { reaps: [], disarm: "no" } }))).toEqual({
      at: AT,
      phase: "archiving",
    });
    expect(markerOf(doc(true))).toEqual({ at: new Date(0).toISOString(), phase: "archiving" });
    expect(markerOf(doc(null))).toEqual({ at: new Date(0).toISOString(), phase: "archiving" });
    // And it is written back as what it now is: an archive to finish.
    const saved = JSON.parse(serializeDeck(okDeck(doc({ at: AT, phase: "restoring" })).state));
    expect(saved.workspaces[0].archived).toEqual({ at: AT, phase: "archiving" });
  });

  it("never opens on an archived workspace", () => {
    expect(okDeck(doc({ at: AT, phase: "archived" })).state.activeId).toBe("ws-2");
    const allPut = JSON.stringify({
      version: DECK_STATE_VERSION,
      activeId: "ws-1",
      workspaces: [{ id: "ws-1", name: "a", folders: [{ id: "root", path: "/a" }], worktreeBaseDir: null, panes: [], archived: { at: AT, phase: "archived" } }],
    });
    expect(okDeck(allPut).state.activeId).toBe("");
  });

  it("changes the immediate key on every marker transition", () => {
    const live = okDeck(doc(undefined)).state;
    const archiving = okDeck(doc({ at: AT, phase: "archiving" })).state;
    const archived = okDeck(doc({ at: AT, phase: "archived" })).state;
    const owing = okDeck(doc({ at: AT, phase: "archived", warnings: { reaps: ["pane-1"], disarm: false } })).state;
    const owingDisarm = okDeck(doc({ at: AT, phase: "archived", warnings: { reaps: ["pane-1"], disarm: true } })).state;
    const keys = [live, archiving, archived, owing, owingDisarm].map(deckImmediateKey);
    expect(new Set(keys).size).toBe(keys.length);
  });
});

describe("a workspace's own letters on disk", () => {
  const doc = (mark: unknown) =>
    JSON.stringify({
      version: DECK_STATE_VERSION,
      activeId: "ws-1",
      workspaces: [{ id: "ws-1", name: "web", folders: [{ id: "root", path: "/a" }], worktreeBaseDir: null, panes: [], ...(mark !== undefined && { mark }) }],
    });

  it("round-trips letters the person chose, and absent stays absent", () => {
    const chosen = okDeck(doc("Kd"));
    expect(chosen.state.workspaces[0].mark).toBe("Kd");
    expect(JSON.parse(serializeDeck(chosen.state)).workspaces[0].mark).toBe("Kd");
    expect(chosen.state.workspaces[0].extras).toBeUndefined();
    expect("mark" in JSON.parse(serializeDeck(okDeck(doc(undefined)).state)).workspaces[0]).toBe(false);
  });

  it("reads letters it cannot take as none, rather than refusing the deck", () => {
    expect(okDeck(doc("KDX")).state.workspaces[0].mark).toBeUndefined();
    expect(okDeck(doc(7)).state.workspaces[0].mark).toBeUndefined();
  });
});

describe("the remembered models on disk", () => {
  const doc = (lastModels?: unknown) =>
    JSON.stringify({
      version: DECK_STATE_VERSION,
      activeId: "ws-1",
      workspaces: [{ id: "ws-1", name: "web", folders: [{ id: "root", path: "/a" }], worktreeBaseDir: null, panes: [], lastModels }],
    });

  it("come back as saved, without an entry that names no choice", () => {
    const lastModels = { claude: { id: "opus", effort: "high" }, codex: { id: "gpt" } };
    const read = okDeck(doc({ ...lastModels, kimi: { id: "" }, opencode: "gpt" })).state;
    expect(read.workspaces[0].lastModels).toEqual(lastModels);
    expect(JSON.parse(serializeDeck(read)).workspaces[0].lastModels).toEqual(lastModels);
  });

  it.each([undefined, "opus", {}, { claude: 7 }])("are none for %j, and none are written", (stored) => {
    const read = okDeck(doc(stored)).state;
    expect(read.workspaces).toHaveLength(1);
    expect(read.workspaces[0].lastModels).toBeUndefined();
    expect(serializeDeck(read)).not.toContain("lastModels");
  });
});
