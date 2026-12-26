import { dropBlocker } from "@keepdeck/ui-kit/dropBlocker";
import { useOverlayVisibility, usePluginSurfaces } from "../app/usePluginSurfaces";
import { useRuntimePart } from "../app/runtimeContext";
import { useContributions } from "../plugins";
import { externalPluginUrl } from "../plugins/external/url";
import { ErrorBoundary } from "../ui/ErrorBoundary";
import { errorMessage } from "@keepdeck/plugin-api";

/**
 * The resident slot for plugin overlays — the host side of
 * `ui.registerOverlay`. Pure machinery: whatever a plugin contributed is
 * mounted for its whole active lifetime (registry entries dispose with the
 * plugin), each inside its own error boundary so a crashing overlay can't
 * take the deck down. The host neither knows nor cares what an overlay
 * renders. Visibility (`ui.setOverlayVisible`) toggles `hidden`, never
 * mounting: a resident's state must survive being out of sight. Defaults by
 * tier — a Component self-manages (visible), a full-window iframe cannot
 * (hidden, or it would swallow every click).
 */
export function PluginOverlays() {
  const { pluginRegistries, externalPluginInfo } = useRuntimePart("plugins");
  const logger = useRuntimePart("logger");
  const overlays = useContributions(pluginRegistries.overlays);
  const visibility = useOverlayVisibility();
  const surfaces = usePluginSurfaces();
  return (
    <>
      {overlays.map((c) => {
        const generation = "iframe" in c.entry ? externalPluginInfo(c.pluginId)?.generation : undefined;
        const key = `${c.pluginId}:${c.entry.id}`;
        const visible = visibility.get(key) ?? "Component" in c.entry;
        return (
          <ErrorBoundary
            key={key}
            label={c.entry.id}
            // The crash surfaces through the report (badge + failure panel);
            // the default inline fallback would appear as stray text at the
            // slot's position — an overlay's failure has no place HERE.
            fallback={null}
            onError={(e) => {
              logger.error(
                `web:plugin:${c.pluginId}`,
                `overlay "${c.entry.id}" crashed: ${errorMessage(e)}`,
              );
              // An overlay is invisible — without this report the crash
              // would be too. It lights the plugin's dock tab badge and
              // failure panel.
              surfaces.reportCrash(c.pluginId, "overlay", c.entry.id, e);
            }}
          >
            {"Component" in c.entry ? (
              <div hidden={!visible}>
                <c.entry.Component />
              </div>
            ) : generation ? (
              // External tier: the plugin's own document, same origin isolation
              // as its dock tabs — resident (kept mounted while hidden).
              <iframe
                className="plugin-overlay__frame"
                title={c.entry.id}
                sandbox="allow-scripts allow-same-origin"
                src={externalPluginUrl(c.pluginId, generation, c.entry.iframe)}
                hidden={!visible}
                // It covers the whole window while visible, so a file dropped
                // on it belongs to the plugin, not to the pane underneath.
                // Hidden it is unlaid-out, and a zero rect blocks nothing —
                // no need to condition the marker on visibility.
                {...dropBlocker()}
              />
            ) : null}
          </ErrorBoundary>
        );
      })}
    </>
  );
}
