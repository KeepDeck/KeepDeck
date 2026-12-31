/**
 * The models OpenCode 2.x offers, and a session made on one of them, asked of
 * the shared server by `opencode api`. Neither client takes a model on its
 * command line.
 *
 * The rows hold the providers' keys, so nothing a command printed is ever
 * logged or put into an error.
 */
import { isJsonRecord, parseJsonRecord, type ModelCatalog, type ModelChoice, type ModelRow } from "@keepdeck/plugin-api";
import { extractJson, plainText, runOpencode, type ExecPorts } from "./exec";
import { sameDirectory } from "./forkRecipe";

/** A server just started lists no model until it has read its providers. */
const EMPTY_RETRY_MS = 500;
const EMPTY_RETRIES = 5;

/** How long the folder's load is waited for, of the time the list has. */
const LOAD_WAIT_MS = 35_000;

/** How long the default model is waited for once the list is there, and when
 * the list goes without it: the host drops one that takes 45 s. */
const DEFAULT_WAIT_MS = 5_000;
const LIST_BUDGET_MS = 40_000;

/** How much of an answer is read: far past any real one. */
const ANSWER_BYTES = 16 * 1024 * 1024;

const UNREADABLE = "OpenCode gave no list of its models that can be read";
const UNMADE = "OpenCode did not make a session on the chosen model";

/** A model as the server names it, and its row in KeepDeck's list. */
interface Offered {
  providerID: string;
  id: string;
  row: ModelRow;
}

const isName = (value: unknown): value is string => typeof value === "string" && value !== "";

/** The provider and the model in one id. A model's own id may hold slashes. */
export const rowId = (providerID: string, id: string) => `${providerID}/${id}`;

/** One request; null for one that failed or answered no JSON. */
async function request(ports: ExecPorts, cwd: string, args: readonly string[], timeoutMs?: number): Promise<Record<string, unknown> | null> {
  const run = await runOpencode(ports, ["api", ...args], cwd, timeoutMs, ANSWER_BYTES);
  if (run.code !== null && run.code !== 0) return null;
  try {
    return parseJsonRecord(extractJson(plainText(run.text)));
  } catch {
    return null;
  }
}

const located = (path: string, cwd: string) => `${path}?${new URLSearchParams({ "location[directory]": cwd }).toString()}`;

/** Waits until `cwd` has loaded, or until it cannot be told. A server just
 * started lists the models registered so far; its plugin list stays empty
 * until the load ends. */
async function loaded(ports: ExecPorts, cwd: string): Promise<void> {
  const until = Date.now() + LOAD_WAIT_MS;
  let unread = 0;
  while (Date.now() < until) {
    const said = await request(ports, cwd, ["GET", located("/api/plugin", cwd)], until - Date.now()).catch(() => null);
    const data = said?.data;
    if (Array.isArray(data) ? data.length > 0 : ++unread === 2) return;
    await new Promise((resolve) => setTimeout(resolve, EMPTY_RETRY_MS));
  }
}

async function offeredIn(ports: ExecPorts, cwd: string): Promise<Offered[]> {
  const until = Date.now() + LIST_BUDGET_MS;
  await loaded(ports, cwd);
  for (let retry = 0; ; retry += 1) {
    const data = (await request(ports, cwd, ["GET", located("/api/model", cwd)], until - Date.now()))?.data;
    if (!Array.isArray(data)) throw new Error(UNREADABLE);
    const last = retry === EMPTY_RETRIES || Date.now() + EMPTY_RETRY_MS >= until;
    if (data.length > 0 || last) return readOffered(data);
    await new Promise((resolve) => setTimeout(resolve, EMPTY_RETRY_MS));
  }
}

function readOffered(data: readonly unknown[]): Offered[] {
  const offered = data.flatMap((item) => {
    if (!isJsonRecord(item)) throw new Error(UNREADABLE);
    return item.enabled === false || item.status === "deprecated" ? [] : [readModel(item)];
  });
  const named = new Map<string, number>();
  for (const { row } of offered) named.set(row.label, (named.get(row.label) ?? 0) + 1);
  return offered.map((model) =>
    named.get(model.row.label) === 1 ? model : { ...model, row: { ...model.row, label: `${model.row.label} (${model.providerID})` } },
  );
}

function readModel({ providerID, id, name, variants, experimental }: Record<string, unknown>): Offered {
  if (!isName(providerID) || !isName(id)) throw new Error(UNREADABLE);
  const efforts = Array.isArray(variants)
    ? variants.flatMap((variant) => (isJsonRecord(variant) && isName(variant.id) ? [{ id: variant.id, label: variant.id }] : []))
    : [];
  const usual = isJsonRecord(experimental) ? experimental.defaultVariant : undefined;
  return {
    providerID,
    id,
    row: {
      id: rowId(providerID, id),
      label: isName(name) ? name : id,
      efforts,
      ...(isName(usual) && efforts.some((effort) => effort.id === usual) && { defaultEffort: usual }),
    },
  };
}

/** The id of the model OpenCode starts on in `cwd`; null when it does not say
 * within `waitMs`. The end of a command stopped then is not waited for. */
async function defaultIn(ports: ExecPorts, cwd: string, waitMs: number): Promise<string | null> {
  if (waitMs <= 0) return null;
  const said = request(ports, cwd, ["GET", located("/api/model/default", cwd)], waitMs).catch(() => null);
  const late = new Promise<null>((resolve) => setTimeout(resolve, waitMs, null));
  const usual = (await Promise.race([said, late]))?.data;
  return isJsonRecord(usual) && isName(usual.providerID) && isName(usual.id) ? rowId(usual.providerID, usual.id) : null;
}

/** The models offered in `cwd`, on the server `ports` name. */
export async function listModels(ports: ExecPorts, cwd: string): Promise<ModelCatalog> {
  const asked = Date.now();
  const models = (await offeredIn(ports, cwd)).map(({ row }) => row);
  if (models.length === 0) return { models };
  // The list is good without it.
  const defaultId = await defaultIn(ports, cwd, Math.min(DEFAULT_WAIT_MS, asked + LIST_BUDGET_MS - Date.now()));
  return { models, ...(defaultId !== null && models.some(({ id }) => id === defaultId) && { defaultId }) };
}

/**
 * An empty session in `cwd` on the chosen model, on the server the terminal
 * will open it on; its id. OpenCode takes a model or a variant it does not
 * have and repeats it back, so the choice is looked up first. The request is
 * never sent twice: a lost answer would leave two sessions.
 */
export async function prepareSession(ports: ExecPorts, cwd: string, choice: ModelChoice): Promise<string> {
  const { effort } = choice;
  const model = (await offeredIn(ports, cwd)).find(({ row }) => row.id === choice.id);
  if (!model) throw new Error(`OpenCode does not offer the model "${choice.id}" here`);
  if (effort !== undefined && !model.row.efforts.some(({ id }) => id === effort)) {
    throw new Error(`OpenCode does not offer the effort "${effort}" for "${choice.id}"`);
  }
  const { providerID, id } = model;
  const asked = { location: { directory: cwd }, model: { providerID, id, ...(effort !== undefined && { variant: effort }) } };
  const made = (await request(ports, cwd, ["POST", "/api/session", "--data", JSON.stringify(asked)]))?.data;
  if (!isJsonRecord(made) || !isName(made.id) || !isJsonRecord(made.model) || !isJsonRecord(made.location)) throw new Error(UNMADE);
  const took = made.model;
  const { directory } = made.location;
  if (
    took.providerID !== providerID || took.id !== id || (effort !== undefined && took.variant !== effort) ||
    typeof directory !== "string" || !sameDirectory(directory, cwd)
  ) throw new Error(UNMADE);
  return made.id;
}
