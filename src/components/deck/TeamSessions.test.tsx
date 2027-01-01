// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SessionHandle } from "../../domain/journal";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { roleById } from "../../domain/mail";
import { ROLE_WORDS } from "../../presentation/roleChoiceView";
import { TEAM_SESSIONS_WORDS } from "../../presentation/stageView";

/** The browser under the list, as the list drives it: what it scopes and
 * what a row's Resume and Fork call. Its own suite covers the rows. */
interface BrowserProps {
  onResume: (r: SessionHandle) => void;
  onFork: (r: SessionHandle) => void;
  dirs: Set<string>;
  team: unknown;
}
const browser = vi.hoisted(() => ({ props: null as null | BrowserProps }));
vi.mock("../history/SessionsBrowser", () => ({
  WorkspaceSessionsBrowser: (props: BrowserProps) => {
    browser.props = props;
    return null;
  },
}));

/** The live catalog as the list reads it: a new snapshot per install. */
const liveCatalog = vi.hoisted(() => ({ snapshot: null as RoleCatalog | null }));
vi.mock("../../app/useRoleCatalog", () => ({ useRoleCatalog: () => liveCatalog.snapshot }));

import { TeamSessions } from "./TeamSessions";
import { sharedOf } from "../../app/testing";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";
import { present } from "@keepdeck/plugin-api/testing";

const record = { agent: "claude", sessionId: "s-1", cwd: "/repo/wt" } as SessionHandle;

describe("TeamSessions — an empty team's sessions list", () => {
  let root: Root;
  const onContinue = vi.fn();

  const render = () =>
    act(() =>
      root.render(
        createElement(TeamSessions, {
          ws: {
            id: "ws-1",
            instance: createWorkspaceInstance(),
            name: "ws",
            folders: [{ id: "root", path: "/repo" }],
            worktreeBaseDir: null,
            panes: [],
          },
          cwd: "/repo/wt",
          teamId: "team-1",
          journal: {},
          browserShared: sharedOf(),
          agents: [],
          agentsReady: true,
          onContinue,
        }),
      ),
    );

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    onContinue.mockClear();
    liveCatalog.snapshot = shipped;
    render();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const picker = () => present(document.querySelector<HTMLButtonElement>(".team-sessions__role .dropdown__button"), "the .team-sessions__role .dropdown__button element");
  const options = () => {
    act(() => picker().click());
    const found = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')];
    return found;
  };
  const pick = (label: string) => {
    const option = present(options().find((button) => button.textContent === label), "the matching role option");
    act(() => option.click());
  };
  const hint = () => present(document.querySelector(".team-sessions__hint"), "the .team-sessions__hint element");
  const resume = (r: SessionHandle) => act(() => present(browser.props, "the browser props").onResume(r));
  const fork = (r: SessionHandle) => act(() => present(browser.props, "the browser props").onFork(r));

  it("scopes the list to the team's directory and asks the rows about THIS team", () => {
    expect([...present(browser.props, "the browser props").dirs]).toEqual(["/repo/wt"]);
    expect(present(browser.props, "the browser props").team).toMatchObject({ teamId: "team-1", cwd: "/repo/wt" });
    expect(document.body.textContent).toContain(TEAM_SESSIONS_WORDS.title);
  });

  it("offers a lead or a peer, and picks neither", () => {
    expect(picker().textContent).toContain(ROLE_WORDS.prompt);
    // One row: before a pick, no line under the picker.
    expect(document.querySelector(".team-sessions__hint")).toBeNull();
    const labels = options().map((button) => button.textContent);
    expect(labels).toEqual([ROLE_WORDS.prompt, present(roleById("lead"), "the role \"lead\"").label, present(roleById("peer"), "the role \"peer\"").label]);
  });

  it("continues nothing until a role is picked — and says so where the role is", () => {
    resume(record);
    fork(record);
    expect(onContinue).not.toHaveBeenCalled();
    expect(hint().textContent).toBe(TEAM_SESSIONS_WORDS.pickFirst);
    expect(hint().className).toContain("team-sessions__hint--error");
  });

  it("shows the address the pick takes, and continues asking for the role, resumed or forked", () => {
    pick(present(roleById("peer"), "the role \"peer\"").label);
    expect(hint().textContent).toContain("peer-1");
    resume(record);
    fork(record);
    expect(onContinue.mock.calls).toEqual([
      ["resume", record, "peer"],
      ["fork", record, "peer"],
    ]);
  });

  it("follows the live catalog: a picked role the catalog drops is no pick any more", () => {
    const peerLabel = present(roleById("peer"), "the role \"peer\"").label;
    pick(peerLabel);
    // A catalog whose empty team takes no peer.
    liveCatalog.snapshot = { ...shipped, openToNew: shipped.openToNew.filter((open) => open.role !== "peer") };
    render();
    expect(picker().textContent).toContain(ROLE_WORDS.prompt);
    expect(options().map((button) => button.textContent)).not.toContain(peerLabel);
    resume(record);
    expect(onContinue).not.toHaveBeenCalled();

    // The role comes back: the pick that was dropped stays dropped.
    liveCatalog.snapshot = { ...shipped };
    render();
    expect(picker().textContent).toContain(ROLE_WORDS.prompt);
  });
});
