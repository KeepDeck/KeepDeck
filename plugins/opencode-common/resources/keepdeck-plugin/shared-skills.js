// @ts-check
// OpenCode 2.6.4 registers skills in a location's registry, independently
// of the process-wide config (core/src/config/plugin/skill{,-file}.ts).
import { lstat, readdir, readFile } from "node:fs/promises";
import { join } from "node:path";

/** @typedef {{id:string,name:string,description?:string,autoinvoke?:boolean,path:string,content:string}} Skill */
/** @typedef {{transform:(edit:(editor:{add:(skill:Skill)=>void})=>void)=>Promise<unknown>,reload:()=>Promise<void>}} Domain */

/** @param {unknown} value */
function flag(value) {
  const text = String(value).trim().toLowerCase();
  if (["true", "1", "on", "yes"].includes(text)) return true;
  if (["false", "0", "off", "no"].includes(text)) return false;
}

/** The server is the Bun executable, including for Native clients. Only
 * the server loads SKILL.md. The path preserves relative asset references.
 * @param {string} id @param {string} path @param {string} file
 * @returns {Skill} */
export function parseSkill(id, path, file) {
  const header = /^\uFEFF?---\r?\n([\s\S]*?)^---[ \t]*(?:\r?\n|$)/m.exec(file);
  if (!header || header.index) return { id, name: id, path, content: file };
  const yaml = Reflect.get(globalThis, "Bun").YAML;
  let data;
  try {
    data = yaml.parse(header[1]) ?? {};
  } catch {
    // Like OpenCode's ConfigMarkdown, accept descriptions with unquoted
    // colons and leading tags in skills imported from other agents.
    data = yaml.parse(header[1].replace(/^(name|description):[ \t]+(.+)$/gm,
      (_, key, value) => key + ": " + JSON.stringify(value))) ?? {};
  }
  const name = typeof data.name === "string" ? data.name : id;
  const autoinvoke = flag(data.metadata?.["opencode/autoinvoke"]) ??
    (flag(data["disable-model-invocation"]) ? false : undefined);
  return {
    id, name, path, content: file.slice(header[0].length),
    ...(typeof data.description === "string" && { description: data.description }),
    ...(autoinvoke !== undefined && { autoinvoke }),
  };
}

/** KeepDeck stages a flat collection of real folders, one per skill.
 * @param {string} dir */
async function readSkills(dir) {
  const skills = [];
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    if (!entry.isDirectory() || entry.name.startsWith(".")) continue;
    const path = join(dir, entry.name, "SKILL.md");
    try {
      if (!(await lstat(path)).isFile()) continue;
      skills.push(parseSkill(entry.name, path, await readFile(path, "utf8")));
    } catch (error) {
      // One unreadable manifest must not suppress all other skills.
      console.warn("KeepDeck could not load skill", entry.name, error);
    }
  }
  return skills;
}

/** @param {Domain | undefined} domain */
export async function locationSkills(domain) {
  /** @type {Skill[]} */
  let skills = [];
  /** @type {string | null} */
  let root = null;
  let version = "";
  let pending = Promise.resolve();
  await domain?.transform((editor) => {
    for (const skill of skills) editor.add(skill);
  });
  // KeepDeck replaces the staged workspace directory atomically. Recheck
  // the directory identity before a prompt without rereading unchanged files.
  const refresh = async () => {
    if (!domain) return;
    const dir = root;
    const info = dir ? await lstat(dir).catch(() => null) : null;
    const next = info?.isDirectory() ? JSON.stringify([dir, info.dev, info.ino, info.mtimeMs]) : "";
    if (version === next || dir !== root) return;
    const loaded = dir && next ? await readSkills(dir) : [];
    if (dir !== root) return;
    skills = loaded;
    await domain.reload();
    version = next;
  };
  const sync = () => {
    pending = pending.then(refresh, refresh);
    return pending;
  };
  return {
    /** Each peer identifies the staged view for this location. Never
     * combine different workspaces even if they opened the same realpath.
     * @param {Iterable<string | null>} dirs */
    update(dirs) {
      if (!domain) return;
      const views = new Set(dirs);
      root = views.size === 1 ? views.values().next().value ?? null : null;
      void sync().catch((error) => console.warn("KeepDeck could not reload skills", error));
    },
    ready: sync,
  };
}
