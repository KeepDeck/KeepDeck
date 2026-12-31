import { isJsonRecord, type GitSyncAccess, type GitSyncOption, type GitSyncOptions,
  type GitSyncPreferences, type GitSyncStrategy } from "@keepdeck/plugin-api";

export type SyncKind = "fetch" | "pull" | "push";
export type SyncChoice = { pull: GitSyncStrategy } | { kind: SyncKind; option: GitSyncOption };
// While storage loads, an explicit FF-only choice must differ from no choice.
type SyncEdits = Partial<GitSyncPreferences>;
export type SyncSettings = ReadonlyMap<string, SyncEdits>;
export const defaultSync: GitSyncPreferences = { remote: null, pull: "ffOnly", access: [] };

export function primarySync(options: GitSyncOptions | undefined, kind: SyncKind) {
  const targets = options?.[kind].filter(option => option.primary && !option.reason);
  return targets?.length === 1 ? targets[0] : undefined;
}

export function syncDestinations(options: GitSyncOption[]) {
  const grouped = new Map<string, { key: string; first: GitSyncOption; choices: GitSyncOption[] }>();
  for (const option of options) {
    const key = JSON.stringify([option.remote, option.reference, option.address]);
    const previous = grouped.get(key);
    if (previous) previous.choices.push(option);
    else grouped.set(key, { key, first: option, choices: [option] });
  }
  return [...grouped.values()];
}

// The provider owns address validation. Persist only public addresses, never
// userinfo from an HTTPS URL, query parameters, SSH keys or an intent.
const bytes = new TextEncoder();
function remoteName(value: unknown): value is string {
  return typeof value === "string" && !!value && !/[\s@?#]/.test(value) && bytes.encode(value).length <= 255;
}

function publicAddress(value: string) {
  if (/[\s?#]/.test(value) || bytes.encode(value).length > 2048) return false;
  if (value.startsWith("https://")) return /^https:\/\/[^@/]+\//.test(value);
  if (value.startsWith("ssh://")) return /^ssh:\/\/(?:[\w.-]+@)?[^@/]+\//.test(value);
  return !value.includes("://") && /^(?:[\w.-]+@)?[^@/:]+:[^@]+$/.test(value);
}

function readAccess(value: unknown): GitSyncAccess | undefined {
  if (!isJsonRecord(value)) return;
  const { remote, direction, address, access } = value;
  if (!remoteName(remote) || typeof address !== "string" || !publicAddress(address) ||
      (direction !== "fetch" && direction !== "push") ||
      (access !== "anonymous" && access !== "systemCredentials" && access !== "sshAgent")) return;
  return { remote, direction, address, access };
}

function remember(access: GitSyncAccess[], item: GitSyncAccess) {
  return [...access.filter(a => a.direction !== item.direction || a.remote !== item.remote), item].slice(-64);
}

export function chooseSync(previous: SyncEdits, choice: SyncChoice): SyncEdits {
  if ("pull" in choice) return { ...previous, pull: choice.pull };
  const { remote, address, access } = choice.option;
  const item = readAccess({ remote, address, access, direction: choice.kind === "push" ? "push" : "fetch" });
  return { ...previous,
    ...(choice.kind === "fetch" && remoteName(remote) ? { remote } : {}),
    ...(item ? { access: remember(previous.access ?? [], item) } : {}) };
}

const maxCheckouts = 16;
export function withSync(previous: SyncSettings | undefined, checkout: string, value: SyncEdits) {
  const settings = new Map(previous);
  settings.delete(checkout);
  settings.set(checkout, value);
  const oldest = settings.keys().next();
  if (settings.size > maxCheckouts && !oldest.done) settings.delete(oldest.value);
  return settings;
}

export function restoreSync(saved: SyncSettings, edits: SyncSettings | undefined) {
  let settings = saved;
  for (const [key, changes] of edits ?? []) {
    const stored = saved.get(key);
    const access = (changes.access ?? []).reduce(remember, stored?.access ?? []);
    settings = withSync(settings, key, { ...stored, ...changes, access });
  }
  return settings;
}

export function readSyncSettings(raw: unknown) {
  const settings = new Map<string, GitSyncPreferences>();
  if (!Array.isArray(raw)) return settings;
  const rows: unknown[] = raw;
  for (const pair of rows.slice(-maxCheckouts)) {
    if (!Array.isArray(pair)) continue;
    const parts: unknown[] = pair;
    const [key, value] = parts;
    if (typeof key !== "string" || !key || key.length > 256 || !isJsonRecord(value)) continue;
    const { remote, pull } = value;
    const entries: unknown[] = Array.isArray(value.access) ? value.access : [];
    let access: GitSyncAccess[] = [];
    for (const entry of entries.slice(-64)) {
      const item = readAccess(entry);
      if (item) access = remember(access, item);
    }
    settings.set(key, { remote: remoteName(remote) ? remote : null, access,
      pull: pull === "merge" || pull === "rebase" ? pull : "ffOnly" });
  }
  return settings;
}
