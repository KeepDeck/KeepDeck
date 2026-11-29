// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Asked } from "../../ipc/generated/roles/Asked";
import type { ChangeForm } from "../../ipc/generated/roles/ChangeForm";
import type { Role } from "../../ipc/generated/roles/Role";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";

// The section talks to the real catalog manager over a channel the test
// tells: the catalog is Rust's, so here it is told as Rust tells it, and a
// change is answered as Rust answers — what the form sends and what it says
// is the section's; whether a change is right is the catalog's, tested there.
const rolesIpc = vi.hoisted(() => {
  const channel = { tell: (_catalog: RoleCatalog) => {}, answers: [] as Asked[] };
  return {
    channel,
    rolesSubscribe: vi.fn(async (onCatalog: (catalog: RoleCatalog) => void) => {
      channel.tell = onCatalog;
    }),
    rolesChange: vi.fn(async (_change: ChangeForm): Promise<Asked> => channel.answers.shift() ?? { kind: "done" }),
    rolesRebriefed: vi.fn(async () => {}),
  };
});
vi.mock("../../ipc/roles", () => rolesIpc);

import { initRoleCatalog } from "../../app/testing";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import { NEW_ROLE_LABEL_HINT } from "../../presentation/roleCatalogWords";
import { roleEditorView } from "../../presentation/teamRolesView";
import { TeamRolesSection } from "./TeamRolesSection";
import { present } from "@keepdeck/plugin-api/testing";
import { instanceOf } from "../../testing/values.test-support";

let root: Root;

const own = (id: string, label: string): Role => ({
  id,
  pseudonym: id,
  label,
  summary: "writes it down",
  charter: ["You DOCUMENT."],
  repeatable: true,
  standing: "reports",
  grants: [],
  origin: "own",
  stored: true,
});

/** The shipped catalog with `change` made to the role of `id`. */
const withBuiltIn = (id: string, change: Partial<Role>): RoleCatalog => ({
  ...shipped,
  roles: shipped.roles.map((role) => (role.id === id ? { ...role, ...change } : role)),
});

const withOwn = (...roles: Role[]): RoleCatalog => ({ ...shipped, roles: [...shipped.roles, ...roles] });

/** Tell the page `catalog`, as Rust does when it changes. */
const tell = (catalog: RoleCatalog) => act(async () => rolesIpc.channel.tell(catalog));

beforeEach(() => {
  rolesIpc.rolesChange.mockClear();
  rolesIpc.channel.answers = [];
});

afterEach(async () => {
  await act(async () => root.unmount());
});

async function mount(catalog: RoleCatalog = shipped): Promise<void> {
  const init = initRoleCatalog();
  rolesIpc.channel.tell(catalog);
  await init;
  document.body.innerHTML = "<div id='host'></div>";
  root = createRoot(present(document.getElementById("host"), "element \"host\""));
  await act(async () => root.render(createElement(TeamRolesSection)));
}

const button = (text: string) =>
  present(Array.from(document.querySelectorAll("button")).find(
    (candidate) => candidate.textContent === text,
  ), `button "${text}"`);

const row = (contains: string) =>
  present(Array.from(document.querySelectorAll<HTMLButtonElement>(".roles__row")).find(
    (candidate) => present(candidate.textContent, "role row text").includes(contains),
  ), `role row containing "${contains}"`);

const field = (label: string) =>
  present(document.querySelector<HTMLInputElement | HTMLTextAreaElement>(
    `[aria-label="${label}"]`,
  ), `element [aria-label="${label}"]`);

const inputField = (label: string) =>
  instanceOf(field(label), HTMLInputElement, `input ${label}`);

const alert = () => present(document.querySelector('[role="alert"]'), "the alert").textContent;

/** Type into a controlled React input/textarea: set via the native setter
 * (bypassing React's value tracker) and fire a bubbling `input` event. */
function type(el: HTMLInputElement | HTMLTextAreaElement, text: string) {
  const proto =
    el instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  const set = present(present(Object.getOwnPropertyDescriptor(proto, "value"), "field value property descriptor").set, "field value setter");
  act(() => {
    set.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

const click = (el: HTMLElement) => act(async () => el.click());

describe("TeamRolesSection", () => {
  it("lists the built-ins, and a role of the user's own as yours", async () => {
    await mount(withOwn(own("docs", "Docs")));
    expect(row("Lead").textContent).not.toContain("edited");
    expect(row("Peer")).toBeDefined();
    expect(row("Docs").textContent).toContain("yours");
  });

  it("sends a built-in's texts as typed, keeping what it is, and a reset removes its file", async () => {
    await mount();
    await click(row("Lead"));
    type(inputField("Role label"), "Architect");
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith(expect.objectContaining({ kind: "edit", id: "lead", label: "Architect", grants: null }));
    await tell(withBuiltIn("lead", { label: "Architect", origin: "edited", stored: true }));
    expect(row("Architect").textContent).toContain("edited");

    await click(row("Architect"));
    await click(button("Reset to default"));
    expect(rolesIpc.rolesChange).toHaveBeenLastCalledWith({ kind: "remove", id: "lead" });
  });

  it("sends a new role as the person typed it, and closes once it is done", async () => {
    await mount();
    await click(button("+ Add role"));
    // No id to type: the catalog makes it of the label.
    expect(document.querySelector('[aria-label="Role id"]')).toBeNull();
    expect(document.querySelector(".roles__editor")?.textContent).toContain(NEW_ROLE_LABEL_HINT);
    type(inputField("Role label"), " Deep Reviewer ");
    type(inputField("Role summary"), "writes it down");
    type(field("Role charter"), "You DOCUMENT.\nYou do not edit code.");
    expect(document.querySelector(".roles__repeatable")?.textContent).toBe(roleEditorView(null).several);
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith({
      kind: "create",
      label: " Deep Reviewer ",
      summary: "writes it down",
      charter: "You DOCUMENT.\nYou do not edit code.",
      shape: { place: { kind: "declares", standing: "reports", repeatable: true }, grants: [] },
    });
    expect(document.querySelector('[aria-label="Role label"]')).toBeNull();
  });

  it("makes a head at the head's pseudonym, asking nothing about several", async () => {
    // Picked to head the team, a role is one per team: the box that would
    // say otherwise is gone, and what is sent seats it where the head sits.
    await mount();
    await click(button("+ Add role"));
    type(inputField("Role label"), "Chief");
    type(inputField("Role summary"), "runs it");
    type(field("Role charter"), "You RUN it.");
    const head = [...document.querySelectorAll<HTMLButtonElement>('[role="radio"]')].find((radio) => radio.textContent?.startsWith("Heads the team"));
    await click(present(head, "the head's standing"));
    expect(document.querySelector(".roles__repeatable")).toBeNull();
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith(expect.objectContaining({ kind: "create", label: "Chief", shape: { place: { kind: "implements", pseudonym: "lead" }, grants: [] } }));
  });

  it("says a refusal in the catalog's words and keeps the editor open", async () => {
    await mount();
    rolesIpc.channel.answers = [{ kind: "refused", refusal: { kind: "badId", code: "numberedTail" } }];
    await click(button("+ Add role"));
    type(inputField("Role label"), "Impl 2");
    await click(button("Save"));
    expect(alert()).toContain("numbered");
    expect(inputField("Role label").value).toBe("Impl 2");
  });

  it("lets a catalog that moved re-seed an untouched editor, and leaves typed words alone", async () => {
    await mount();
    await click(row("Lead"));
    expect(inputField("Role label").value).toBe("Lead");
    // The lead's texts change AFTER the editor opened — another surface
    // saving, a file edited by hand. Untouched, the draft follows it: saved,
    // the old seed would overwrite texts the user never saw.
    await tell(withBuiltIn("lead", { label: "Captain", origin: "edited", stored: true }));
    expect(inputField("Role label").value).toBe("Captain");
    // Typed-into, the draft is the user's and stays through the next change.
    type(inputField("Role label"), "Chief");
    await tell(withBuiltIn("lead", { label: "Skipper", origin: "edited", stored: true }));
    expect(inputField("Role label").value).toBe("Chief");
  });

  it("lists a file that briefs nobody under no role, and says its deletion's failure with no editor open", async () => {
    // The error used to render only inside the editor — an orphan is
    // deleted while browsing, and a refusal set into hidden state reads as a
    // button that did nothing.
    await mount({ ...shipped, problems: [{ kind: "unreadable", id: "Broken", fault: { kind: "unparsed", code: "notJson" } }] });
    rolesIpc.channel.answers = [{ kind: "refused", refusal: { kind: "writeFailed", code: { fault: { kind: "failed", detail: "disk said no" } } } }];
    await click(button("Delete"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith({ kind: "remove", id: "Broken" });
    expect(alert()).toContain("disk said no");
  });

  it("keeps an unrelated open draft when an orphan is deleted", async () => {
    await mount({ ...shipped, problems: [{ kind: "unreadable", id: "broken", fault: { kind: "unparsed", code: "notJson" } }] });
    await click(row("Peer"));
    type(inputField("Role label"), "Buddy");
    await click(button("Delete"));
    expect(inputField("Role label").value).toBe("Buddy");
  });

  it("offers a reset for a built-in whose file briefs nobody, and says so on its row", async () => {
    const broken = withBuiltIn("reviewer", { stored: true });
    await mount({ ...broken, problems: [{ kind: "builtInUnreadable", id: "reviewer", fault: { kind: "unparsed", code: "notJson" } }] });
    expect(row("Reviewer").textContent).toContain("unreadable");
    expect(document.querySelector(".roles__orphan")).toBeNull();
    await click(row("Reviewer"));
    expect(button("Reset to default")).toBeDefined();
  });

  it("freezes a custom role's standing and repeatability after creation", async () => {
    // The team rules run on these, and live teams were planned against
    // them — flipped underneath, a led team's member would be refused as
    // "flat" while its briefing still names the lead.
    await mount(withOwn(own("docs", "Docs")));
    await click(row("Docs"));
    expect(button("A peer — flat teams only").disabled).toBe(true);
    expect(
      present(document.querySelector<HTMLInputElement>(".roles__repeatable input"), "element \".roles__repeatable input\"")
        .disabled,
    ).toBe(true);
    expect(button("Delete role")).toBeDefined();
  });

  it("declines every change while the folder could not be read, and says why", async () => {
    await mount({ ...shipped, writable: false, problems: [{ kind: "folderUnreadable", fault: { kind: "failed", detail: "denied" } }] });
    expect(button("+ Add role").disabled).toBe(true);
    expect(document.body.textContent).toContain("could not be read (the system said: denied)");
  });
});
