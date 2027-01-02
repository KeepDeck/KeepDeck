import {
  skillDraftOf,
  skillScopeKey,
  type SkillLibraryScope,
  type SkillScope,
} from "../../domain/skills";
import type { LibrarySkill } from "../../app/skillsLibrary";
import { skillCreateTitle, skillEmptyCopy } from "../../presentation/skillWords";
import { LibraryNav, type LibraryNavCopy, type LibraryNavGroup } from "../library/LibraryNav";

export type SkillsNavGroup = LibraryNavGroup<SkillScope, SkillLibraryScope, LibrarySkill>;

/** What the skills nav says — the words, apart from the component that lays
 * them out. The description under a row is read through the same projection
 * every other surface uses, so the nav and the editor see one skill. */
export const SKILLS_NAV_COPY: LibraryNavCopy<SkillScope, SkillLibraryScope, LibrarySkill> = {
  ariaLabel: "Skills library",
  scopeKey: skillScopeKey,
  describe: (skill) => skillDraftOf(skill).description || undefined,
  createTitle: (scope) => skillCreateTitle(scope.kind),
  emptyCopy: (scope) => skillEmptyCopy(scope.kind),
};

interface SkillsNavProps {
  groups: SkillsNavGroup[];
  emptyMeans: "loading" | "unknown" | "empty";
  busy: boolean;
  isActive(skill: LibrarySkill): boolean;
  onOpen(skill: LibrarySkill): void;
  onCreate(scope: SkillLibraryScope): void;
}

/** The skills library nav — the shared nav under the skills copy. */
export function SkillsNav(props: SkillsNavProps) {
  return <LibraryNav copy={SKILLS_NAV_COPY} {...props} />;
}
