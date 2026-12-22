import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { frameTeammateMail } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Shape } from "../ipc/generated/roles/Shape";
import { rolesChange, rolesPreview, rolesRebriefed, rolesSubscribe, rosterDoors } from "../ipc/roles";
import { useHost, type Host } from "../testing/host/host";

/**
 * The role catalog on the real app: the page's own role doors against the
 * catalog's machine and its folder under the test's KeepDeck home — what
 * the page is told, what lands on disk, and what a launch keeps.
 */
describe("the role catalog on the app", () => {
  const host = useHost();

  /** Subscribe the page; the catalog it was last told, once it is. */
  async function subscribed(at: Host): Promise<() => RoleCatalog> {
    let last: RoleCatalog | null = null;
    await rolesSubscribe((catalog) => {
      last = catalog;
    });
    await at.until("the page is told the catalog", () => last !== null);
    return () => {
      if (!last) throw new Error("no catalog told");
      return last;
    };
  }

  const roles = (catalog: RoleCatalog) => catalog.roles.map((role) => role.id);

  it("tells the page the shipped catalog once the folder is read, owing no brief at a first launch", async () => {
    const told = await subscribed(host());
    expect(roles(told())).toEqual(["lead", "impl", "reviewer", "tester", "analyst", "peer"]);
    expect(told().writable).toBe(true);
    expect(told().briefOwed).toBe(false);
  });

  it("lands a role made through it in the folder, tells the page, and keeps it across a launch", async () => {
    const at = host();
    const told = await subscribed(at);
    const shape = { place: { kind: "declares", standing: "reports", repeatable: true }, grants: ["manageBoard"] } as const satisfies Shape;
    const asked = await rolesChange({ kind: "create", label: " Docs ", summary: "writes it down", charter: "You DOCUMENT.\n\nYou do not edit code.", shape });
    expect(asked).toEqual({ kind: "done", id: "docs" });
    const file = join(at.home, "roles", "docs.json");
    expect(JSON.parse(readFileSync(file, "utf8"))).toMatchObject({ label: "Docs", charter: ["You DOCUMENT.", "You do not edit code."], grants: ["manageBoard"] });
    await at.until("the page is told the new role", () => roles(told()).includes("docs"));
    expect(told().roles.find((role) => role.id === "docs")?.grants).toEqual(["manageBoard"]);
    expect(told().briefOwed).toBe(true);
    const owed = told().fingerprint;

    await rolesRebriefed(owed);
    await at.until("the brief is said reached", () => !told().briefOwed);
    // The page hears "reached" as the state moves, before the fingerprint's
    // save — run after it — has landed; a quit in between costs one brief at
    // the next launch, which is not what this asks.
    const briefed = join(at.home, "roles", ".briefed");
    await at.until(".briefed holds the brief's fingerprint", () => existsSync(briefed) && readFileSync(briefed, "utf8") === owed);

    await at.relaunch("quit");
    const again = await subscribed(at);
    expect(roles(again())).toContain("docs");
    expect(again().briefOwed).toBe(false);
  });

  it("judges a team's seats through its doors: seated together, each with the ones before it", async () => {
    const at = host();
    const told = await subscribed(at);
    const seat = (address: string) => ({ address, roleId: null });
    const seated = await rosterDoors.admit([], ["lead", "impl", "impl"]);
    expect(seated).toEqual({ catalog: told().fingerprint, verdict: { kind: "seated", seats: [seat("lead"), seat("impl-1"), seat("impl-2")] } });
    // A roster kept under an older spelling reads, and takes its next member.
    const kept = [seat("lead"), seat("impl-1"), seat("impl-01")];
    expect((await rosterDoors.open(kept)).verdict.find((open) => open.role === "impl")?.address).toBe("impl-2");
    // Its board is run by whoever's role grants it.
    expect((await rosterDoors.boardRunners(kept)).verdict).toEqual([seat("lead")]);
    // A role changed by the lead to the one held moves no address; to
    // another, the member takes that role's place.
    expect((await rosterDoors.reassign(seat("lead"), kept.slice(0, 2), seat("impl-01"), "impl")).verdict).toEqual({ kind: "admitted", seat: seat("impl-01") });
    expect((await rosterDoors.reassign(seat("lead"), kept.slice(0, 2), seat("impl-01"), "reviewer")).verdict).toEqual({ kind: "admitted", seat: seat("reviewer-1") });
    // A working role changes none.
    expect((await rosterDoors.reassign(seat("impl-1"), kept.slice(0, 2), seat("impl-01"), "reviewer")).verdict).toEqual({ kind: "power", refusal: { kind: "mayNot", power: "manageRoster" } });
  });

  it("makes a head of one's own at the head's pseudonym, seats it at the head's address, and refuses a pseudonym no built-in has", async () => {
    const at = host();
    const told = await subscribed(at);
    const head = { place: { kind: "implements", pseudonym: "lead" }, grants: [] } as const satisfies Shape;
    expect(await rolesChange({ kind: "create", label: "Chief", summary: "runs it", charter: "You RUN it.", shape: head })).toEqual({ kind: "done", id: "chief" });
    await at.until("the page is told the head", () => roles(told()).includes("chief"));
    expect(told().head).toBe("lead");
    expect(told().roles.find((role) => role.id === "chief")).toMatchObject({ pseudonym: "lead", standing: "leads", repeatable: false });
    expect(JSON.parse(readFileSync(join(at.home, "roles", "chief.json"), "utf8"))).toMatchObject({ implements: "lead" });
    expect(told().openToNew).toContainEqual({ role: "chief", address: "lead" });
    const seated = await rosterDoors.admit([], ["chief", "impl"]);
    expect(seated.verdict).toEqual({ kind: "seated", seats: [{ address: "lead", roleId: "chief" }, { address: "impl-1", roleId: null }] });
    // A role of one's own is no pseudonym to sit at.
    const stray = { place: { kind: "implements", pseudonym: "chief" }, grants: [] } as const satisfies Shape;
    expect(await rolesChange({ kind: "create", label: "Boss", summary: "s", charter: "c", shape: stray })).toEqual({
      kind: "refused",
      refusal: { kind: "unknownPseudonym" },
    });
    expect(existsSync(join(at.home, "roles", "boss.json"))).toBe(false);
  });

  it("refuses a change it would not make, and writes nothing", async () => {
    const at = host();
    await subscribed(at);
    const asked = await rolesChange({ kind: "create", label: "Lead", summary: "s", charter: "c", shape: { place: { kind: "declares", standing: "peer", repeatable: false }, grants: [] } });
    expect(asked).toEqual({ kind: "refused", refusal: { kind: "taken" } });
    expect(existsSync(join(at.home, "roles", "lead.json"))).toBe(false);
  });

  it("removes a file named with a capital as its name is spelled, so it is gone from the catalog", async () => {
    // A hand-named file the grammar refuses briefs nobody; the one thing
    // left to do with it is delete it, and the page passes its name as the
    // folder spells it.
    const at = host();
    await at.relaunch("quit", () => {
      mkdirSync(join(at.home, "roles"), { recursive: true });
      writeFileSync(join(at.home, "roles", "Docs.json"), JSON.stringify({ label: "Docs", summary: "s", charter: ["c"] }));
    });
    const told = await subscribed(at);
    expect(told().problems).toContainEqual({ kind: "unreadable", id: "Docs", fault: { kind: "badId", code: "notAnAddress" } });
    expect(await rolesChange({ kind: "remove", id: "Docs" })).toEqual({ kind: "done", id: "Docs" });
    expect(existsSync(join(at.home, "roles", "Docs.json"))).toBe(false);
    await at.until("the page is told the file is gone", () => told().problems.length === 0);
  });

  it("previews a new role against the folder as it stands, makes it at a built-in's pseudonym with its powers, and changes them", async () => {
    const at = host();
    // A file that briefs nobody holds its id all the same.
    await at.relaunch("quit", () => {
      mkdirSync(join(at.home, "roles"), { recursive: true });
      writeFileSync(join(at.home, "roles", "blob.json"), "not json");
    });
    const told = await subscribed(at);
    expect(told().implementable.map((pseudonym) => pseudonym.name)).toEqual(["lead", "impl", "reviewer", "tester", "analyst", "peer"]);
    const reviewer = { kind: "implements", pseudonym: "reviewer" } as const;
    expect((await rolesPreview("Blob", reviewer)).verdict).toEqual({ kind: "refused", refusal: { kind: "taken" } });
    const preview = await rolesPreview(" Deep Reviewer ", reviewer);
    expect(preview.verdict).toEqual({ kind: "named", id: "deep-reviewer", pseudonym: { name: "reviewer", standing: "reports", repeatable: true } });
    // A pseudonym of its own crosses the door as well.
    const own = { kind: "declares", standing: "peer", repeatable: false } as const;
    expect((await rolesPreview("Zeta", own)).verdict).toEqual({ kind: "named", id: "zeta", pseudonym: { name: "zeta", standing: "peer", repeatable: false } });
    // No role is made under the name KeepDeck signs its own mail with, or
    // its holders would write as KeepDeck — the name as the frame prints it.
    const framed = frameTeammateMail([{ id: "mail-1", kind: "note", body: "", from: null }]);
    const signed = / · from ([^\]]+)\]/.exec(framed)?.[1] ?? "";
    expect(signed).not.toBe("");
    expect((await rolesPreview(signed, own)).verdict).toEqual({ kind: "refused", refusal: { kind: "badId", code: "reserved" } });

    const made = await rolesChange({ kind: "create", label: " Deep Reviewer ", summary: "reads deeply", charter: "You READ.", shape: { place: reviewer, grants: ["manageBoard"] } });
    expect(made).toEqual({ kind: "done", id: "deep-reviewer" });
    await at.until("the page is told the new role", () => roles(told()).includes("deep-reviewer"));
    expect(told().roles.find((role) => role.id === "deep-reviewer")).toMatchObject({ pseudonym: "reviewer", grants: ["manageBoard"] });
    // Judged against the catalog the page is told — one holding a role of
    // the user's own now, so no other catalog's name would do.
    const again = await rolesPreview("Deep Reviewer", reviewer);
    expect(again.verdict).toEqual({ kind: "refused", refusal: { kind: "taken" } });
    expect(again.catalog).toBe(told().fingerprint);
    expect(again.catalog).not.toBe(shipped.fingerprint);

    // Its powers change on an edit, its place stays; a built-in's do not.
    const edit = { kind: "edit", id: "deep-reviewer", label: "Deep Reviewer", summary: "reads deeply", charter: "You READ." } as const;
    expect(await rolesChange({ ...edit, grants: ["manageBoard", "assignWork"] })).toEqual({ kind: "done", id: "deep-reviewer" });
    await at.until("the page is told its powers", () => told().roles.find((role) => role.id === "deep-reviewer")?.grants.includes("assignWork") === true);
    expect(JSON.parse(readFileSync(join(at.home, "roles", "deep-reviewer.json"), "utf8"))).toMatchObject({ implements: "reviewer", grants: ["assignWork", "manageBoard"] });
    expect(await rolesChange({ kind: "edit", id: "reviewer", label: "Reviewer", summary: "s", charter: "c", grants: [] })).toEqual({ kind: "refused", refusal: { kind: "builtInShape" } });
    expect(existsSync(join(at.home, "roles", "reviewer.json"))).toBe(false);
  });

  it("reads a file written by hand under a label outside the grammar, and refuses that label on a save, writing nothing", async () => {
    // The grammar is a write's: a file kept from before it, or written by
    // hand, still briefs as it says.
    const at = host();
    const written = JSON.stringify({ label: "Доки", summary: "пишет", charter: ["Ты ПИШЕШЬ."], grants: ["manageBoard"] });
    await at.relaunch("quit", () => {
      mkdirSync(join(at.home, "roles"), { recursive: true });
      writeFileSync(join(at.home, "roles", "docs.json"), written);
    });
    const told = await subscribed(at);
    expect(told().problems).toEqual([]);
    expect(told().roles.find((role) => role.id === "docs")).toMatchObject({ label: "Доки", grants: ["manageBoard"], pseudonym: "docs" });
    const refused = { kind: "refused", refusal: { kind: "badLabel" } };
    expect(await rolesChange({ kind: "edit", id: "docs", label: "Доки", summary: "пишет", charter: "Ты ПИШЕШЬ.", grants: null })).toEqual(refused);
    const shape = { place: { kind: "declares", standing: "reports", repeatable: true }, grants: [] } as const satisfies Shape;
    expect(await rolesChange({ kind: "create", label: "Ревьюер", summary: "читает", charter: "Ты ЧИТАЕШЬ.", shape })).toEqual(refused);
    expect(readFileSync(join(at.home, "roles", "docs.json"), "utf8")).toBe(written);
    expect(readdirSync(join(at.home, "roles")).filter((name) => name.endsWith(".json"))).toEqual(["docs.json"]);
    // In the grammar, the label saves, and the id stays.
    expect(await rolesChange({ kind: "edit", id: "docs", label: "Docs", summary: "writes", charter: "You WRITE.", grants: null })).toEqual({ kind: "done", id: "docs" });
    expect(JSON.parse(readFileSync(join(at.home, "roles", "docs.json"), "utf8"))).toMatchObject({ label: "Docs", grants: ["manageBoard"] });
  });
});
