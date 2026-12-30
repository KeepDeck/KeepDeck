import { expect, it } from "vitest";
import { dockPresentation } from "./dock";

const files = { pluginId: "p", id: "p:files", registration: {}, detachable: true, alert: false };
const git = { pluginId: "p", id: "p:git", registration: {}, detachable: true, alert: false };
const dock = {
  tabs: [files, git], remembered: files.id, pinned: false, expanded: false, preview: false, blocked: false,
};
const target = { tab: files.id, registration: files.registration };

it("applies a fallback only for a remembered selection", () => {
  expect(dockPresentation({ ...dock, remembered: "gone", preview: true }).selected).toBe(files);
  expect(dockPresentation({ ...dock, remembered: git.id, request: {} })).toMatchObject({
    selected: git, place: "hidden", reveal: false,
  });
});

it("keeps a window on hover, same-view reveal and a stale request", () => {
  for (const request of [files.registration, {}]) {
    expect(dockPresentation({ ...dock, target, request, preview: true })).toMatchObject({
      selected: files, place: "window", closeWindow: false, panel: false,
      focus: request === files.registration ? "window" : null, tools: "return",
    });
  }
  expect(dockPresentation({
    ...dock, target, tabs: [files, { ...git, alert: true }], request: git.registration,
  })).toMatchObject({ selected: files, place: "window", closeWindow: false, reveal: false });
  expect(dockPresentation({ ...dock, target, request: git.registration })).toMatchObject({
    selected: git, place: "panel", closeWindow: true, focus: "panel",
  });
});

it("holds an exact window registration only until return or an explicit reveal", () => {
  const late = { ...dock, remembered: git.id, pinned: true };
  expect(dockPresentation({ ...late, pending: target })).toMatchObject({
    selected: files, place: "panel", closeWindow: false,
  });
  expect(dockPresentation({ ...late, target })).toMatchObject({
    selected: files, place: "window", closeWindow: false,
  });
  expect(dockPresentation(late)).toMatchObject({ selected: git, place: "panel" });
  expect(dockPresentation({ ...late, pending: target, request: git.registration })).toMatchObject({
    selected: git, closeWindow: true,
  });
  expect(dockPresentation({ ...late, target, tabs: [{ ...files, registration: {} }, git] }))
    .toMatchObject({ selected: git, closeWindow: true });
});

it("only a detached view can drive its own preview", () => {
  const covered = { ...dock, blocked: true, previewOwner: "p", pinned: true };
  expect(dockPresentation(covered).interactive).toBe(false);
  expect(dockPresentation({ ...covered, target }).interactive).toBe(true);
  expect(dockPresentation({ ...covered, target, previewOwner: "other" }).interactive).toBe(false);
  expect(dockPresentation({ ...covered, target, previewOwner: null }).interactive).toBe(false);
});

it("derives size, occlusion and interactivity independently of the pin", () => {
  for (const pinned of [true, false]) {
    expect(dockPresentation({ ...dock, pinned, expanded: true, preview: true, blocked: true }))
      .toMatchObject({ place: "panel", display: "expanded", interactive: false });
    expect(dockPresentation({ ...dock, pinned, target, preview: true, expanded: true }))
      .toMatchObject({ place: "window", display: "hidden", interactive: true });
  }
});
