/**
 * The model and the effort of a fresh member: each agent's pick, and the asks
 * that say what there is to pick from. What the fields show is
 * `modelPickView`'s.
 */
import { useEffect, useRef, useState } from "react";
import type { ModelChoice } from "@keepdeck/plugin-api";
import { sameModelChoice, type AgentType } from "../../domain/agents";
import type { ModelsAnswer } from "../../ipc/generated/model-catalog/ModelsAnswer";
import type { ModelsWant } from "../../ipc/generated/model-catalog/ModelsWant";
import { modelPickView, newModelPick, withEffort, withModel, type ModelPick, type ModelPickView } from "../../presentation/modelPickView";

export interface ModelPickDeps {
  /** What a person last started each agent on in this workspace. */
  lastModels: Readonly<Record<string, ModelChoice>>;
  /** What the agent offers, and what that lacks of `choice`. Never rejects:
   * an ask that failed is answered `failed`. */
  askModels(agent: AgentType, want: ModelsWant, choice: ModelChoice | null): Promise<ModelsAnswer>;
}

export interface ModelPicking {
  /** Null while no model is asked about: no field, and no choice sent. */
  view: ModelPickView | null;
  /** Null = the CLI's own settings. */
  pick: ModelChoice | null;
  pickModel(value: string): void;
  pickEffort(value: string): void;
}

const isRefreshing = (answer: ModelsAnswer | null) => answer?.kind === "ready" && answer.age === "refreshing";

/** `agent` is the one a model is asked for now; null while the start is one
 * that takes no model. */
export function useModelPick(agent: AgentType | null, { lastModels, askModels }: ModelPickDeps): ModelPicking {
  const [picks, setPicks] = useState<Readonly<Record<string, ModelPick>>>({});
  // Read by an ask when its answer comes, which may be before a render.
  const latest = useRef(picks);
  const of = (id: AgentType) => latest.current[id] ?? newModelPick(lastModels[id] ?? null);
  const change = (id: AgentType, next: (state: ModelPick) => ModelPick) => {
    latest.current = { ...latest.current, [id]: next(of(id)) };
    setPicks(latest.current);
  };
  const reads = useRef({ askModels, of, change });
  reads.current = { askModels, of, change };

  useEffect(() => {
    if (agent === null) return;
    const { answer: had } = reads.current.of(agent);
    if (had !== null && !isRefreshing(had)) return;
    let dropped = false;
    void (async () => {
      let want: ModelsWant = "held";
      let renewed = false;
      while (!dropped) {
        const { pick } = reads.current.of(agent);
        const answer = await reads.current.askModels(agent, want, pick);
        if (dropped) return;
        // About an older pick: the list is held now, and is asked about this one.
        if (!sameModelChoice(pick, reads.current.of(agent).pick)) {
          want = "held";
          continue;
        }
        reads.current.change(agent, (state) => ({ ...state, answer }));
        if (renewed || !isRefreshing(answer)) return;
        want = "fresh";
        renewed = true;
      }
    })();
    return () => {
      dropped = true;
    };
  }, [agent]);

  const state = agent === null ? null : of(agent);
  return {
    view: state && modelPickView(state),
    pick: state?.pick ?? null,
    pickModel: (value) => agent !== null && change(agent, (now) => withModel(now, value)),
    pickEffort: (value) => agent !== null && change(agent, (now) => withEffort(now, value)),
  };
}
