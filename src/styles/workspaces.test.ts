// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { RepoCheckout, Workspace } from "../domain/deck";
import type { Claim, IntentOutcome } from "../domain/lifecycle";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { WorktreesSection } from "../components/workspaces/WorktreesSection";
import { appCss } from "./testSupport";
import { present } from "@keepdeck/plugin-api/testing";

const WEB: Workspace = {
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "Web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  panes: [],
  teams: [{ id: "t1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }],
};
const ROWS: RepoCheckout[] = [
  { path: "/wt/api", branch: "kd/api", head: "b2", detached: false, locked: false, prunable: false, changed: 128 },
  { path: "/wt/old", branch: null, head: "c3d4e5f6", detached: true, locked: false, prunable: false, changed: 0 },
];

let root: Root;
let sheet: HTMLStyleElement;

beforeEach(() => {
  sheet = document.createElement("style");
  sheet.textContent = appCss;
  document.head.append(sheet);
  document.body.innerHTML = "";
  root = createRoot(document.body.appendChild(document.createElement("div")));
});

afterEach(() => {
  act(() => root.unmount());
  sheet.remove();
});

/** The shipped section on the shipped stylesheet. happy-dom lays nothing
 *  out, so what is read is the rule the layout follows — the one WebKit was
 *  seen to draw right — not pixels. */
async function table() {
  await act(async () =>
    root.render(
      createElement(WorktreesSection, {
        workspace: WEB,
        workspaces: [WEB],
        listWorktrees: async () => ROWS,
        claimsOn: async (path: string): Promise<Claim[]> => (path === "/wt/api" ? [{ kind: "team", team: "t1" }] : []),
        onRemove: async (): Promise<IntentOutcome> => ({ kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } }),
        onNewTeam: () => {},
        onOpenTeam: () => {},
      }),
    ),
  );
  return present(document.querySelector<HTMLTableElement>("table.worktrees"), "the worktrees table");
}

describe("the Worktrees table", () => {
  it("gives the state and the act the width of their chip and button — a column guessed for them cut “4 uncommitted” mid-word", async () => {
    const worktrees = await table();
    // Laid out by its content: a fixed table hands columns their widths
    // without looking at what is in them.
    expect(getComputedStyle(worktrees).tableLayout).not.toBe("fixed");
    const heads = [...worktrees.querySelectorAll("th")];
    // As narrow as their cells let them be.
    expect(heads.slice(3).map((th) => getComputedStyle(th).width)).toEqual(["1%", "1%"]);
    const [folder, branch, holder, state, act] = [...present(worktrees.querySelector("tbody tr"), "a row").children];
    expect(state.textContent).toBe("128 uncommitted");
    expect(act.textContent).toBe("Open team");
    // Their cells widen their columns to what they hold; the rest claim
    // none, and are cut.
    expect([state, act].map((cell) => getComputedStyle(cell).maxWidth)).toEqual(["none", "none"]);
    expect([folder, branch, holder].map((cell) => Number.parseFloat(getComputedStyle(cell).maxWidth))).toEqual([0, 0, 0]);
    // A column's name is the least it narrows to.
    expect(heads.map((th) => getComputedStyle(th).whiteSpace)).toEqual(Array(5).fill("nowrap"));
  });

  it("ends a long branch in an ellipsis — the bare text of a flex row was cut mid-letter, kd/KeepDeck/12 passing for /1", async () => {
    const worktrees = await table();
    const names = [...worktrees.querySelectorAll(".worktrees__branch > .worktrees__branch-name")];
    // The named branch and the detached one's commit alike.
    expect(names.map((name) => name.textContent)).toEqual(["kd/api", "c3d4e5f"]);
    for (const name of names) {
      expect(getComputedStyle(name).overflow).toBe("hidden");
      expect(getComputedStyle(name).textOverflow).toBe("ellipsis");
    }
  });
});
