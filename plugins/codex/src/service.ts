import manifest from "../manifest.json";

// Short-lived account reads share a lease when they overlap.
export const CODEX_SERVICE = {
  key: "codex-account",
  command: "codex",
  args: ["app-server", "--listen"],
  env: [],
  inheritEnv: ["CODEX_HOME"],
  ready: {
    kind: "unixSocket" as const,
    prefix: "unix://",
    probe: {
      kind: "webSocket" as const,
      method: "initialize",
      params: JSON.stringify({ clientInfo: { name: "keepdeck", title: "KeepDeck", version: manifest.version } }),
      resultField: "userAgent",
      then: "initialized",
    },
  },
};
