// @ts-check
// OpenCode 2.6.4 registers skills in a location's registry, independently
// of the process-wide config (core/src/config/plugin/skill{,-file}.ts).
import { snapshot } from "./shared-snapshot.js";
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

/** @typedef {Awaited<ReturnType<typeof snapshot>>} View */
/** @typedef {"ready" | "conflict" | "invalid"} Decision */
/** @typedef {{dir:string|null, admitted:boolean, report:(result:Decision)=>void}} Member */

/** All terminals on a canonical project path share one OpenCode location.
 * Keep its current view until the last compatible terminal leaves. A second
 * directory with identical bytes can then supply the same relative assets.
 * @param {Domain | undefined} domain */
export async function locationSkills(domain) {
  /** @type {Set<Member>} */
  const members = new Set();
  /** @type {Skill[]} */
  let skills = [];
  const empty = await snapshot(null);
  /** @type {Pick<View, "dir" | "digest">} */
  let active = empty;
  let pending = Promise.resolve();
  let queued = false;
  await domain?.transform((editor) => {
    for (const skill of skills) editor.add(skill);
  });

  async function refresh() {
    queued = false;
    const checking = [...members];
    /** @type {Map<string|null,View>} */
    const views = new Map();
    for (const dir of new Set(checking.map((m) => m.dir))) {
      if (dir !== null && !domain) continue;
      try {
        views.set(dir, dir === null ? empty : await snapshot(dir));
      } catch {
        // Never admit a new terminal against a missing or unreadable view.
        // Removal of the owner's staged directory clears its old skills.
      }
    }
    const live = checking.filter((m) => members.has(m));
    const existing = live.filter((m) => m.admitted);
    const candidates = (existing.length ? existing : live).flatMap((m) => views.get(m.dir) ?? []);
    const retained = existing.length ? candidates.find((v) => v.dir === active.dir && v.digest === active.digest)
      ?? candidates.find((v) => v.digest === active.digest) : undefined;
    const chosen = retained ?? candidates[0] ?? empty;
    if (chosen.digest !== active.digest || chosen.dir !== active.dir) {
      const loaded = [];
      for (const [id, file] of chosen.manifests) {
        try {
          loaded.push(parseSkill(id, join(chosen.dir ?? "", id, "SKILL.md"), file));
        } catch (error) {
          console.warn("KeepDeck could not load skill", id, error);
        }
      }
      const previous = skills;
      skills = loaded;
      try {
        await domain?.reload();
        active = { dir: chosen.dir, digest: chosen.digest };
      } catch (error) {
        skills = previous;
        throw error;
      }
    }
    for (const member of live) {
      if (!members.has(member)) continue;
      const view = views.get(member.dir);
      if (!view || view.digest !== active.digest) {
        members.delete(member);
        member.report(view ? "conflict" : "invalid");
      } else if (!member.admitted) {
        member.admitted = true;
        member.report("ready");
      }
    }
  }
  const sync = () => {
    // Coalesce arrivals before a scan starts. A change during a scan
    // still gets its own fresh read after the current reload finishes.
    if (queued) return pending;
    queued = true;
    pending = pending.then(refresh, refresh);
    return pending;
  };
  return {
    /** @param {string|null} dir @param {(decision: Decision)=>void} report */
    claim(dir, report) {
      const member = { dir, admitted: false, report };
      members.add(member);
      void sync().catch(() => {
        if (members.delete(member)) report("invalid");
      });
      return () => {
        if (members.delete(member)) void sync().catch((error) => console.warn("KeepDeck could not reload skills", error));
      };
    },
    ready: sync,
    hasSkills: () => skills.length > 0,
  };
}
