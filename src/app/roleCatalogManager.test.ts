import { afterEach, describe, expect, it, vi } from "vitest";
import { configureRoleCatalog, headAddress, roleById, teamRoles } from "../domain/mail";
import type { Asked } from "../ipc/generated/roles/Asked";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { CommandAsked } from "../ipc/generated/roles/CommandAsked";
import type { CommandForm } from "../ipc/generated/roles/CommandForm";
import { TOLD_PATIENCE_MS } from "../ipc/generated/roles/patience";
import type { Preview } from "../ipc/generated/roles/Preview";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Asker } from "../ipc/generated/shell/Asker";
import { createRoleCatalogManager, type RoleCatalogPorts } from "./roleCatalogManager";

/** Ports over a catalog channel the test tells, answering changes as told. */
function ports(answer: Asked = { kind: "done", id: "docs" }, made: CommandAsked = { kind: "asked", asked: answer }) {
  let tell: (catalog: RoleCatalog) => void = () => {};
  const fake = {
    subscribe: vi.fn(async (onCatalog: (catalog: RoleCatalog) => void) => {
      tell = onCatalog;
    }),
    change: vi.fn(async () => answer),
    create: vi.fn(async () => made),
    preview: vi.fn(async (): Promise<{ verdict: Preview }> => ({ verdict: { kind: "named", id: "docs", pseudonym: { name: "docs", standing: "reports", repeatable: true } } })),
    forgetOldBaseline: vi.fn(),
  } satisfies RoleCatalogPorts;
  return { fake, tell: (catalog: RoleCatalog) => tell(catalog) };
}

const withDocs: RoleCatalog = {
  ...shipped,
  roles: [...shipped.roles, { id: "docs", pseudonym: "docs", label: "Docs", summary: "writes", charter: ["You WRITE."], coreLines: 0, repeatable: true, standing: "reports", grants: [], origin: "own", stored: true }],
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

  it("hands a preview's ask to the catalog and its verdict back, judging nothing", async () => {
    const { fake } = ports();
    const manager = createRoleCatalogManager(fake);
    const place = { kind: "declares", standing: "reports", repeatable: true } as const;
    expect(await manager.preview("Docs", place)).toEqual({ kind: "named", id: "docs", pseudonym: { name: "docs", standing: "reports", repeatable: true } });
    expect(fake.preview).toHaveBeenCalledWith("Docs", place);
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

  describe("a role made from a command", () => {
    const lead: Asker = { kind: "agent", seat: { address: "lead", roleId: null }, teamId: "team-1" };
    const held = [{ address: "impl-1", roleId: null }];
    const form: CommandForm = { label: "Docs", summary: "writes", core: null, charter: "You WRITE.", implements: null, standing: null, repeatable: null, grants: null };

    /** A manager holding the shipped catalog, its create answered `made`. */
    async function holdingShipped(made?: CommandAsked) {
      const at = ports(undefined, made);
      const manager = createRoleCatalogManager(at.fake);
      const init = manager.init();
      at.tell(shipped);
      await init;
      return { manager, ...at };
    }

    /** Whether `answer` settled by now. */
    function settled(answer: Promise<CommandAsked>): () => boolean {
      let done = false;
      void answer.then(() => {
        done = true;
      });
      return () => done;
    }

    afterEach(() => vi.useRealTimers());

    it("waits for the recreated role even while the old role with the same id is still visible", async () => {
      vi.useFakeTimers();
      const { manager, tell } = await holdingShipped({ kind: "asked", asked: { kind: "done", id: "docs" }, revision: 3 });
      tell({ ...withDocs, revision: 1 });
      const answered = settled(manager.create(lead, held, { ...form, summary: "reviews" }));
      await vi.advanceTimersByTimeAsync(0);
      expect(answered()).toBe(false);
      tell({ ...shipped, revision: 2 });
      await vi.advanceTimersByTimeAsync(0);
      expect(answered()).toBe(false);
      // The publisher can coalesce the create with a later change.
      tell({ ...withDocs, revision: 4, roles: withDocs.roles.map((role) => role.id === "docs" ? { ...role, summary: "reviews" } : role) });
      await vi.advanceTimersByTimeAsync(0);
      expect(answered()).toBe(true);
      expect(roleById("docs")?.summary).toBe("reviews");
      expect(vi.getTimerCount()).toBe(0);
    });

    it("waits for a collision refresh before returning the refusal", async () => {
      vi.useFakeTimers();
      const { manager, tell } = await holdingShipped({ kind: "asked", asked: { kind: "refused", refusal: { kind: "taken" } }, revision: 1 });
      const answered = settled(manager.create(lead, held, form));
      await vi.advanceTimersByTimeAsync(0);
      expect(answered()).toBe(false);
      tell({ ...withDocs, revision: 1 });
      await vi.advanceTimersByTimeAsync(0);
      expect(answered()).toBe(true);
    });

    it("is answered once the catalog this page holds has the role made, so a reader asked next finds it", async () => {
      vi.useFakeTimers();
      const { manager, fake, tell } = await holdingShipped();
      const answer = manager.create(lead, held, form);
      const answered = settled(answer);
      expect(fake.create).toHaveBeenCalledWith(lead, held, form);
      // A catalog told for something else — older than the write, still in
      // the channel — is not the one that holds the role.
      await vi.advanceTimersByTimeAsync(0);
      tell({ ...shipped });
      await vi.advanceTimersByTimeAsync(0);
      expect(answered()).toBe(false);
      // Just inside its patience, the catalog still comes first.
      await vi.advanceTimersByTimeAsync(TOLD_PATIENCE_MS - 1);
      expect(answered()).toBe(false);
      tell(withDocs);
      expect(await answer).toEqual({ kind: "asked", asked: { kind: "done", id: "docs" } });
      expect(vi.getTimerCount()).toBe(0);
    });

    it("is answered at once when the catalog held has it already: it travels apart from the answer", async () => {
      vi.useFakeTimers();
      const { manager, tell } = await holdingShipped();
      tell(withDocs);
      const answered = settled(manager.create(lead, held, form));
      await vi.advanceTimersByTimeAsync(0);
      expect(answered()).toBe(true);
    });

    it("is answered done all the same once the page is told the catalog stopped, or its patience passed", async () => {
      vi.useFakeTimers();
      const stopping = await holdingShipped();
      const stopped = settled(stopping.manager.create(lead, held, form));
      await vi.advanceTimersByTimeAsync(0);
      expect(stopped()).toBe(false);
      stopping.tell({ ...shipped, writable: false, problems: [{ kind: "catalogStopped" }] });
      await vi.advanceTimersByTimeAsync(0);
      expect(stopped()).toBe(true);

      const waiting = await holdingShipped();
      const answer = waiting.manager.create(lead, held, form);
      await vi.advanceTimersByTimeAsync(TOLD_PATIENCE_MS);
      expect(await answer).toEqual({ kind: "asked", asked: { kind: "done", id: "docs" } });
    });

    it("waits for nothing when nothing was made", async () => {
      vi.useFakeTimers();
      const refused: CommandAsked = { kind: "asked", asked: { kind: "refused", refusal: { kind: "taken" } } };
      const badForm: CommandAsked = { kind: "badForm", fault: { kind: "bothPlaces" } };
      for (const made of [refused, badForm]) {
        const { manager } = await holdingShipped(made);
        const answered = settled(manager.create(lead, held, form));
        await vi.advanceTimersByTimeAsync(0);
        expect(answered()).toBe(true);
      }
    });
  });
});
