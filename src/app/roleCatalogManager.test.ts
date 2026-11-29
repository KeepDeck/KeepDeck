import { afterEach, describe, expect, it, vi } from "vitest";
import { configureRoleCatalog, headAddress, roleById, teamRoles } from "../domain/mail";
import type { Asked } from "../ipc/generated/roles/Asked";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { createRoleCatalogManager, type RoleCatalogPorts } from "./roleCatalogManager";

const logged = vi.hoisted(() => ({ warn: vi.fn() }));
vi.mock("../ipc/log", () => ({ log: { warn: logged.warn, info: vi.fn(), error: vi.fn() } }));

/** Ports over a catalog channel the test tells, answering changes as told. */
function ports(answer: Asked = { kind: "done" }) {
  let tell: (catalog: RoleCatalog) => void = () => {};
  const fake = {
    subscribe: vi.fn(async (onCatalog: (catalog: RoleCatalog) => void) => {
      tell = onCatalog;
    }),
    change: vi.fn(async () => answer),
    rebriefed: vi.fn(async () => {}),
    forgetOldBaseline: vi.fn(),
  } satisfies RoleCatalogPorts;
  return { fake, tell: (catalog: RoleCatalog) => tell(catalog) };
}

const withDocs: RoleCatalog = {
  ...shipped,
  roles: [...shipped.roles, { id: "docs", pseudonym: "docs", label: "Docs", summary: "writes", charter: ["You WRITE."], repeatable: true, standing: "reports", grants: [], origin: "own", stored: true }],
};

afterEach(() => configureRoleCatalog(shipped.roles, shipped.head));

describe("createRoleCatalogManager", () => {
  it("is ready only once the first catalog is in", async () => {
    const { fake, tell } = ports();
    const manager = createRoleCatalogManager(fake);
    let ready = false;
    const init = manager.init().then(() => {
      ready = true;
    });
    await Promise.resolve();
    await Promise.resolve();
    expect(ready).toBe(false);
    expect(manager.get()).toBeNull();
    tell(shipped);
    await init;
    expect(manager.get()).toEqual(shipped);
  });

  it("installs each catalog where the domain reads roles, and says it moved", async () => {
    const { fake, tell } = ports();
    const manager = createRoleCatalogManager(fake);
    const moved = vi.fn();
    manager.subscribe(moved);
    const init = manager.init();
    tell(shipped);
    await init;
    tell(withDocs);
    expect(roleById("docs")?.label).toBe("Docs");
    expect(teamRoles()).toBe(withDocs.roles);
    expect(manager.get()).toBe(withDocs);
    expect(moved).toHaveBeenCalledTimes(2);
    // The head's address it came with, as Rust says it — never spelled here.
    tell({ ...withDocs, head: "top" });
    expect(headAddress()).toBe("top");
  });

  it("subscribes once, and clears the page's old baseline once", async () => {
    const { fake, tell } = ports();
    const manager = createRoleCatalogManager(fake);
    const first = manager.init();
    tell(shipped);
    await first;
    await manager.init();
    expect(fake.subscribe).toHaveBeenCalledTimes(1);
    expect(fake.forgetOldBaseline).toHaveBeenCalledTimes(1);
  });

  it("hands a change and its answer through as they are", async () => {
    const refused: Asked = { kind: "refused", refusal: { kind: "taken" } };
    const { fake } = ports(refused);
    const manager = createRoleCatalogManager(fake);
    const change = { kind: "remove", id: "Docs" } as const;
    expect(await manager.change(change)).toEqual(refused);
    expect(fake.change).toHaveBeenCalledWith(change);
  });

  it("tells the catalog a brief reached someone, and says in the log when the word did not land", async () => {
    const { fake } = ports();
    fake.rebriefed.mockRejectedValueOnce(new Error("gone"));
    const manager = createRoleCatalogManager(fake);
    manager.rebriefed("abc");
    await vi.waitFor(() => expect(logged.warn).toHaveBeenCalledWith("web:roles", expect.stringContaining("gone")));
    expect(fake.rebriefed).toHaveBeenCalledWith("abc");
  });
});
