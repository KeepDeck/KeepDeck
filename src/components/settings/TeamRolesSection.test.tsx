// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Asked } from "../../ipc/generated/roles/Asked";
import type { Capability } from "../../ipc/generated/roles/Capability";
import type { ChangeForm } from "../../ipc/generated/roles/ChangeForm";
import type { CommandAsked } from "../../ipc/generated/roles/CommandAsked";
import type { DraftInstructions } from "../../ipc/generated/roles/DraftInstructions";
import type { Place } from "../../ipc/generated/roles/Place";
import type { Preview } from "../../ipc/generated/roles/Preview";
import type { Role } from "../../ipc/generated/roles/Role";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";

// The section talks to the real catalog manager over a channel the test
// tells: the catalog is Rust's, so here it is told as Rust tells it, and a
// change is answered as Rust answers — what the form sends and what it says
// is the section's; whether a change is right is the catalog's, tested there.
const rolesIpc = vi.hoisted(() => {
  const channel = {
    tell: (_catalog: RoleCatalog) => {},
    answers: [] as Asked[],
    // What the catalog says a new role would be: a test tells it, and it is
    // a refusal until one does.
    preview: (_label: string, _place: Place): Preview => ({ kind: "refused", refusal: { kind: "badTexts", code: "noLabel" } }),
  };
  return {
    channel,
    rolesSubscribe: vi.fn(async (onCatalog: (catalog: RoleCatalog) => void) => {
      channel.tell = onCatalog;
    }),
    rolesChange: vi.fn(async (_change: ChangeForm): Promise<Asked> => channel.answers.shift() ?? { kind: "done", id: "docs" }),
    rolesPreview: vi.fn(async (label: string, place: Place) => ({ catalog: "", verdict: channel.preview(label, place) })),
    // Which sections a draft is told is Rust's: here every draft has its
    // charter and the board, which is enough to see it shown.
    rolesInstructions: vi.fn(async (core: string, details: string, _grants: readonly Capability[]): Promise<DraftInstructions> => ({
      sections: [{ kind: "charter" }, { kind: "board" }],
      charter: [core, details],
      coreLines: 1,
    })),
    // The catalog's owner reaches it; Settings never asks a command's create.
    rolesCreate: vi.fn(async (): Promise<CommandAsked> => ({ kind: "asked", asked: { kind: "notSent" } })),
  };
});
vi.mock("../../ipc/roles", () => rolesIpc);

import { initRoleCatalog } from "../../app/testing";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import { NEW_ROLE_LABEL_HINT } from "../../presentation/roleCatalogWords";
import { BUILT_IN_GRANTS_HINT, GRANTS_HINT, grantsView } from "../../presentation/roleGrantsView";
import { roleForms } from "../../presentation/roleInstructions";
import { PLACE_FIXED_HINT, STANDING_WORDS } from "../../presentation/rolePlaceView";
import { FRESH_DRAFT, ROLE_FORM_WORDS, roleEditorView } from "../../presentation/teamRolesView";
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
  coreLines: 0,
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
  rolesIpc.rolesPreview.mockClear();
  rolesIpc.rolesCreate.mockClear();
  rolesIpc.channel.answers = [];
  rolesIpc.channel.preview = () => ({ kind: "refused", refusal: { kind: "badTexts", code: "noLabel" } });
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

/** Pick where a new role's holders sit, by the words of its option. */
async function pickPlace(startsWith: string) {
  await click(present(document.querySelector<HTMLButtonElement>(".roles__editor .dropdown__button"), "the place picker"));
  const option = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((candidate) => candidate.textContent?.startsWith(startsWith));
  await click(present(option, `the place "${startsWith}"`));
}

describe("TeamRolesSection", () => {
  it("lists the built-ins, and a role of the user's own as yours, each at the addresses its holders answer to", async () => {
    await mount(withOwn(own("docs", "Docs"), { ...own("deep-reviewer", "Deep"), pseudonym: "reviewer" }));
    expect(row("Lead").textContent).not.toContain("edited");
    expect(row("Lead").textContent).toContain(`lead${STANDING_WORDS.leads}`);
    expect(row("Peer")).toBeDefined();
    expect(row("Docs").textContent).toContain("yours");
    // Where its holders sit, and which file it is where that does not say.
    expect(row("Deep").textContent).toContain("reviewer-1, reviewer-2, …deep-reviewer");
  });

  it("says a new label moves no address while a role made is edited", async () => {
    await mount();
    await click(row("Lead"));
    expect(document.querySelector(".roles__address-stays")?.textContent).toBe(roleEditorView(present(shipped.roles.find((candidate) => candidate.id === "lead"), "the lead")).addressStays);
    await click(button("Close"));
    await click(button("+ Add role"));
    expect(document.querySelector(".roles__address-stays")).toBeNull();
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
    expect(inputField("Role label").getAttribute("placeholder")).toBe(ROLE_FORM_WORDS.labelExample);
    expect(document.querySelector(".roles__editor")?.textContent).toContain(NEW_ROLE_LABEL_HINT);
    type(inputField("Role label"), " Deep Reviewer ");
    type(inputField("Role summary"), "writes it down");
    type(field("Role charter core"), "You DOCUMENT.");
    type(field("Role charter details"), "Ask first.\nYou do not edit code.");
    expect(document.querySelector(".roles__repeatable")?.textContent).toBe(roleEditorView(null).several);
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith({
      kind: "create",
      label: " Deep Reviewer ",
      summary: "writes it down",
      core: "You DOCUMENT.",
      details: "Ask first.\nYou do not edit code.",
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
    type(field("Role charter details"), "You RUN it.");
    await pickPlace("Heads the team");
    expect(document.querySelector(".roles__repeatable")).toBeNull();
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith(expect.objectContaining({ kind: "create", label: "Chief", shape: { place: { kind: "implements", pseudonym: "lead" }, grants: [] } }));
  });

  it("makes a role at a built-in's pseudonym, numbered as that one is", async () => {
    await mount();
    await click(button("+ Add role"));
    type(inputField("Role label"), "Deep Reviewer");
    type(inputField("Role summary"), "reads deeply");
    type(field("Role charter details"), "You READ.");
    await pickPlace("As a Reviewer");
    expect(document.querySelector(".roles__repeatable")).toBeNull();
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith(expect.objectContaining({ kind: "create", shape: { place: { kind: "implements", pseudonym: "reviewer" }, grants: [] } }));
  });

  it("shows where teammates would write while a label makes a role, asking the catalog, and nothing while it does not", async () => {
    rolesIpc.channel.preview = (label, place) =>
      label.trim() === "Deep Reviewer" && place.kind === "implements"
        ? { kind: "named", id: "deep-reviewer", pseudonym: { name: place.pseudonym, standing: "reports", repeatable: true } }
        : { kind: "refused", refusal: { kind: "badLabel" } };
    await mount();
    await click(button("+ Add role"));
    const line = () => document.querySelector(".roles__preview")?.textContent ?? null;
    expect(line()).toBeNull();
    type(inputField("Role label"), "Доки");
    await act(async () => {});
    // Typing is free: a label that makes no role says nothing until saved.
    expect(line()).toBeNull();
    expect(document.querySelector('[role="alert"]')).toBeNull();
    type(inputField("Role label"), "Deep Reviewer");
    await pickPlace("As a Reviewer");
    await act(async () => {});
    expect(line()).toBe("Teammates will write to it at reviewer-1, reviewer-2, …");
    expect(rolesIpc.rolesPreview).toHaveBeenLastCalledWith("Deep Reviewer", { kind: "implements", pseudonym: "reviewer" });
  });

  it("makes a new role granting nothing until a power is ticked, and grants what is ticked", async () => {
    await mount();
    await click(button("+ Add role"));
    const box = (label: string) =>
      present([...document.querySelectorAll<HTMLLabelElement>(".roles__grant")].find((candidate) => candidate.textContent === label)?.querySelector("input"), `the box "${label}"`);
    expect([...document.querySelectorAll<HTMLInputElement>(".roles__grant input")].some((input) => input.checked)).toBe(false);
    expect(document.body.textContent).toContain(GRANTS_HINT);
    type(inputField("Role label"), "Chief");
    type(inputField("Role summary"), "runs it");
    type(field("Role charter details"), "You RUN it.");
    await pickPlace("Heads the team");
    await click(box("Hands out work as mail tasks"));
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenCalledWith(expect.objectContaining({ kind: "create", shape: { place: { kind: "implements", pseudonym: "lead" }, grants: ["assignWork"] } }));
  });

  /** The powers ticked in the open editor, by their words, in box order. */
  const ticked = () => [...document.querySelectorAll<HTMLLabelElement>(".roles__grant")].filter((label) => label.querySelector("input")?.checked).map((label) => label.textContent);
  const grantBox = (label: string) =>
    present([...document.querySelectorAll<HTMLLabelElement>(".roles__grant")].find((candidate) => candidate.textContent === label)?.querySelector("input"), `the box "${label}"`);

  it("changes a role of one's own powers on an edit, the rest kept, and shows a built-in's without letting them change", async () => {
    const pm: Role = { ...own("pm", "PM"), grants: ["manageBoard"] };
    await mount(withOwn(pm));
    await click(row("PM"));
    expect(ticked()).toEqual(["Manages the team's tasks"]);
    // A tick keeps what the role already grants.
    await click(grantBox("Hands out work as mail tasks"));
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenLastCalledWith(expect.objectContaining({ kind: "edit", id: "pm", grants: ["assignWork", "manageBoard"] }));

    await click(row("PM"));
    await click(grantBox("Manages the team's tasks"));
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenLastCalledWith(expect.objectContaining({ kind: "edit", id: "pm", grants: [] }));

    await click(row("Lead"));
    const boxes = [...document.querySelectorAll<HTMLInputElement>(".roles__grant input")];
    expect(boxes.every((input) => input.disabled)).toBe(true);
    const leadGrants = present(shipped.roles.find((candidate) => candidate.id === "lead"), "the lead").grants;
    expect(ticked()).toEqual(grantsView(FRESH_DRAFT, null).rows.filter((candidate) => leadGrants.includes(candidate.power)).map((candidate) => candidate.label));
    expect(document.body.textContent).toContain(BUILT_IN_GRANTS_HINT);
  });

  it("shows both forms of what is typed, with the powers ticked, before the role has a label", async () => {
    await mount();
    await click(button("+ Add role"));
    type(field("Role charter core"), "You RUN it.");
    type(field("Role charter details"), "Ask first.");
    await click(grantBox("Manages the team's tasks"));
    expect(rolesIpc.rolesInstructions).toHaveBeenLastCalledWith("You RUN it.", "Ask first.", ["manageBoard"]);
    const forms = () => [...document.querySelectorAll(".roles__told-text")].map((form) => form.textContent);
    const { full, reminder } = roleForms([{ kind: "charter" }, { kind: "board" }], { charter: ["You RUN it.", "Ask first."], coreLines: 1 });
    expect(forms()).toEqual([full, reminder]);
    // A built-in's powers are no choice of the draft's, and are told all
    // the same.
    await click(button("Close"));
    await click(row("Peer"));
    const peer = present(shipped.roles.find((candidate) => candidate.id === "peer"), "the peer");
    expect(rolesIpc.rolesInstructions).toHaveBeenLastCalledWith(peer.charter[0], peer.charter.slice(1).join("\n"), peer.grants);
  });

  it("lets a catalog that moved re-seed an untouched editor's powers, as its texts", async () => {
    const pm: Role = { ...own("pm", "PM"), grants: ["manageBoard"] };
    await mount(withOwn(pm));
    await click(row("PM"));
    // Granted one more underneath — another surface, a file edited by hand.
    await tell(withOwn({ ...pm, grants: ["assignWork", "manageBoard"] }));
    expect(ticked()).toEqual(["Hands out work as mail tasks", "Manages the team's tasks"]);
    await click(button("Save"));
    expect(rolesIpc.rolesChange).toHaveBeenLastCalledWith(expect.objectContaining({ kind: "edit", id: "pm", grants: ["assignWork", "manageBoard"] }));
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

  it("freezes a custom role's place after creation, showing the one it has", async () => {
    // The team rules run on it, and live teams were planned against it —
    // moved underneath, a member's address would change while its tasks and
    // mail keep the old one.
    await mount(withOwn(own("docs", "Docs")));
    await click(row("Docs"));
    const picker = present(document.querySelector<HTMLButtonElement>(".roles__editor .dropdown__button"), "the place picker");
    expect(picker.disabled).toBe(true);
    expect(picker.textContent).toContain(`At an address of its own — ${STANDING_WORDS.reports}`);
    expect(
      present(document.querySelector<HTMLInputElement>(".roles__repeatable input"), "element \".roles__repeatable input\"")
        .disabled,
    ).toBe(true);
    expect(document.body.textContent).toContain(PLACE_FIXED_HINT);
    expect(button("Delete role")).toBeDefined();
    // Nothing is asked of the catalog for a role already made.
    expect(rolesIpc.rolesPreview).not.toHaveBeenCalled();
  });

  it("declines every change while the folder could not be read, and says why", async () => {
    await mount({ ...shipped, writable: false, problems: [{ kind: "folderUnreadable", fault: { kind: "failed", detail: "denied" } }] });
    expect(button("+ Add role").disabled).toBe(true);
    expect(document.body.textContent).toContain("could not be read (the system said: denied)");
  });
});
