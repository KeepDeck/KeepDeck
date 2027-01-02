import { describe, expect, it, vi } from "vitest";

vi.mock("../ipc/log", () => ({
  log: { warn: vi.fn() },
}));

import { composeMcpServerFile, type McpScope, type McpServerDraft } from "../domain/mcp";
import { log } from "../ipc/log";
import {
  createMcpLibrary,
  type LibraryMcpServer,
  type McpLibrary,
  type McpStorage,
} from "./mcpLibrary";
import { present } from "@keepdeck/plugin-api/testing";

const GLOBAL: McpScope = { kind: "global" };
const PROJECT: McpScope = { kind: "project", projectId: "ws-1" };
/** The person at the UI writes as nobody; an agent as its pane. */
const PERSON = null;
const AGENT = { project: "ws-1", team: "team-1", pane: "pane-1" };

const row = (scope: McpScope, name: string, content: string): LibraryMcpServer => ({
  scope,
  name,
  content,
});

const github = (token: string): McpServerDraft => ({
  name: "github",
  body: {
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-github"],
    env: { GITHUB_PERSONAL_ACCESS_TOKEN: token },
  },
});

/** The library as the backend sees it: a global and a project `github`, so
 * a scope mix-up cannot pass unnoticed, plus a global-only server and one
 * file no codec can read. */
const STORED: LibraryMcpServer[] = [
  row(GLOBAL, "github", composeMcpServerFile(github("ghp_global").body)),
  row(GLOBAL, "fs", composeMcpServerFile({ transport: "stdio", command: "mcp-fs", args: [], env: {} })),
  row(GLOBAL, "broken", '{"transport":"sse"}'),
  row(PROJECT, "github", composeMcpServerFile(github("ghp_ws").body)),
];

function libraryOver(over: Partial<McpStorage> = {}, reserved: string[] = ["keepdeck"]) {
  const storage = {
    fetch: vi.fn<McpStorage["fetch"]>(async () => STORED),
    save: vi.fn<McpStorage["save"]>(async () => {}),
    rename: vi.fn<McpStorage["rename"]>(async () => {}),
    remove: vi.fn<McpStorage["remove"]>(async () => {}),
  };
  // Assigned rather than spread, so the mocks keep their `.mock` typing.
  Object.assign(storage, over);
  const library: McpLibrary = createMcpLibrary({ storage, reserved });
  return { library, storage };
}

describe("listing and reading", () => {
  it("lists one scope's rows, each already judged", async () => {
    const { library } = libraryOver();
    const rows = await library.list(GLOBAL);
    expect(rows.map((r) => [r.name, r.verdict.kind])).toEqual([
      ["github", "ok"],
      ["fs", "ok"],
      ["broken", "malformed"],
    ]);
    expect(await library.list(PROJECT)).toHaveLength(1);
    expect(await library.list()).toHaveLength(4);
  });

  it("reads the draft from the scope asked, not a same-named twin", async () => {
    const { library } = libraryOver();
    const draft = await library.read(PROJECT, "github");
    expect(draft.body).toMatchObject({ env: { GITHUB_PERSONAL_ACCESS_TOKEN: "ghp_ws" } });
  });

  it("refuses to read what is not there, or what it cannot parse", async () => {
    const { library } = libraryOver();
    await expect(library.read(PROJECT, "fs")).rejects.toThrow('No server "fs" in this project');
    await expect(library.read(GLOBAL, "broken")).rejects.toThrow(
      /cannot be edited here — "transport" must be/,
    );
  });

  it("throws rather than lie when the backend cannot be read", async () => {
    const { library } = libraryOver({ fetch: async () => Promise.reject(new Error("disk")) });
    await expect(library.list()).rejects.toThrow("disk");
  });
});

describe("authoring", () => {
  it("creates by composing the file and telling the storage it is NEW — under the writer it was given", async () => {
    const { library, storage } = libraryOver();
    await library.create(GLOBAL, { ...github("ghp"), name: "gh2" }, AGENT);
    const [scope, name, content, expectNew, writer] = present(storage.save.mock.calls[0], "the first save call");
    expect(scope).toEqual(GLOBAL);
    expect(name).toBe("gh2");
    expect(JSON.parse(content)).toMatchObject({ transport: "stdio", command: "npx" });
    expect(expectNew).toBe(true);
    expect(writer).toEqual(AGENT);
  });

  it("refuses a name a client could not carry, and says the rule", async () => {
    const { library, storage } = libraryOver();
    await expect(library.create(GLOBAL, { ...github("x"), name: "my.server" }, PERSON)).rejects.toThrow(
      /not a valid server name — letters, digits/,
    );
    await expect(library.create(GLOBAL, { ...github("x"), name: " " }, PERSON)).rejects.toThrow(
      "needs a name",
    );
    expect(storage.save).not.toHaveBeenCalled();
  });

  it("refuses a name the bundled tier holds — for a create and a rename", async () => {
    // The injection files bundled servers first and lets the first claim
    // win, so a library `keepdeck` would silently never reach a pane.
    const { library, storage } = libraryOver();
    await expect(library.create(GLOBAL, { ...github("x"), name: "keepdeck" }, PERSON)).rejects.toThrow(
      /KeepDeck ships with/,
    );
    await expect(library.rename(GLOBAL, "fs", "keepdeck", PERSON)).rejects.toThrow(/KeepDeck ships with/);
    expect(storage.save).not.toHaveBeenCalled();
    expect(storage.rename).not.toHaveBeenCalled();
  });

  it("refuses a body the codec could not carry, before any byte moves", async () => {
    const { library, storage } = libraryOver();
    await expect(
      library.create(
        GLOBAL,
        {
          name: "x",
          body: { transport: "stdio", command: "  ", args: [], env: {} },
        },
        PERSON,
      ),
    ).rejects.toThrow("needs a command");
    await expect(
      library.create(GLOBAL, { name: "y", body: { transport: "http", url: "", headers: {} } }, PERSON),
    ).rejects.toThrow("needs a URL");
    await expect(
      library.create(
        GLOBAL,
        {
          name: "z",
          body: { transport: "http", url: "https://x/", headers: { Authorization: "Basic a" }, bearerToken: "t" },
        },
        PERSON,
      ),
    ).rejects.toThrow("one credential");
    expect(storage.save).not.toHaveBeenCalled();
  });

  it("preserves private fields and guards a sharing change with the exact source file", async () => {
    const body = { transport: "http" as const, url: "https://example.test/hidden", headers: { secret: "value" },
      bearerToken: "secret", shareConnection: true };
    const expected = JSON.stringify(body);
    const { library, storage } = libraryOver({ fetch: async () => [row(PROJECT, "http", expected), ...STORED] });
    await library.update(PROJECT, { name: "http", shareConnection: false }, AGENT);
    expect(storage.save).toHaveBeenCalledWith(PROJECT, "http",
      composeMcpServerFile({ ...body, shareConnection: false }), false, AGENT, expected);
    await library.update(PROJECT, { name: "github", shareConnection: true }, AGENT);
    expect(storage.save).toHaveBeenCalledWith(PROJECT, "github",
      composeMcpServerFile({ ...github("ghp_ws").body, shareConnection: true }), false, AGENT,
      composeMcpServerFile(github("ghp_ws").body));
    await expect(library.update(GLOBAL, { name: "broken", shareConnection: false }, AGENT)).rejects.toThrow();
    expect(storage.save).toHaveBeenCalledTimes(2);
  });

  it("updates only what exists, in the scope named", async () => {
    const { library, storage } = libraryOver();
    await library.update(PROJECT, github("ghp_new"), PERSON);
    expect(storage.save).toHaveBeenLastCalledWith(PROJECT, "github", expect.any(String), false, PERSON);
    await expect(library.update(PROJECT, { ...github("x"), name: "fs" }, PERSON)).rejects.toThrow('No server "fs"');
  });

  it("renames by moving, refusing a collision it can see", async () => {
    const { library, storage } = libraryOver();
    await library.rename(GLOBAL, "fs", "files", AGENT);
    expect(storage.rename).toHaveBeenCalledWith(GLOBAL, "fs", "files", AGENT);
    await expect(library.rename(GLOBAL, "fs", "github", PERSON)).rejects.toThrow("already taken");
    await expect(library.rename(GLOBAL, "nope", "x", PERSON)).rejects.toThrow('No server "nope"');
  });

  it("removes only what exists — the storage would call a miss a success", async () => {
    const { library, storage } = libraryOver();
    await library.remove(GLOBAL, "fs", AGENT);
    expect(storage.remove).toHaveBeenCalledWith(GLOBAL, "fs", AGENT);
    await expect(library.remove(PROJECT, "fs", PERSON)).rejects.toThrow('No server "fs"');
  });

  it("tells its subscribers after every write, a failed one included", async () => {
    const { library, storage } = libraryOver({
      remove: async () => Promise.reject(new Error("locked")),
    });
    const listener = vi.fn();
    library.subscribe(listener);
    await library.create(GLOBAL, { ...github("x"), name: "gh2" }, PERSON);
    await library.update(PROJECT, github("y"), PERSON);
    await library.rename(GLOBAL, "fs", "files", PERSON);
    await expect(library.remove(GLOBAL, "fs", PERSON)).rejects.toThrow("locked");
    expect(listener).toHaveBeenCalledTimes(4);
    expect(storage.save).toHaveBeenCalledTimes(2);
  });
});

describe("what a project gets", () => {
  it("keeps the sharing choice on each saved server even when a project overrides its name", async () => {
    const stored: LibraryMcpServer[] = [];
    const { library } = libraryOver({
      fetch: async () => stored,
      save: async (scope, name, content) => { stored.push(row(scope, name, content)); },
    });
    const draft = github("fixture");
    const shared = { ...draft, body: { ...draft.body, shareConnection: true } };
    await library.create(GLOBAL, shared, PERSON);
    await library.create(PROJECT, draft, PERSON);
    expect(await library.read(GLOBAL, draft.name)).toStrictEqual(shared);
    expect(await library.read(PROJECT, draft.name)).toStrictEqual(draft);
    const local = await library.serversFor("ws-1");
    const global = await library.serversFor("ws-2");
    expect(local).toHaveLength(1);
    expect(global).toHaveLength(1);
    expect(present(local[0], "project server").spec).not.toHaveProperty("shareConnection");
    expect(present(global[0], "global server").spec.shareConnection).toBe(true);
  });

  it("resolves global then project, a project entry replacing a global twin", async () => {
    const { library } = libraryOver();
    const servers = await library.serversFor("ws-1");
    expect(servers.map((s) => s.spec.name)).toEqual(["github", "fs"]);
    // The project's `github` won: its token is the one in the environment.
    expect(present(servers[0], "the first server").env).toEqual([["GITHUB_PERSONAL_ACCESS_TOKEN", "ghp_ws"]]);
  });

  it("hands another project the global set alone", async () => {
    const { library } = libraryOver();
    const servers = await library.serversFor("ws-9");
    expect(present(servers[0], "the first server").env).toEqual([["GITHUB_PERSONAL_ACCESS_TOKEN", "ghp_global"]]);
  });

  it("skips a file it cannot read, with a warning, and serves the rest", async () => {
    const { library } = libraryOver();
    const servers = await library.serversFor("ws-1");
    expect(servers.map((s) => s.spec.name)).not.toContain("broken");
    expect(log.warn).toHaveBeenCalledWith(
      "web:mcp",
      expect.stringContaining('"broken" not injected'),
    );
  });

  it("a broken project twin does not cost the pane the global server it meant to replace", async () => {
    // Judged BEFORE the merge: merged first and skipped after, the malformed
    // project `fs` would have displaced the global one and then vanished,
    // leaving the pane with neither.
    const { library } = libraryOver({
      fetch: async () => [
        row(GLOBAL, "fs", composeMcpServerFile({ transport: "stdio", command: "mcp-fs", args: [], env: {} })),
        row(PROJECT, "fs", "{not json"),
      ],
    });
    const servers = await library.serversFor("ws-1");
    expect(servers.map((s) => s.spec)).toEqual([
      { name: "fs", transport: "stdio", command: "mcp-fs", args: [] },
    ]);
    expect(log.warn).toHaveBeenCalledWith("web:mcp", expect.stringContaining('"fs" not injected'));
  });

  it("warns when two servers fight over one variable", async () => {
    const { library } = libraryOver({
      fetch: async () => [
        row(GLOBAL, "a", composeMcpServerFile({ transport: "stdio", command: "a", args: [], env: { TOKEN: "1" } })),
        row(GLOBAL, "b", composeMcpServerFile({ transport: "stdio", command: "b", args: [], env: { TOKEN: "2" } })),
      ],
    });
    await library.serversFor("ws-1");
    expect(log.warn).toHaveBeenCalledWith("web:mcp", expect.stringContaining('"a" and "b" both set TOKEN'));
  });
});
