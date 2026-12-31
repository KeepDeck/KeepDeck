/**
 * What the role catalog says: one sentence per thing it could not make of a
 * role file, per refusal of a change, and per way a change came back with no
 * answer. The catalog — `keepdeck-roles` — hands over codes and data, never
 * English; the Settings form says these words, so a file and a form that
 * fail the same check read the same. The person reading them is the one who
 * can fix the file.
 */
import { listed } from "../domain/listed";
import { headAddress } from "../domain/mail";
import type { Asked } from "../ipc/generated/roles/Asked";
import type { Capability } from "../ipc/generated/roles/Capability";
import type { DeclaredStanding } from "../ipc/generated/roles/DeclaredStanding";
import type { Fault } from "../ipc/generated/roles/Fault";
import type { FolderFault } from "../ipc/generated/roles/FolderFault";
import type { FormFault } from "../ipc/generated/roles/FormFault";
import type { IdProblem } from "../ipc/generated/roles/IdProblem";
import type { PowerRefusal } from "../ipc/generated/roles/PowerRefusal";
import type { Problem } from "../ipc/generated/roles/Problem";
import type { Refusal } from "../ipc/generated/roles/Refusal";
import type { TextProblem } from "../ipc/generated/roles/TextProblem";
import type { Unparsed } from "../ipc/generated/roles/Unparsed";
import { STANDING_WORDS } from "./rolePlaceView";

/** The grammar every label is written in — said under the label field and
 * when a save is refused for it, so the two read the same. */
const LABEL_GRAMMAR = "Use only A–Z, a–z, digits, spaces and hyphens in the label.";

/** What the form says under a new role's label before anything is typed:
 * what the label is made into — the role's name in the catalog, which is
 * its address only for a role of its own pseudonym, so it is never called
 * one here. Which labels the catalog takes it says when one is refused. */
export const NEW_ROLE_LABEL_HINT = `${LABEL_GRAMMAR} Deep Reviewer becomes deep-reviewer. The resulting id must start with a letter, fit in 24 characters and avoid endings like -2.`;

/** Why the id a file's NAME spells cannot name a role: the person who can
 * fix it renames the file. */
export function idProblemWords(problem: IdProblem): string {
  switch (problem) {
    case "notAnAddress":
      return "a role id is typed as an address: lowercase letters, digits and dashes, starting with a letter";
    case "tooLong":
      return "a role id that long is not an address anyone types";
    case "numberedTail":
      return "a role id cannot end in a dash and digits — that tail is how holders are numbered (impl-2 is the second impl)";
    case "reserved":
      return "that id is a word the deck reads as something other than a role";
  }
}

/** Why the id a new role's LABEL makes cannot name a role: the person who
 * can fix it typed the label, never an id. Said as the role's name in the
 * catalog, never its address: that is its pseudonym's. */
function labelIdWords(problem: IdProblem): string {
  switch (problem) {
    case "notAnAddress":
      return "The id made from the label must start with a letter (A–Z or a–z).";
    case "tooLong":
      return `The id made from the label is too long. ${NEW_ROLE_LABEL_HINT}`;
    case "numberedTail":
      return "KeepDeck reserves a hyphen followed by digits at the end of an id for numbered team members. Try a label like Reviewer2 instead of Reviewer 2.";
    case "reserved":
      return "that label makes a name the deck reads as something other than a role";
  }
}

/** What each power lets its holder do, keyed by the name a role file
 * spells it with — every power, since the type demands each. */
export const CAPABILITY_WORDS: Record<Capability, string> = {
  assignWork: "hands out work as mail tasks",
  manageRoster: "changes the roles on its own team",
  createRoles: "makes new roles",
  manageAgents: "starts and controls agents",
  manageBoard: "manages the team's tasks",
};

/** Where a role of one's own may stand, by the name a role file spells it
 * with — every such standing, since the type demands each, each in the one
 * wording a standing has. */
const DECLARED_STANDING_WORDS: Record<DeclaredStanding, string> = {
  reports: STANDING_WORDS.reports,
  peer: STANDING_WORDS.peer,
};

/** Every standing a role of one's own declares, as a choice is named. */
export const STANDING_NAMES = listed(
  Object.entries(DECLARED_STANDING_WORDS).map(([name, stands]) => `"${name}" (${stands})`),
  "or",
);

/** Every power by the name a role file spells it with, and what it lets
 * its holder do — what a name for a power is picked from. */
export const POWER_NAMES = Object.entries(CAPABILITY_WORDS)
  .map(([name, does]) => `"${name}" (${does})`)
  .join(", ");

/** Why an agent's powers did not reach what it asked — the one answer of
 * every judge that bounds it by them: making a role, starting an agent,
 * changing a member's role. A person is never bounded by a power, so these
 * speak to an agent. Each power is said as the role that grants it, in
 * the words a file's hint uses; too much asked names what to drop. */
export function powerRefusalWords(refusal: PowerRefusal): string {
  switch (refusal.kind) {
    case "mayNot":
      return `that takes a role that ${CAPABILITY_WORDS[refusal.power]}, and yours does not`;
    case "beyondOwn":
      return `that would hand on more than your own role grants — a role that ${listed(
        refusal.excess.map((power) => CAPABILITY_WORDS[power]),
        "and",
      )}`;
  }
}

function folderFaultWords(fault: FolderFault): string {
  switch (fault.kind) {
    case "failed":
      return `the system said: ${fault.detail}`;
    case "noAnswer":
      return "it gave no answer";
  }
}

export function textProblemWords(problem: TextProblem): string {
  switch (problem) {
    case "noLabel":
      return "label is missing or empty";
    case "noSummary":
      return "summary is missing or empty";
    case "blankCharter":
      return "Provide at least one charter paragraph. Each paragraph needs text.";
  }
}

function unparsedWords(unparsed: Unparsed): string {
  switch (unparsed) {
    case "notText":
      return "the file is not UTF-8 text";
    case "notJson":
      return "the file is not valid JSON";
    case "notObject":
      return "the record is not an object";
  }
}

/** A pseudonym no built-in role has, asked to be implemented — a file's
 * fault and a write's refusal alike, as one rule judges both. */
const UNKNOWN_PSEUDONYM = "implements must name a built-in role — only a built-in's pseudonym is implemented, and a role of yours declares its own";

function faultWords(fault: Fault): string {
  switch (fault.kind) {
    case "unparsed":
      return unparsedWords(fault.code);
    case "badId":
      return idProblemWords(fault.code);
    case "badRepeatable":
      return "repeatable must be true or false";
    case "badStanding":
      return 'standing can be "leads", "reports" or "peer"';
    case "repeatableHead":
      return "a role that leads is held once — a team has one head — so it cannot be repeatable";
    case "badImplements":
      return "implements must be the name of a built-in role, as text";
    case "unknownPseudonym":
      return UNKNOWN_PSEUDONYM;
    case "implementsWithShape":
      return "a role that implements a pseudonym stands and is numbered as that one is — leave standing and repeatable out";
    case "badGrants":
      return `grants must be a list of these names: ${POWER_NAMES}`;
    case "badTexts":
      return textProblemWords(fault.code);
  }
}

export function roleProblemWords(problem: Problem): string {
  switch (problem.kind) {
    case "unreadable":
      return `${problem.id}: ${faultWords(problem.fault)}`;
    case "builtInUnreadable":
      return `${problem.id}: ${faultWords(problem.fault)} — using the built-in texts`;
    case "shapeIgnored":
      return `${problem.id}: implements, repeatable, standing and grants are the deck's to decide for a built-in role — a record edits the texts`;
    case "coreIgnored":
      return `${problem.id}: coreLines must be a whole number, no more than the charter has paragraphs — the role works with its whole charter as details, and saving it drops the mark`;
    case "notReadBack":
      return "the role folder could not be re-read. Showing the last known records with successful changes applied.";
    case "folderUnreadable":
      return `the stored role files could not be read (${folderFaultWords(problem.fault)}) — running on the built-in roles, and NOT saving role edits this session: a save could overwrite records that were never seen. Restart to try again.`;
    case "catalogStopped":
      return "the role catalog stopped — the roles shown are the last it could tell, the built-in roles if it told none, and role edits are NOT saved this session. Restart to try again.";
  }
}

export function roleRefusalWords(refusal: Refusal): string {
  switch (refusal.kind) {
    case "folderUnreadable":
      return "the stored role files could not be read when KeepDeck started — changing them now could overwrite records this session never saw. Restart to edit roles.";
    case "badLabel":
      return LABEL_GRAMMAR;
    case "badId":
      return labelIdWords(refusal.code);
    case "taken":
      return "the name that label makes is taken already — by a role this deck knows, or by a file in the role folder";
    case "noSuchRole":
      return "the catalog has no such role any more";
    case "otherSpelling":
      return `a file named "${refusal.code.file}" stands under another spelling of this role's name — a change under this spelling never reaches it; remove that file by its own name first`;
    case "builtInShape":
      return "a built-in role's grants are the deck's — an edit changes its texts";
    case "unknownPseudonym":
      return UNKNOWN_PSEUDONYM;
    case "badTexts":
      return textProblemWords(refusal.code);
    case "badSummary":
      return "a summary is one line — every teammate is told it as it stands, so it holds no line break, tab or other control character";
    case "writeFailed":
      return `the role file could not be written — ${folderFaultWords(refusal.code.fault)}`;
    case "power":
      return powerRefusalWords(refusal.code);
    case "held":
      return "a pane on the deck still holds the role that label would make again — only the person can make it again, in Settings";
    case "personOnly":
      return "only the person edits or removes a role, in Settings";
  }
}

/** Why a roles command found no role under the id it was given. */
export function noSuchRoleWords(id: string, warning?: string): string {
  if (warning) return `Role "${id}" is unavailable. ${warning}`;
  return `the catalog has no role "${id}" — roles.list names every one`;
}

/** Why a role is not made for a call that comes from no pane on the deck. */
export const ROLES_NOT_A_PANE = "only an agent in a pane on the deck makes roles this way — this connection is not attached to one";

/** Why a roles command answers nothing before the page holds a catalog. */
export const CATALOG_NOT_READ = "the role catalog is not read yet — ask again in a moment";

/** Why a command's arguments made no create — said to the agent that typed
 * them, in the arguments' own names. */
export function formFaultWords(fault: FormFault): string {
  switch (fault.kind) {
    case "bothPlaces":
      return "a role that implements a pseudonym stands and is numbered as that one does — give implements, or standing and repeatable, not both";
    case "unknownStanding":
      return `standing "${fault.given}" is none a role of its own takes — ${STANDING_NAMES}; a role that heads the team implements "${headAddress()}" instead`;
    case "unknownPower":
      return `"${fault.name}" names no power — grants are named from these: ${POWER_NAMES}`;
  }
}

/** What a change came back with, or null when it was done. */
export function roleAskedWords(asked: Asked): string | null {
  return asked.kind === "done" ? null : roleNotDoneWords(asked);
}

/** Only the local settings surface displays the operating system's detail. */
export function roleCommandFailure(asked: Exclude<Asked, { kind: "done" }>): string {
  if (asked.kind === "refused" && asked.refusal.kind === "writeFailed") {
    return "The role file could not be written. Check the role list before retrying.";
  }
  return roleNotDoneWords(asked);
}

/** Why a change was not done, or why whether it was is not known. */
export function roleNotDoneWords(asked: Exclude<Asked, { kind: "done" }>): string {
  switch (asked.kind) {
    case "refused":
      return roleRefusalWords(asked.refusal);
    case "notSent":
      return "the role catalog is not running — nothing was changed";
    case "unanswered":
      return "the role catalog has not answered in time, or stopped before it did — whether the change landed shows in the role list";
  }
}
