import protocol from "./protocol.json";
import type { AgentHooks, SpawnPlanInput } from "@keepdeck/plugin-api";
import manifest from "../manifest.json";
import { releasedSince } from "@keepdeck/plugin-api";

// Pane clients and account reads must use the exact same server recipe.
export const CODEX_SERVICE = {
  key: "codex",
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

function clientSettings(input: SpawnPlanInput) {
  if (!input.serviceOperation) throw new Error("Missing Codex service operation.");
  if (releasedSince(input.cliVersion, protocol.minimumVersion) === false) {
    throw new Error(`Shared Codex requires CLI ${protocol.minimumVersion.join(".")} or later.`);
  }
  const library: string[] = [];
  let socket: string | undefined;
  for (const server of input.mcp?.servers ?? []) {
    if (server.transport === "stdio" && server.libraryToolServer) {
      library.push(server.name);
    } else if (server.transport === "stdio" && server.name === "keepdeck" && server.deckSocket?.client && !socket) {
      socket = server.deckSocket.path;
    } else {
      throw new Error("Shared Codex requires MCP servers managed by the KeepDeck library.");
    }
  }
  if (!socket?.startsWith("/")) throw new Error("Wait for the KeepDeck MCP socket before starting Codex.");
  return { socket, library, auto: !!input.yolo, operation: input.serviceOperation, role: input.role };
}

export const validateCodex: NonNullable<AgentHooks["service.validate"]> = async (input) => {
  clientSettings(input);
};

export const connectCodex: NonNullable<AgentHooks["service.connect"]> = async (input) => {
  if (input.target) return null;
  return {
    service: {
      ...CODEX_SERVICE,
      clientFlag: "--remote",
      clientConfig: JSON.stringify(clientSettings(input)),
    },
    // The adapter starts the conversation on it and confirms it.
    ...(input.modelChoice && { modelDelivery: { choice: input.modelChoice, via: "native" as const } }),
  };
};
