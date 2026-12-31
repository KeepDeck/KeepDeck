import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readModelCatalog } from "@keepdeck/plugin-api";
import type { CommandRun } from "./exec";
import { fakeOpencode, type FakeRun } from "./fakeOpencode.test-support";
import { forkService } from "./forkService.test-support";
import { listModels, prepareSession } from "./models";

const CWD = "/repo a";
const AT = "?location%5Bdirectory%5D=%2Frepo+a";
const PLUGINS = ["api", "GET", `/api/plugin${AT}`];
const LIST = ["api", "GET", `/api/model${AT}`];
const DEFAULT = ["api", "GET", `/api/model/default${AT}`];

/** Rows as 2.6.4 printed them, cut to what is around the fields read. */
const row = (providerID: string, id: string, name: string, over: Record<string, unknown> = {}) => ({
  id,
  modelID: id,
  providerID,
  name,
  settings: { apiKey: "sk-made-up", baseURL: "http://127.0.0.1:9/v1" },
  variants: [],
  status: "active",
  enabled: true,
  ...over,
});
const DATA = [
  row("stub", "one", "One", {
    variants: [{ id: "careful", settings: { reasoningEffort: "high" } }, { id: "quick" }],
    experimental: { defaultVariant: "quick" },
  }),
  row("stub", "org/two", "Two", { variants: [{ id: "low" }], experimental: { defaultVariant: "gone" } }),
  row("other", "two", "Two"),
  row("stub", "old", "Old", { status: "deprecated" }),
  row("stub", "off", "Off", { enabled: false }),
];
const says = (body: unknown, code = 0): CommandRun => ({ text: `${JSON.stringify(body, null, 2)}\r\n`, code });
const location = { directory: CWD };

type Answer = (run: FakeRun, before: readonly FakeRun[]) => CommandRun | undefined;
/** The server with DATA to offer; `other` answers in its place. A session is
 * made of whatever it is asked for, a model it does not have too. */
const server = (
  other: Answer = () => undefined,
  hang?: (run: FakeRun) => boolean,
  spawnAfter?: (run: FakeRun) => Promise<void> | undefined,
) => {
  const fake = fakeOpencode({
    generation: 2,
    hang,
    spawnAfter,
    answer: (run, before) => {
      const bent = other(run, before);
      if (bent) return bent;
      const [, method, path = "", , data] = run.args;
      if (method === "POST" && data) {
        const asked = JSON.parse(data);
        return says({ data: { id: "ses_made", location: asked.location, model: { variant: "default", ...asked.model } } });
      }
      if (path.startsWith("/api/plugin")) return says({ location, data: [{ id: "built-in" }] });
      if (path.startsWith("/api/model/default")) return says({ location, data: DATA[1] });
      if (path.startsWith("/api/model")) return says({ location, data: DATA });
      return undefined;
    },
  });
  return { ...fake, ports: { ...fake.ports, service: forkService } };
};
const commands = (runs: readonly FakeRun[]) => runs.map(({ args }) => args);
/** `answer` to the request `command` makes. */
const to = (command: readonly string[], answer: CommandRun): Answer => ({ args }) =>
  args[1] === command[1] && args[2] === command[2] ? answer : undefined;
const NOT_LOADED = says({ location, data: [] });

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

describe("the models of a 2.x server", () => {
  const levels = (...ids: string[]) => ids.map((id) => ({ id, label: id }));

  it("are the ones it offers, with their provider, and nothing else of its answer", async () => {
    const { ports, runs } = server();
    const catalog = await listModels(ports, CWD);
    expect(catalog).toEqual({
      models: [
        { id: "stub/one", label: "One", efforts: levels("careful", "quick"), defaultEffort: "quick" },
        { id: "stub/org/two", label: "Two (stub)", efforts: levels("low") },
        { id: "other/two", label: "Two (other)", efforts: [] },
      ],
      defaultId: "stub/org/two",
    });
    expect(readModelCatalog(catalog)).toEqual(catalog);
    expect(commands(runs)).toEqual([PLUGINS, LIST, DEFAULT]);
    expect(runs.every(({ cwd }) => cwd === CWD)).toBe(true);
  });

  it("are asked for only once the folder has loaded, not while the list is a part", async () => {
    let loading = 2;
    const { ports, runs } = server(({ args }) => {
      if (args[2] === PLUGINS[2] && loading > 0) return (loading -= 1), NOT_LOADED;
      return args[2] === LIST[2] && loading > 0 ? says({ location, data: [DATA[0]] }) : undefined;
    });
    const listed = listModels(ports, CWD);
    await vi.advanceTimersByTimeAsync(1_000);
    expect((await listed).models).toHaveLength(3);
    expect(commands(runs)).toEqual([PLUGINS, PLUGINS, PLUGINS, LIST, DEFAULT]);
  });

  it.each([
    // One that fails is not waited on: a command has 20 s in all.
    ["fails", 1_000, to(PLUGINS, says({ error: "sk-made-up" }, 1)), undefined],
    ["does not end", 40_000, undefined, ({ args }: FakeRun) => args[2] === PLUGINS[2]],
  ])("come all the same where the request for the plugins %s", async (_how, within, answer, hang) => {
    const { ports, warns } = server(answer, hang);
    let catalog: unknown;
    void listModels(ports, CWD).then((listed) => (catalog = listed));
    await vi.advanceTimersByTimeAsync(within);
    expect(catalog).toMatchObject({ models: [{ id: "stub/one" }, {}, {}] });
    expect(warns).toEqual([]);
  });

  it("come within the 40 seconds from a folder that never lists a plugin, with time left to read them", async () => {
    const { ports } = server(to(PLUGINS, NOT_LOADED));
    let catalog: unknown;
    void listModels(ports, CWD).then((listed) => (catalog = listed));
    await vi.advanceTimersByTimeAsync(39_000);
    expect(catalog).toMatchObject({ models: [{ id: "stub/one" }, {}, {}] });
  });

  it("are asked for again while the server lists none", async () => {
    let none = 2;
    const { ports, runs } = server(({ args }) =>
      args[2] === LIST[2] && none > 0 ? ((none -= 1), says({ location, data: [] })) : undefined,
    );
    const listed = listModels(ports, CWD);
    await vi.advanceTimersByTimeAsync(1_000);
    expect((await listed).models).toHaveLength(3);
    expect(commands(runs)).toEqual([PLUGINS, LIST, LIST, LIST, DEFAULT]);
  });

  it("are given up on after 40 seconds in all, the wait for the folder among them", async () => {
    const none: Answer = () => (vi.setSystemTime(Date.now() + 30_000), NOT_LOADED);
    const { ports, runs, kills } = server(none, (run) => runs.indexOf(run) > 0);
    const refused = expect(listModels(ports, CWD)).rejects.toThrow("timed out");
    await vi.advanceTimersByTimeAsync(10_000);
    await refused;
    expect(commands(runs)).toEqual([PLUGINS, PLUGINS, LIST]);
    expect(kills.count).toBe(2);
  });

  it("stand without a default that cannot be read", async () => {
    const { ports } = server(({ args }) => (args[2] === DEFAULT[2] ? says({ error: "sk-made-up" }, 1) : undefined));
    const { models, ...rest } = await listModels(ports, CWD);
    expect(models).toHaveLength(3);
    expect(rest).toEqual({});
  });

  it("do not wait long for a default that does not come", async () => {
    const { ports } = server(undefined, ({ args }) => args[2] === DEFAULT[2]);
    const listed = listModels(ports, CWD);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(await listed).toMatchObject({ models: [{ id: "stub/one" }, {}, {}] });
  });

  it.each([says({ data: DATA }, 1), says({ data: ["sk-made-up"] })])(
    "are refused where the answer is no list, without a word of it",
    async (answer) => {
      const { ports, warns } = server(to(LIST, answer));
      await expect(listModels(ports, CWD)).rejects.toThrow(/^OpenCode gave no list of its models that can be read$/);
      expect(warns).toEqual([]);
    },
  );
});

describe("a session made on a chosen model", () => {
  const POST = (model: Record<string, string>) => ["api", "POST", "/api/session", "--data", JSON.stringify({ location, model })];

  it("is looked up, then made once, with a variant only where an effort is chosen", async () => {
    const { ports, runs } = server();
    expect(await prepareSession(ports, CWD, { id: "stub/one", effort: "careful" })).toBe("ses_made");
    expect(await prepareSession(ports, CWD, { id: "stub/org/two" })).toBe("ses_made");
    expect(commands(runs)).toEqual([
      PLUGINS,
      LIST,
      POST({ providerID: "stub", id: "one", variant: "careful" }),
      PLUGINS,
      LIST,
      POST({ providerID: "stub", id: "org/two" }),
    ]);
  });

  it.each([
    [{ id: "stub/none" }, 'OpenCode does not offer the model "stub/none" here'],
    [{ id: "stub/old" }, 'OpenCode does not offer the model "stub/old" here'],
    [{ id: "stub/one", effort: "max" }, 'OpenCode does not offer the effort "max" for "stub/one"'],
  ])("is refused for %j, which OpenCode itself would take, and none is made", async (choice, words) => {
    const { ports, runs } = server();
    await expect(prepareSession(ports, CWD, choice)).rejects.toThrow(new Error(words));
    expect(commands(runs)).toEqual([PLUGINS, LIST]);
  });

  const made = { id: "ses_made", location, model: { providerID: "stub", id: "one", variant: "careful" } };
  it.each([
    says({ data: made }, 1),
    says({ data: { ...made, model: { ...made.model, id: "two" } } }),
    says({ data: { ...made, model: { ...made.model, variant: "default" } } }),
    says({ data: { ...made, location: { directory: "/elsewhere" } } }),
  ])("is refused on an answer that does not confirm it, and not asked for again (%#)", async (answer) => {
    const { ports, runs } = server(to(["api", "POST", "/api/session"], answer));
    await expect(prepareSession(ports, CWD, { id: "stub/one", effort: "careful" })).rejects.toThrow(
      /^OpenCode did not make a session on the chosen model$/,
    );
    expect(runs).toHaveLength(3);
  });
});
