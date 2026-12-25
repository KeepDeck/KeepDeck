// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { BoardFeed } from "../../app/tasks/boardFeed";
import { teamedWorkspaces } from "../../app/testing";
import { TEAM_CARD_WORDS } from "../../presentation/teamCardView";
import { shownAt } from "../../presentation/tasks/published.test-support";
import { TeamCards } from "./TeamCards";

const rig = vi.hoisted(() => ({ publish: null as ((message: import("../../ipc/generated/tasks/Published").Published) => void) | null, feed: null as BoardFeed | null }));
vi.mock("../../app/runtimeContext", async () => {
  const { access, feed, publish } = (await import("../../app/testing")).boardRig();
  rig.publish = publish;
  rig.feed = feed;
  return (await import("../../app/runtimeContext.test-support")).runtimePartsModule({ tasks: access });
});

describe("a team card's tasks line", () => {
  let host: HTMLElement;
  let root: Root;
  const onEnter = vi.fn();
  const onOpenBoard = vi.fn();
  const none = () => {};

  beforeEach(() => {
    onEnter.mockClear();
    onOpenBoard.mockClear();
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  async function mount(door: ((teamId: string) => void) | null) {
    act(() =>
      root.render(
        createElement(TeamCards, {
          workspace: present(teamedWorkspaces()[0], "a workspace"),
          markOf: () => "idle" as const,
          gitHeads: new Map(),
          actsOf: () => null,
          arrangement: null,
          keyboardFocusEnabled: true,
          onEnter,
          onOpenBoard: door,
          onAddMember: none,
          onRename: none,
          onDisband: none,
          onRetry: none,
          onResume: none,
          onSuspend: none,
          onShapeTeam: none,
          onRenameStart: none,
        }),
      ),
    );
    act(() => present(rig.feed, "the feed").switched(true));
    // One task to do on each of the first two teams' boards.
    await act(async () => present(rig.publish, "the machine")(shownAt(2, 13)));
  }
  const line = (teamId: string) => host.querySelector<HTMLElement>(`[data-team-id="${teamId}"] .team-card__tasks`);

  it("opens that team's board, and not the team", async () => {
    await mount(onOpenBoard);
    const web = present(line("team-2"), "web's line");
    expect(web.title).toBe(TEAM_CARD_WORDS.board("web"));
    act(() => web.click());
    expect(onOpenBoard.mock.calls).toEqual([["team-2"]]);
    expect(onEnter).not.toHaveBeenCalled();
    // A team with no tasks has no line.
    expect(line("team-r")).toBeNull();
  });

  it("is plain text with no door: a press on it opens the team, as on the rest of the card", async () => {
    await mount(null);
    const web = present(line("team-2"), "web's line");
    expect(web.tagName).toBe("DIV");
    act(() => web.click());
    expect(onEnter).toHaveBeenCalledWith("team-2");
  });
});
