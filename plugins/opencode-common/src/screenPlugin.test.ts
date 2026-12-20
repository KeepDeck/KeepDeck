import { describe, expect, it, vi } from "vitest";
import { screenPlugin } from "./screenPlugin";

const OURS = "/App/resources/keepdeck-plugin";
const input = { workspace: { id: "ws-1", instance: "i" } };

/** The settings laid over a config directory holding `files`, under `vars`.
 * A null text is a file that is there and cannot be read as text. */
async function laidOver(files: Record<string, string | null>, vars: Record<string, string> = {}, { shipped = true, truncated = false } = {}) {
  const warn = vi.fn();
  const settings = screenPlugin(
    {
      log: { warn },
      services: {
        env: { get: async (name) => vars[name] ?? null },
        fs: {
          readDir: async (dir) => {
            const held = Object.keys(files).filter((path) => path.startsWith(`${dir}/`));
            if (held.length === 0) throw new Error("no such directory");
            return held.map((path) => ({ name: path.slice(dir.length + 1), path, kind: "file" as const }));
          },
          readFile: async (path) => {
            const text = files[path];
            if (text === undefined) throw new Error("cannot open");
            return { path, text, isBinary: text === null, size: 1, truncated, readBytes: 1 };
          },
        },
      },
    },
    async () => (shipped ? OURS : null),
  );
  return { config: await settings(input), warn };
}

const FILE = "~/.config/opencode/cli.json";

describe("KeepDeck's screen plugin in the TUI's own settings", () => {
  it("is named alone for a user without a cli.json or without plugins in it", async () => {
    expect((await laidOver({})).config).toEqual({ plugins: [OURS] });
    expect((await laidOver({ "~/.config/opencode/opencode.json": "{}" })).config).toEqual({ plugins: [OURS] });
    expect((await laidOver({ [FILE]: '{"session":{"sidebar":"hide"}}' })).config).toEqual({ plugins: [OURS] });
  });

  it("keeps every plugin the user's cli.json names, as written and in order", async () => {
    // The list replaces the file's own: one left out here would not run.
    const text = `{
      // mine
      "plugins": ["opencode-agent-dock@latest", "-opencode.stats", { "package": "./local", "options": { "a": 1 } },],
    }`;
    expect((await laidOver({ [FILE]: text })).config).toEqual({
      plugins: ["opencode-agent-dock@latest", "-opencode.stats", { package: "./local", options: { a: 1 } }, OURS],
    });
  });

  it("is not named twice once an edit made inside a pane has written it into the file", async () => {
    const { config } = await laidOver({ [FILE]: JSON.stringify({ plugins: [OURS, "mine"] }) });
    expect(config).toEqual({ plugins: ["mine", OURS] });
  });

  it("takes nothing from a file OpenCode refuses: a bad entry laid over would spoil the whole overlay", async () => {
    for (const text of ['{"plugins": ["mine"', '{"plugins": ["mine", 5]}', '{"plugins": "mine"}', "[]", ""]) {
      expect((await laidOver({ [FILE]: text })).config, text).toEqual({ plugins: [OURS] });
    }
  });

  it("names nothing when the user's plugins cannot be read: a prompt costs less than their plugins", async () => {
    // The part read of a longer file could hold a whole list, yet not all of it.
    const unreadable = [laidOver({ [FILE]: null }), laidOver({ [FILE]: '{"plugins":["mine"]}' }, {}, { truncated: true })];
    for (const { config, warn } of await Promise.all(unreadable)) {
      expect(config).toEqual({});
      expect(warn).toHaveBeenCalledOnce();
    }
  });

  it("names nothing when the bundle does not ship the plugin", async () => {
    expect((await laidOver({ [FILE]: '{"plugins":["mine"]}' }, {}, { shipped: false })).config).toEqual({});
  });

  it("finds the directory as OpenCode does, an empty variable being an unset one", async () => {
    const at = (path: string) => ({ [path]: '{"plugins":["mine"]}' });
    const mine = { plugins: ["mine", OURS] };
    const xdg = { XDG_CONFIG_HOME: "/xdg" };
    expect((await laidOver(at("/xdg/opencode/cli.json"), xdg)).config).toEqual(mine);
    expect((await laidOver(at("/own/cli.json"), { ...xdg, OPENCODE_CONFIG_DIR: "/own" })).config).toEqual(mine);
    expect((await laidOver(at(FILE), { XDG_CONFIG_HOME: "", OPENCODE_CONFIG_DIR: "" })).config).toEqual(mine);
  });
});
