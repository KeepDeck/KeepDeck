import {
  mergeSectionValues,
  type AgentContribution,
  type PluginRpc,
  type PluginExec,
  type SettingsSectionContribution,
} from "@keepdeck/plugin-api";
import { registerCodex } from "./index";

/** Register against typed fake ports; returns the registered agent. A
 * service a test does not fake rejects, the way a missing capability does.
 *
 * `scriptPath` stands for the resources DIRECTORY and every name resolves
 * inside it. It used to answer ONE path for every name, which made the two
 * reporters indistinguishable: swapping which script armed the turn events,
 * or misspelling a resource name, left every test green while production
 * lost all status and all mail. Null means nothing resolves, as on a broken
 * install. */
export function activateCodex(
  scriptPath: string | null,
  rpc?: PluginRpc,
  stored: Record<string, unknown> = {},
  exec: PluginExec = { runOnce: async () => ({ ran: true, ok: true, said: "" }) },
): AgentContribution {
  let agent: AgentContribution | undefined;
  let section: SettingsSectionContribution | undefined;
  const absent = (what: string) => async (): Promise<never> => {
    throw new Error(`${what} is not available here`);
  };
  registerCodex({
    settings: {
      registerSection(value) {
        section = value;
        return { dispose() {} };
      },
      read: async () => mergeSectionValues(section, stored),
    },
    agents: { register: (a: AgentContribution) => ((agent = a), { dispose() {} }) },
    resources: {
      path: async (name: string) =>
        scriptPath === null ? null : scriptPath.replace(/[^/]+$/, name),
    },
    log: { info() {}, warn() {}, error() {} },
    services: {
      exec,
      fs: { readDir: absent("fs") },
      sessionStore: { read: absent("sessionStore") },
      rpc: rpc ?? { request: absent("rpc") },
    },
  });
  if (!agent) throw new Error("plugin registered no agent");
  return agent;
}
