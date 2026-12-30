// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { createWorkspaceInstance, type WorkspaceRef } from "../domain/workspaceInstance";
import { createReviewNotices, type ReviewDestination } from "./reviewNotices";
import { useAppAlerts } from "./useAppAlerts";

it.each(["current", "workspace", "instance", "revoked", "reselected"] as const)(
  "checks the review again when a queued task result reaches the front (%s)", async change => {
    const workspace = { id: "ws-1", instance: createWorkspaceInstance() };
    let live = true;
    const scope = {
      owner: "owner", key: "key", current: () => live,
      target: { workspace: workspace.id, instance: workspace.instance, team: null, assignedAt: 1 },
    };
    const notices = createReviewNotices(vi.fn(), {
      pending: async () => [], changed: async () => () => {},
      open: async () => [{ thread: "thread", location: null }],
      received: vi.fn(), link: vi.fn(), thread: vi.fn(),
    });
    const root = createRoot(document.createElement("div"));
    let alerts!: ReturnType<typeof useAppAlerts>;
    function Probe({ active }: { active: WorkspaceRef }) {
      alerts = useAppAlerts(active, notices.visibility);
      return null;
    }
    try {
      notices.select(scope);
      notices.start();
      const show = vi.fn<(review: ReviewDestination | null) => void>();
      await notices.open({ type: "review", workspace, number: 7, review: "r", publication: "p" }, show);
      const review = show.mock.calls[0][0];
      if (!review) throw new Error();
      await act(async () => root.render(<Probe active={workspace} />));
      act(() => {
        alerts.pushAlert("First", "Waiting");
        alerts.pushReviewAlert({ workspace, selection: review.selection, number: 7, result: "linked", task: "task-42" });
      });
      if (change === "workspace") {
        act(() => root.render(<Probe active={{ ...workspace, id: "ws-2" }} />));
      } else if (change === "instance") {
        act(() => root.render(<Probe active={{ ...workspace, instance: createWorkspaceInstance() }} />));
      } else if (change === "revoked") {
        live = false;
      } else if (change === "reselected") {
        act(() => { notices.select({ ...scope }); });
      }
      expect(alerts.error).toEqual({ title: "First", message: "Waiting" });
      act(() => alerts.dismissAlert());
      if (change === "current") {
        expect(alerts.error).toEqual({ title: "Review 7", message: "Linked task-42 to the discussion." });
        act(() => { notices.select({ ...scope }); });
      }
      expect(alerts.error).toEqual({ title: "Review", message: "The task was linked to the discussion." });
    } finally {
      act(() => root.unmount());
      notices.dispose();
    }
  },
);
