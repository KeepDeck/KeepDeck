import type { AgentPresentation } from "@keepdeck/plugin-api";
import type { Client } from "./version";

/** How the host shows each opencode client: its series colour in usage
 * charts, one per client so their usage reads apart. Their failure names are
 * opencode's own PascalCase errors, shown as they are. */
export const opencodePresentations: Record<Client, AgentPresentation> = {
  opencode: { chartColor: "#c98500" },
  "opencode-native": { chartColor: "#d55181" },
};
