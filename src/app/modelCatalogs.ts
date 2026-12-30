import { errorMessage, readModelCatalog, type AgentContribution } from "@keepdeck/plugin-api";
import type { ModelChoice } from "../ipc/generated/lifecycle/ModelChoice";
import type { ModelsAnswer } from "../ipc/generated/model-catalog/ModelsAnswer";
import type { ModelsPlace } from "../ipc/generated/model-catalog/ModelsPlace";
import type { ModelsReadAsk } from "../ipc/generated/model-catalog/ModelsReadAsk";
import type { ModelsWant } from "../ipc/generated/model-catalog/ModelsWant";
import { log } from "../ipc/log";
import type {
  modelCatalogAsk,
  modelCatalogReadEnded,
  modelCatalogSource,
  modelCatalogSubscribe,
} from "../ipc/modelCatalog";
import { createReadLog } from "./readLog";

type ModelsHook = NonNullable<AgentContribution["hooks"]["models.list"]>;

/** The agents registry, as the lists read it. */
export interface ModelsAgentsPort {
  list(): readonly { readonly entry: Pick<AgentContribution, "id" | "hooks"> }[];
  subscribe(listener: () => void): () => void;
}

export interface ModelCatalogsDoors {
  subscribe: typeof modelCatalogSubscribe;
  source: typeof modelCatalogSource;
  readEnded: typeof modelCatalogReadEnded;
  ask: typeof modelCatalogAsk;
  /** The CLI's version, asked of the CLI. */
  cliVersion(agent: string): Promise<string | null>;
  /** The CLI's version as it was last heard. */
  knownVersion(agent: string): string | null;
}

export interface ModelCatalogs {
  /** Hear what the page is asked to read, and tell who offers a list. Once
   * per page life. */
  start(): Promise<void>;
  /** The agent's models at `place`, and what they lack of `choice`. A list
   * that came as `refreshing` is had anew by asking for a `fresh` one. */
  ask(place: ModelsPlace, want: ModelsWant, choice?: ModelChoice): Promise<ModelsAnswer>;
  dispose(): void;
}

/**
 * Reads an agent's list of models when asked, once per ask, and tells which
 * agents offer one. Whether a list held is good enough, when to read and how
 * long to wait is decided where the lists are kept.
 */
export function createModelCatalogs(agents: ModelsAgentsPort, doors: ModelCatalogsDoors): ModelCatalogs {
  let disposed = false;
  let started: Promise<void> | null = null;
  let stop: (() => void) | null = null;
  /** The sources told of, by agent. */
  const told = new Map<string, ModelsHook>();
  /** What was told so far: one word after another, and no ask before them. */
  let telling: Promise<void> = Promise.resolve();
  const note = createReadLog("web:models", "models");

  const warn = (what: string) => (error: unknown) => log.warn("web:models", `${what}: ${errorMessage(error)}`);

  const hookOf = (agent: string) => agents.list().find(({ entry }) => entry.id === agent)?.entry.hooks["models.list"];

  const tell = (agent: string, declared: boolean): void => {
    telling = telling
      .then(() => doors.source(agent, declared))
      .catch(warn(`whether ${agent} offers its models was not told`));
  };

  const tellSources = (): void => {
    const offered = new Map<string, ModelsHook>();
    for (const { entry } of agents.list()) {
      const hook = entry.hooks["models.list"];
      if (hook) offered.set(entry.id, hook);
    }
    for (const agent of [...told.keys()]) {
      if (offered.has(agent)) continue;
      told.delete(agent);
      tell(agent, false);
    }
    for (const [agent, hook] of offered) {
      if (told.get(agent) === hook) continue;
      told.set(agent, hook);
      tell(agent, true);
    }
  };

  const read = async ({ agent, workspace, cwd }: ModelsPlace) => {
    try {
      const version = await doors.cliVersion(agent);
      const hook = hookOf(agent);
      if (!hook) return null;
      const catalog = readModelCatalog(await hook({ workspace, cwd, ...(version ? { cliVersion: version } : {}) }));
      note(agent, catalog ? "read" : "unreadable", "the answer is no list of models");
      return catalog && { catalog, version };
    } catch (error) {
      note(agent, "failed", errorMessage(error));
      return null;
    }
  };

  const asked = ({ attempt, place }: ModelsReadAsk): void => {
    void read(place).then((ended) => {
      if (disposed) return;
      doors.readEnded(attempt, ended).catch(warn(`what the read of ${place.agent}'s models gave was not told`));
    });
  };

  const start = (): Promise<void> => {
    started ??= doors
      .subscribe(asked)
      .catch(warn("the reads asked for cannot be heard"))
      .then(() => {
        // What is told before the reads are heard is forgotten.
        if (disposed) return;
        tellSources();
        stop = agents.subscribe(tellSources);
      });
    return started;
  };

  return {
    start,
    async ask(place, want, choice) {
      await start();
      await telling;
      return doors.ask(place, want, choice ?? null, doors.knownVersion(place.agent));
    },
    dispose() {
      disposed = true;
      stop?.();
    },
  };
}
