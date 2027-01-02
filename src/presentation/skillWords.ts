/** The words of the skills library nav. */
import type { SkillScope } from "../domain/skills";

/** The heading of a project's library when no group names the project. */
export const SKILLS_PROJECT_LABEL = "Project";

// The KIND of library, not which one — a different question from the group's
// own label, which names it. Kept deliberately generic: "New site skill" reads
// worse than "New project skill".
export const skillCreateTitle = (kind: SkillScope["kind"]): string =>
  `New ${kind === "global" ? "global" : "project"} skill`;

export function skillEmptyCopy(kind: SkillScope["kind"]): string {
  if (kind === "bundled") return "Bundled skills ship with KeepDeck — create your own in Global and copy any part";
  return kind === "global"
    ? "Nothing here yet — a global skill reaches every project"
    : "Nothing here yet — these stay with this project";
}
