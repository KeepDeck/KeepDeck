import { CommandRefusal } from "../../presentation/commandFailure";
import type { CommandRegistry } from "../../domain/commands";
import { headAddress, seatsOnDeck, typedRoleId } from "../../domain/mail";
import type { CommandAsked } from "../../ipc/generated/roles/CommandAsked";
import type { CommandForm } from "../../ipc/generated/roles/CommandForm";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";
import type { Seat } from "../../ipc/generated/roles/Seat";
import type { Asker } from "../../ipc/generated/shell/Asker";
import {
  CATALOG_NOT_READ,
  formFaultWords,
  noSuchRoleWords,
  roleCommandFailure,
  ROLES_NOT_A_PANE,
} from "../../presentation/roleCatalogWords";
import { readRole, ROLE_COMMAND_WORDS as words, roleCatalogWarning, rolesListed } from "../../presentation/roleCommandView";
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

export function registerRoleCommands(registry: CommandRegistry, deps: RoleCommandDeps): (() => void)[] {
  const catalogNow = (): RoleCatalog => {
    const catalog = deps.roles.catalog();
    if (catalog === null) throw new CommandRefusal(CATALOG_NOT_READ);
    return catalog;
  };

  return [
    registry.register({
      id: "roles.list",
      title: words.list,
      args: [],
      run: async () => rolesListed(catalogNow()),
    }),

    registry.register({
      id: "roles.read",
      title: words.read,
      args: [{ name: "id", type: "string", required: true, description: words.id }],
      run: async (args) => {
        const catalog = catalogNow();
        // As an id is typed, by the page's one reading of it — the id the
        // catalog is asked for, and named so when it has none.
        const id = typedRoleId(requiredStr(args, "id"));
        const role = catalog.roles.find((candidate) => candidate.id === id);
        const warning = roleCatalogWarning(catalog, id);
        if (role === undefined) throw new CommandRefusal(noSuchRoleWords(id, warning));
        return readRole(role, warning);
      },
    }),

    registry.register({
      id: "roles.create",
      title: words.create,
      args: [
        { name: "label", type: "string", required: true, description: words.label },
        { name: "summary", type: "string", required: true, description: words.summary },
        { name: "core", type: "string", description: words.core },
        { name: "charter", type: "string", required: true, description: words.charter },
        { name: "implements", type: "string", description: words.implements(headAddress()) },
        { name: "standing", type: "string", description: words.standing },
        { name: "repeatable", type: "boolean", description: words.repeatable },
        { name: "grants", type: "string", description: words.grants },
      ],
      run: async (args, source) => {
        const workspaces = deps.deck().workspaces;
        const asker = commandAsker(source, workspaces);
        if (asker === null) throw new CommandRefusal(ROLES_NOT_A_PANE);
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
        if (answer.kind === "badForm") throw new CommandRefusal(formFaultWords(answer.fault));
        const { asked } = answer;
        if (asked.kind === "done") return { id: asked.id };
        throw new CommandRefusal(roleCommandFailure(asked));
      },
    }),
  ];
}
