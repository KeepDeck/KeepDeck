import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentContribution, ModelCatalog } from "@keepdeck/plugin-api";
import type { ModelsReadAsk } from "../ipc/generated/model-catalog/ModelsReadAsk";
import { createContributionRegistry } from "../plugins/registries/contributions";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn(), info: vi.fn(), error: vi.fn() } }));
import { log } from "../ipc/log";
import { createModelCatalogs } from "./modelCatalogs";

type ModelsHook = NonNullable<AgentContribution["hooks"]["models.list"]>;

const CATALOG: ModelCatalog = { models: [{ id: "one", label: "One", efforts: [] }] };
const PLACE = { agent: "alpha", workspace: { id: "ws", instance: "ws-1" }, cwd: "/repo" };

afterEach(() => {
  vi.mocked(log.info).mockClear();
});
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The lists over the real registry, and everything they told, in order.
 * `heard` holds the subscription back. */
function lists(heard: Promise<void> = Promise.resolve()) {
  const agents = createContributionRegistry<AgentContribution>();
  const told: unknown[][] = [];
  const note = (what: string) => async (...said: unknown[]) => {
    told.push([what, ...said]);
  };
  let ask: (ask: ModelsReadAsk) => void = () => {};
  const catalogs = createModelCatalogs(agents, {
    subscribe: (onAsk) => ((ask = onAsk), heard),
    source: note("source"),
    readEnded: note("ended"),
    ask: async (...said) => (told.push(["ask", ...said]), { kind: "failed" }),
    cliVersion: async () => "2.0.0",
    knownVersion: () => "1.0.0",
  });
  const add = (id: string, hook?: ModelsHook) =>
    agents.add("test", { id, label: id, detect: { bin: id }, hooks: hook ? { "models.list": hook } : {} });
  /** What was told since this was last asked. */
  const said = async () => {
    await settled();
    return told.splice(0);
  };
  /** What a read of `alpha` ends with. */
  const read = async () => {
    await said();
    ask({ attempt: 7, place: PLACE });
    return said();
  };
  return { catalogs, add, said, read };
}

describe("who offers a list", () => {
  it("is told once the reads are heard, and an ask waits for it", async () => {
    let hear = () => {};
    const { catalogs, add, said } = lists(new Promise((resolve) => (hear = resolve)));
    add("alpha", async () => CATALOG);
    add("beta");
    void catalogs.ask(PLACE, "held");
    void catalogs.ask(PLACE, "settled", { id: "one" });
    expect(await said()).toEqual([]);
    hear();
    expect(await said()).toEqual([
      ["source", "alpha", true],
      ["ask", PLACE, "held", null, "1.0.0"],
      ["ask", PLACE, "settled", { id: "one" }, "1.0.0"],
    ]);
  });

  it("is told again when a plugin goes, comes back or is replaced, and not when another changes", async () => {
    const { catalogs, add, said } = lists();
    const hook: ModelsHook = async () => CATALOG;
    const first = add("alpha", hook);
    await catalogs.start();
    expect(await said()).toEqual([["source", "alpha", true]]);
    add("beta");
    expect(await said()).toEqual([]);
    first.dispose();
    const back = add("alpha", hook);
    expect(await said()).toEqual([["source", "alpha", false], ["source", "alpha", true]]);
    back.dispose();
    add("alpha", async () => CATALOG);
    catalogs.dispose();
    add("gamma", hook);
    expect(await said()).toEqual([["source", "alpha", false], ["source", "alpha", true]]);
  });
});

describe("a read", () => {
  it("gives the list's known fields alone, with the version it was read with", async () => {
    const { catalogs, add, read } = lists();
    const hook = vi.fn<ModelsHook>(async () => ({ models: CATALOG.models.map((row) => ({ ...row, apiKey: "secret" })) }));
    add("alpha", hook);
    await catalogs.start();
    expect(await read()).toEqual([["ended", 7, { catalog: CATALOG, version: "2.0.0" }]]);
    expect(hook).toHaveBeenCalledWith({ workspace: PLACE.workspace, cwd: PLACE.cwd, cliVersion: "2.0.0" });
  });

  it("gives nothing for a list that is none, a hook that throws or an agent that is gone, and says so once", async () => {
    let answer: () => unknown = () => ({ models: [{ id: "secret" }] });
    const { catalogs, add, read } = lists();
    const nothing = [["ended", 7, null]];
    const agent = add("alpha", async () => {
      const catalog: ModelCatalog = Object.assign({ models: [] }, answer());
      return catalog;
    });
    await catalogs.start();
    expect(await read()).toEqual(nothing);
    expect(await read()).toEqual(nothing);
    answer = () => {
      throw new Error("no answer");
    };
    expect(await read()).toEqual(nothing);
    answer = () => CATALOG;
    expect(await read()).toEqual([["ended", 7, { catalog: CATALOG, version: "2.0.0" }]]);
    agent.dispose();
    expect(await read()).toEqual(nothing);
    expect(vi.mocked(log.info).mock.calls.map(([, line]) => line)).toEqual([
      "alpha's models cannot be read: the answer is no list of models",
      "alpha's models cannot be read: no answer",
      "alpha's models are read again",
    ]);
  });
});
