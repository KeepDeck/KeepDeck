import { isAgentDown } from "../../domain/deck";
import type { PaneActivity } from "../../domain/status";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { StartView } from "../../ipc/generated/lifecycle/StartView";
import type { PaneSessionState } from "../ptyManager";
import type { AcceptedBinding } from "../sessionBinding";

type Change = Extract<Intent, { kind: "reassign" }>;
type Observation = Pick<Change["assignment"], "terminal" | "activity">;
type Launch = "stopped" | "starting" | "running" | "failed";
export interface AssignmentPort {
  /** A missing observation cannot authorize a change of seat. */
  observe(pane: string): Observation | undefined;
  assign(change: Change, previous?: string): Promise<Launch | "refused" | "busy" | "unknown">;
}

interface Ports {
  state(pane: string): PaneSessionState;
  activity(pane: string): PaneActivity | undefined;
  view(pane: string): StartView | undefined;
  onBound(listener: (binding: AcceptedBinding) => void): () => void;
  subscribe(listener: () => void): () => void;
  send(change: Change): Promise<Reply>;
}

/** The lifecycle answer confirms a saved assignment. Only a fresh binding
 * for the matching run can additionally confirm the new conversation. */
export function createAssignmentPort(ports: Ports): AssignmentPort {
  function observe(pane: string): Observation | undefined {
    const current = ports.state(pane);
    if (current.kind === "starting") return undefined;
    if (current.kind !== "live") return { terminal: null, activity: null };
    const activity = ports.activity(pane)?.state;
    return activity ? { terminal: current.session, activity } : undefined;
  }

  return {
    observe,
    async assign(change, previous) {
      const { pane, assignment } = change;
      const current = observe(pane);
      if (!current || current.terminal !== assignment.terminal || current.activity !== assignment.activity) return "refused";
      let bound: number | undefined;
      let check = () => {};
      const unbind = ports.onBound((binding) => {
        if (binding.paneId === pane && binding.terminalId !== assignment.terminal) {
          bound = binding.sessionId === previous ? undefined : binding.terminalId;
          check();
        }
      });
      let unsubscribe = () => {};
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        const reply = await ports.send(change);
        if (reply.kind !== "answered") return "unknown";
        if (reply.answer.kind === "refused" && reply.answer.refusal.kind === "busy") return "busy";
        if (reply.answer.kind !== "accepted") return "refused";
        if (assignment.terminal === null) return "stopped";
        const run = reply.answer.op;
        return await new Promise<Launch>((resolve) => {
          check = () => {
            const view = ports.view(pane);
            if (view?.run !== run) return;
            if (isAgentDown(view.status)) return resolve("failed");
            const state = ports.state(pane);
            if (view.status.kind === "running" && state.kind === "live" && state.session === bound) resolve("running");
          };
          unsubscribe = ports.subscribe(check);
          // Some agents identify a session only on the first user turn.
          timer = setTimeout(() => resolve("starting"), 2500);
          check();
        });
      } finally {
        clearTimeout(timer);
        unbind();
        unsubscribe();
      }
    },
  };
}
