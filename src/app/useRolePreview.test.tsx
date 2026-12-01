// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Place } from "../ipc/generated/roles/Place";
import type { Preview } from "../ipc/generated/roles/Preview";

/** The catalog's preview door, as the hook asks it: each ask held until the
 * test answers it. */
const asked = vi.hoisted(() => ({ calls: [] as { label: string; place: Place; give: (preview: Preview) => void }[] }));
vi.mock("./roleCatalogManager", () => ({
  previewRole: (label: string, place: Place) =>
    new Promise<Preview>((resolve) => {
      asked.calls.push({ label, place, give: resolve });
    }),
  changeRole: vi.fn(),
  getRoleCatalog: () => null,
  subscribeRoleCatalog: () => () => {},
}));

import { useRolePreview } from "./useRoleCatalog";

const OWN: Place = { kind: "declares", standing: "reports", repeatable: true };
const named = (id: string): Preview => ({ kind: "named", id, pseudonym: { name: id, standing: "reports", repeatable: true } });

describe("useRolePreview", () => {
  let root: Root;
  let shown: Preview | null = null;

  function Probe({ ask }: { ask: { label: string; place: Place } | null }) {
    shown = useRolePreview(ask);
    return null;
  }
  const render = (ask: { label: string; place: Place } | null) => act(async () => root.render(createElement(Probe, { ask })));

  beforeEach(() => {
    asked.calls = [];
    shown = null;
    document.body.innerHTML = "<div id='host'></div>";
    const host = document.getElementById("host");
    if (!host) throw new Error("no host");
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
  });

  it("asks on every change, and never shows an answer to an ask since changed", async () => {
    await render({ label: "Doc", place: OWN });
    await render({ label: "Docs", place: OWN });
    expect(asked.calls.map((call) => call.label)).toEqual(["Doc", "Docs"]);
    // The first ask is answered last: it is no answer to what is typed now.
    await act(async () => asked.calls[1].give(named("docs")));
    await act(async () => asked.calls[0].give(named("doc")));
    expect(shown).toEqual(named("docs"));
    // Until the newest ask is answered, there is none.
    await render({ label: "Docs Tools", place: OWN });
    expect(shown).toBeNull();
  });

  it("asks again when the place changes under one label, and shows nothing of the old place meanwhile", async () => {
    const reviewer: Place = { kind: "implements", pseudonym: "reviewer" };
    await render({ label: "Deep", place: OWN });
    await act(async () => asked.calls[0].give(named("deep")));
    expect(shown).toEqual(named("deep"));
    await render({ label: "Deep", place: reviewer });
    expect(shown).toBeNull();
    expect(asked.calls.map((call) => call.place)).toEqual([OWN, reviewer]);
    const atReviewer: Preview = { kind: "named", id: "deep", pseudonym: { name: "reviewer", standing: "reports", repeatable: true } };
    await act(async () => asked.calls[1].give(atReviewer));
    expect(shown).toEqual(atReviewer);
  });

  it("asks nothing again for the same label and place, and nothing while no role is made", async () => {
    await render({ label: "Docs", place: OWN });
    await render({ label: "Docs", place: { ...OWN } });
    expect(asked.calls).toHaveLength(1);
    await render(null);
    expect(asked.calls).toHaveLength(1);
    expect(shown).toBeNull();
  });
});
