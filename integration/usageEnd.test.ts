import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentUsage } from "@keepdeck/plugin-api";
import { claudeTail } from "../plugins/claude/src/tail";
import { claudeSubagentDirectory, claudeUsageWatches, normalizeClaudeStatusline } from "../plugins/claude/src/usage";
import { claudeUsageProof } from "../plugins/claude/src/usageProof";
import { createDeckActions } from "../src/app/deckActions";
import { createDeckStore } from "../src/app/deckStore";
import { createPaneAttribution } from "../src/app/paneAttribution";
import { createPaneUsage } from "../src/app/paneUsage";
import type { AcceptedBinding } from "../src/app/sessionBinding";
import { createUsageTailsLane } from "../src/app/usageChannelTails";
import { createEndReader } from "../src/app/usageEnd";
import { usageLedger } from "../src/app/usageFeed";
import { createUsageReadings } from "../src/app/usageReadings";
import { seatOnRoot } from "../src/domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../src/domain/workspaceInstance";
import { usageEndAnswered } from "../src/ipc/usageBooking";
import { usageFilesRead, usagePageReads } from "../src/ipc/usageRepair";

/**
 * What an agent writes as it goes, once its pane is gone: the page's half.
 * What the page and the app say to each other of it stands in
 * `usageEnd.json`. The app's half (`src-tauri/src/usage/end_tests.rs`) runs
 * the same commands on the app, with a real process that writes that file, so
 * neither side is tested against its own idea of the other.
 */
interface Said {
  readonly command: string;
  readonly args: unknown;
}
interface Recorded {
  readonly since: readonly Said[];
  readonly ask: unknown;
  readonly read: Said & { readonly answer: { readonly ended: string; readonly reports: readonly unknown[] } };
  readonly answers: readonly (Said & { readonly what: string })[];
}
const recorded: Recorded = JSON.parse(readFileSync(new URL("./usageEnd.json", import.meta.url), "utf8"));

/** The app as the page reaches it: what it was told, and how it answers. */
const app = vi.hoisted(() => {
  const said: { command: string; args: unknown }[] = [];
  const answers = new Map<string, () => Promise<unknown>>();
  const channels: { onmessage: (told: unknown) => void }[] = [];
  const plans = { token: "a secret" as string | null, listeners: new Set<() => void>() };
  return { said, answers, channels, plans };
});
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage: (told: unknown) => void = () => {};
    constructor() {
      app.channels.push(this);
    }
  },
  invoke: (command: string, args?: unknown) => {
    app.said.push({ command, args });
    return app.answers.get(command)?.() ?? Promise.resolve(null);
  },
}));
vi.mock("../src/ipc/log", () => ({ log: { debug: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn() } }));
vi.mock("../src/app/spawnSpecs", () => ({
  peekPaneSpawnSpec: () => (app.plans.token === null ? undefined : { token: app.plans.token }),
  subscribeSpawnSpecs: (listener: () => void) => {
    app.plans.listeners.add(listener);
    return () => app.plans.listeners.delete(listener);
  },
}));

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const at = (time: string) => vi.setSystemTime(`2026-03-04T${time}.000Z`);
const saidBy = (command: string) => app.said.filter((said) => said.command === command);

/** As the plugin declares it. */
const usage: AgentUsage = {
  normalize: normalizeClaudeStatusline,
  tail: { watches: claudeUsageWatches, siblings: claudeSubagentDirectory },
  proof: claudeUsageProof({ readDir: () => Promise.reject(new Error("the file is known")) }),
};

/** A deck with one claude pane, whose files this page follows. */
function followedPane() {
  const store = createDeckStore();
  const deck = createDeckActions(store);
  const pane = { id: "pane-1", agentType: "claude" };
  deck.createWorkspace(seatOnRoot({ id: "ws-1", instance: createWorkspaceInstance(), name: "ws", cwd: "/repo", worktreeBaseDir: null, panes: [pane] }));
  const heard = new Set<(bound: AcceptedBinding) => void>();
  const lane = createUsageTailsLane({
    deck: store,
    attribution: createPaneAttribution({ workspaces: () => store.getSnapshot().workspaces, reports: () => true, swapSources: () => [] }),
    bindings: {
      subscribe(listener) {
        heard.add(listener);
        return () => heard.delete(listener);
      },
    },
    declarations: { current: () => new Map([["claude", usage]]), subscribe: () => () => {} },
    usage: createPaneUsage(),
    limits: { claim: () => {}, anew: () => {} },
    tailOf: () => claudeTail,
    companionOf: () => undefined,
  });
  return {
    async binds(sessionId: string) {
      for (const listener of heard) listener({ paneId: "pane-1", sessionId, transcriptPath: `/made/up/${sessionId}.jsonl` });
      await settle();
    },
    /** As the lifecycle has it done: the plan goes, then the pane, and only
     * then is its process asked to stop. */
    async goes() {
      app.plans.token = null;
      for (const listener of app.plans.listeners) listener();
      store.dispatch({ type: "closeAgent", wsId: "ws-1", paneId: "pane-1", at: "2026-03-04T10:00:20.000Z" });
      await settle();
      expect(store.getSnapshot().workspaces[0]?.panes).toEqual([]);
    },
    dispose: () => lane.dispose(),
  };
}

describe("the end of a claude session's file", () => {
  let stops: (() => void)[] = [];

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    app.answers.set("usage_since", () => Promise.resolve(0));
    app.answers.set("usage_link_session_file", () => Promise.resolve(true));
  });
  afterEach(() => {
    for (const stop of stops) stop();
    stops = [];
    app.said.length = 0;
    app.answers.clear();
    app.plans.token = "a secret";
    vi.useRealTimers();
  });

  /** The page reads what it is asked for, over the channel it has. */
  const asked = async (ask: unknown) => {
    const readings = createUsageReadings({
      onAsk: usageLedger.onAsk,
      agentsLoaded: () => Promise.resolve(),
      files: () => Promise.resolve([]),
      end: createEndReader((agent) => (agent === "claude" ? { usage, status: claudeTail } : null)),
      doors: { pageReads: () => usageLedger.init().then(usagePageReads), filesRead: usageFilesRead, endRead: usageEndAnswered },
    });
    stops.push(() => readings.dispose());
    readings.start();
    await settle();
    app.channels[0]?.onmessage(ask);
    await settle();
  };

  it("is owed by what the page says as it begins to follow each of the pane's files", async () => {
    const pane = followedPane();
    stops.push(() => pane.dispose());
    at("10:00:00");
    await pane.binds("s-1");
    at("10:00:15");
    await pane.binds("s-2");
    expect(saidBy("usage_since")).toEqual(recorded.since.map(({ command, args }) => ({ command, args })));
  });

  it("is read with no pane and no plan left, as its tail read it, and what it holds is handed over", async () => {
    const pane = followedPane();
    stops.push(() => pane.dispose());
    at("10:00:00");
    await pane.binds("s-1");
    await pane.goes();
    at("10:01:00");
    app.answers.set(recorded.read.command, () => Promise.resolve(recorded.read.answer));
    await asked(recorded.ask);
    const { command, args } = recorded.read;
    expect(saidBy(command)).toEqual([{ command, args }]);
    const [whole] = recorded.answers;
    expect(saidBy("usage_end_answered")).toEqual([{ command: whole?.command, args: whole?.args }]);
  });

  it.each([
    ["there is no such file", () => Promise.resolve({ ended: "gone", reports: [] })],
    ["it cannot be read", () => Promise.resolve({ ended: "failed", reports: [] })],
    ["it cannot be read", () => Promise.reject(new Error("the app has no such door"))],
  ])("says so where %s", async (what, read) => {
    app.answers.set(recorded.read.command, read);
    await asked(recorded.ask);
    const answer = recorded.answers.find((candidate) => candidate.what === what);
    expect(saidBy("usage_end_answered")).toEqual([{ command: answer?.command, args: answer?.args }]);
  });
});
