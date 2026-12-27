import type { ArgSpec, CommandRegistry } from "../../domain/commands";
import { headAddress, seatsOnDeck, typedRoleId } from "../../domain/mail";
import type { CommandAsked } from "../../ipc/generated/roles/CommandAsked";
import type { CommandForm } from "../../ipc/generated/roles/CommandForm";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";
import type { Seat } from "../../ipc/generated/roles/Seat";
import type { Asker } from "../../ipc/generated/shell/Asker";
import {
  CATALOG_NOT_READ,
  formFaultWords,
  NEW_ROLE_LABEL_HINT,
  noSuchRoleWords,
  POWER_NAMES,
  roleNotDoneWords,
  ROLES_NOT_A_PANE,
  STANDING_NAMES,
} from "../../presentation/roleCatalogWords";
import { READ_ROLE_TITLE, readRole, ROLE_CHARTER_HINT, ROLE_CORE_HINT, rolesListed } from "../../presentation/roleCommandView";
import { commandAsker } from "../asker";
import type { CommandDeck } from ".";
import { rawStr, requiredStr, text } from "./args";

/**
 * The role catalog as commands: what any caller may read of it, and a role
 * an agent makes. Editing and removing a role are the person's, in
 * Settings, and are no command.
 *
 * Nothing here judges a role. A list and a read give the page's copy of the
 * catalog, the one the doors judge against, field by field as the agent's
 * view says; a create hands the arguments as they came, with who asks and
 * the seats the deck holds, to the catalog in Rust. That catalog reads the
 * form, judges it and writes it, and its answer is said here in its words.
 */

/** The role catalog as the roles commands use it: the page's copy, and a
 * create asked of Rust through the page's catalog owner — answered once
 * the page holds a role made. */
export interface RoleCommandPort {
  catalog(): RoleCatalog | null;
  create(asker: Asker, held: readonly Seat[], form: CommandForm): Promise<CommandAsked>;
}

export interface RoleCommandDeps {
  deck(): CommandDeck;
  roles: RoleCommandPort;
}

const ID: ArgSpec = {
  name: "id",
  type: "string",
  required: true,
  description: "The role's id, as roles.list gives it",
};

const LABEL: ArgSpec = {
  name: "label",
  type: "string",
  required: true,
  description: NEW_ROLE_LABEL_HINT,
};

const SUMMARY: ArgSpec = {
  name: "summary",
  type: "string",
  required: true,
  description: "One line every teammate of its holders is told — what they are for",
};

const CORE: ArgSpec = {
  name: "core",
  type: "string",
  description: ROLE_CORE_HINT,
};

const CHARTER: ArgSpec = {
  name: "charter",
  type: "string",
  required: true,
  description: ROLE_CHARTER_HINT,
};

/** Composed when the commands are made — after the first catalog, which
 * says the head's address. */
const implementsArg = (): ArgSpec => ({
  name: "implements",
  type: "string",
  description: `A built-in's pseudonym its holders sit at and stand as — one roles.list gives as implementable: reviewer seats them at reviewer-1, reviewer-2, …; ${headAddress()} makes a role that heads the team. Leave standing and repeatable out with it. Omitted, the role sits at a pseudonym of its own, its id`,
});

const STANDING: ArgSpec = {
  name: "standing",
  type: "string",
  description: `For a role at a pseudonym of its own: ${STANDING_NAMES}; reports when omitted`,
};

const REPEATABLE: ArgSpec = {
  name: "repeatable",
  type: "boolean",
  description: "For a role at a pseudonym of its own: whether a team holds several, numbered (true, when omitted), or one",
};

const GRANTS: ArgSpec = {
  name: "grants",
  type: "string",
  description: `The powers its holders get, comma separated, from these: ${POWER_NAMES}. None when omitted, and never more than your own role grants`,
};

export function registerRoleCommands(registry: CommandRegistry, deps: RoleCommandDeps): (() => void)[] {
  const catalogNow = (): RoleCatalog => {
    const catalog = deps.roles.catalog();
    if (catalog === null) throw new Error(CATALOG_NOT_READ);
    return catalog;
  };

  return [
    registry.register({
      id: "roles.list",
      title: "List roles",
      args: [],
      run: async () => rolesListed(catalogNow()),
    }),

    registry.register({
      id: "roles.read",
      title: READ_ROLE_TITLE,
      args: [ID],
      run: async (args) => {
        const catalog = catalogNow();
        // As an id is typed, by the page's one reading of it — the id the
        // catalog is asked for, and named so when it has none.
        const id = typedRoleId(requiredStr(args, "id"));
        const role = catalog.roles.find((candidate) => candidate.id === id);
        if (role === undefined) throw new Error(noSuchRoleWords(id));
        return readRole(role);
      },
    }),

    registry.register({
      id: "roles.create",
      title: "Create a role — it takes a role that grants making roles, and the role made grants no more than yours; editing or removing one is the person's, in Settings",
      args: [LABEL, SUMMARY, CORE, CHARTER, implementsArg(), STANDING, REPEATABLE, GRANTS],
      run: async (args, source) => {
        const workspaces = deps.deck().workspaces;
        const asker = commandAsker(source, workspaces);
        if (asker === null) throw new Error(ROLES_NOT_A_PANE);
        // As they came: the catalog reads them, its tidying included.
        const form: CommandForm = {
          label: text(args, "label"),
          summary: text(args, "summary"),
          core: rawStr(args, "core") ?? null,
          charter: text(args, "charter"),
          implements: rawStr(args, "implements") ?? null,
          standing: rawStr(args, "standing") ?? null,
          repeatable: typeof args.repeatable === "boolean" ? args.repeatable : null,
          grants: rawStr(args, "grants") ?? null,
        };
        const answer = await deps.roles.create(asker, seatsOnDeck(workspaces), form);
        if (answer.kind === "badForm") throw new Error(formFaultWords(answer.fault));
        const { asked } = answer;
        if (asked.kind === "done") return { id: asked.id };
        throw new Error(roleNotDoneWords(asked));
      },
    }),
  ];
}
