import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { initRoleCatalog } from "./app/roleCatalogManager";
import { initSettings } from "./app/settingsManager";
import { initUsagePersistence } from "./app/usagePersistence";
import { initUsageHistory } from "./app/usageHistoryManager";
import { initUpdates } from "./app/updateManager";
import { initUpdateNotifications } from "./app/notificationProducers";
import { initWindowFocus } from "./app/windowFocus";
import { createAppRuntime } from "./app/runtime";
import { AppRuntimeProvider } from "./app/runtimeContext";
import { initLogging, log } from "./ipc/log";
import { suppressNativeContextMenu } from "./ui/contextMenu";
import { errorMessage } from "@keepdeck/plugin-api";

initLogging();
suppressNativeContextMenu();
// Kick off the settings load with the other boot IO — the first paint gates
// on it (App renders the bare shell until the store settles).
void initSettings();
// Detailed Stats: load the durable delta log before live pane snapshots begin
// appending. Capture itself is deck-aware and mounts with the usage channel.
// The achievements notifier that consumes it is a runtime-owned service.
void initUsageHistory();
// The role catalog is Rust's, and the page keeps no roles of its own: what
// reads them — the deck's commands among them, described as they are made —
// is made once the first catalog is in. The boot screen stands meanwhile; the
// catalog's first read is bounded, so it ends.
void initRoleCatalog()
  .catch((e) => log.error("web:roles", `the role catalog could not be subscribed: ${errorMessage(e)}`))
  .then(startApp);

function startApp(): void {
  // Update checks are background-only chatter — nothing gates on them. In dev
  // builds the manager probes app_info once and stays disabled.
  const runtime = createAppRuntime();
  // Usage snapshots: hydrate last-known limit windows into the runtime's store
  // and keep saving them — the bar starts full (honestly aged) instead of blank
  // until CLIs speak. Before start(): hydration is freshest-wins either way,
  // but there is no reason to let a live report race an unhydrated store.
  initUsagePersistence(runtime.usageManager);
  runtime.start();
  window.addEventListener("beforeunload", () => runtime.dispose(), { once: true });
  void initUpdates(runtime.downloads);
  // Notifications: track OS window focus for the banner rule, and announce a
  // newly-found update version once.
  void initWindowFocus();
  initUpdateNotifications();

  const rootElement = document.getElementById("root");
  if (!rootElement) throw new Error("index.html has no #root to render into");
  ReactDOM.createRoot(rootElement).render(
    <React.StrictMode>
      <AppRuntimeProvider runtime={runtime}>
        <App runtime={runtime} />
      </AppRuntimeProvider>
    </React.StrictMode>,
  );
  dismissBootScreen();
}

// Dismiss the pre-React boot screen once the app has actually painted. Boot and
// app share the same dark background, so the hand-off shows no white frame. Two
// rAFs wait for React's initial (synchronous) commit to be painted before the
// fade begins; transitionend removes the node, with a timeout fallback in case
// the transition is skipped (e.g. prefers-reduced-motion).
function dismissBootScreen(): void {
  const boot = document.getElementById("boot");
  if (!boot) return;
  const remove = () => boot.remove();
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      boot.classList.add("boot--hidden");
      boot.addEventListener("transitionend", remove, { once: true });
      setTimeout(remove, 600);
    }),
  );
}
