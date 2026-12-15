import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { makeRuntimeOnRoles } from "./app/appBoot";
import { initSettings } from "./app/settingsManager";
import { initUsagePersistence } from "./app/usagePersistence";
import { initUsageHistory } from "./app/usageHistoryManager";
import { initUpdates } from "./app/updateManager";
import { initUpdateNotifications } from "./app/notificationProducers";
import { initWindowFocus } from "./app/windowFocus";
import { createAppRuntime, type AppRuntime } from "./app/runtime";
import { AppRuntimeProvider } from "./app/runtimeContext";
import { startTerminalSurface } from "./app/terminalSurface";
import { TerminalSurfaceProvider } from "./app/terminalSurfaceContext";
import { initLogging, log } from "./ipc/log";
import { bootRefusalWords } from "./presentation/bootWords";
import { suppressNativeContextMenu } from "./ui/contextMenu";
import { createDragManager, DragManagerProvider } from "./ui/dragManager";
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
// The runtime is made once the role catalog's first catalog is in (appBoot);
// the boot screen stands meanwhile, and says why when there is no app to make.
void makeRuntimeOnRoles(() => createAppRuntime()).then(startApp, refuseToStart);

function refuseToStart(e: unknown): void {
  log.error("web:boot", `KeepDeck does not start: ${errorMessage(e)}`);
  const boot = document.getElementById("boot");
  if (boot) {
    boot.classList.add("boot--said");
    boot.textContent = bootRefusalWords(errorMessage(e));
  }
}

function startApp(runtime: AppRuntime): void {
  // Update checks are background-only chatter — nothing gates on them. In dev
  // builds the manager probes app_info once and stays disabled.
  // Usage snapshots: hydrate last-known limit windows into the runtime's store
  // and keep saving them — the bar starts full (honestly aged) instead of blank
  // until CLIs speak. Before start(): hydration is freshest-wins either way,
  // but there is no reason to let a live report race an unhydrated store.
  initUsagePersistence(runtime.usageManager);
  // On this page: its styles hold the stage's chrome.
  runtime.start(document);
  window.addEventListener("beforeunload", () => runtime.dispose(), { once: true });
  void initUpdates(runtime.downloads);
  // Notifications: track OS window focus for the banner rule, and announce a
  // newly-found update version once.
  void initWindowFocus();
  initUpdateNotifications();
  // The page's half of the window's terminals the runtime claimed at its
  // start, once per page life: it keeps every terminal hole placed, hands
  // each hole's input to its terminal, tells the hint channel of the input it
  // hands an agent, measures the stage in the shell the window's phase
  // lays, and holds every terminal's size while a divider's gesture lasts.
  const terminalSurface = startTerminalSurface(runtime.terminals, { phase: runtime.windowPhase, measure: runtime.stageMeasure, gesture: runtime.stageGesture }, runtime.hints);
  // The page life's one owner of pointer drags: one session for the whole
  // app, whichever view starts it.
  const drags = createDragManager();

  const rootElement = document.getElementById("root");
  if (!rootElement) throw new Error("index.html has no #root to render into");
  ReactDOM.createRoot(rootElement).render(
    <React.StrictMode>
      <AppRuntimeProvider runtime={runtime}>
        <TerminalSurfaceProvider surface={terminalSurface}>
          <DragManagerProvider manager={drags}>
            <App runtime={runtime} />
          </DragManagerProvider>
        </TerminalSurfaceProvider>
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
