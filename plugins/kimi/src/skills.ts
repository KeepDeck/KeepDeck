import type { PluginEnv, SpawnSkillsInput } from "@keepdeck/plugin-api";
import { kimiHome } from "./home";

/**
 * The skills a pane of kimi reads. `--skills-dir` REPLACES the folders kimi
 * finds by itself, so the staged library alone would hide the project's and
 * the user's skills. The flag repeats, so every launch that carries the
 * library names those folders too.
 *
 * Of two skills with one name kimi takes the one from the folder named first:
 * the project's, as kimi does by itself and as a codex pane gets it; then the
 * library's; then the user's own.
 *
 * kimi reads a relative folder at the project's root — the nearest `.git` up,
 * else the pane's cwd — and passes over one that is not there (2.10.2, live).
 *
 * No library skills, no flag: kimi's own discovery finds the same folders.
 */
export async function kimiSkillsArgs(skills: SpawnSkillsInput | undefined, env: PluginEnv): Promise<string[]> {
  if (!skills) return [];
  const folders = [
    ".kimi-code/skills",
    ".agents/skills",
    skills.dir,
    `${await kimiHome(env)}/skills`,
    "~/.agents/skills",
  ];
  return folders.flatMap((folder) => ["--skills-dir", folder]);
}
