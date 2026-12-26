import { useSettings, useSettingsWrite } from "../../app/useSettings";
import {
  SUSPENDED_AGENT_PLACEMENTS,
  DEFAULT_SETTINGS,
  type SuspendedAgentPlacement,
} from "../../domain/settings";
import { ArtifactsRows } from "./ArtifactsRows";
import { McpServerRow } from "./McpServerRow";
import { ArmRefusals } from "./ArmRefusals";
import { StagingTrims } from "./StagingTrims";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { ON_OFF } from "../../presentation/choices";

/** Label + one-line explanation for each suspended-agent placement. */
const SUSPENDED_OPTIONS: Record<
  SuspendedAgentPlacement,
  { label: string; hint: string }
> = {
  pane: {
    label: "Keep pane",
    hint: "Suspended agents stay in the deck with their Resume card.",
  },
  tray: {
    label: "Tray",
    hint:
      "Suspending moves agents to the bottom tray; restoring one keeps it stopped.",
  },
};

export function GeneralSection() {
  const settings = useSettings();
  const updateSettings = useSettingsWrite();
  const defaultYolo = settings?.defaultYolo ?? DEFAULT_SETTINGS.defaultYolo;
  const suspendedAgentPlacement =
    settings?.suspendedAgentPlacement ??
    DEFAULT_SETTINGS.suspendedAgentPlacement;
  const parkAgentsOnLaunch =
    settings?.parkAgentsOnLaunch ?? DEFAULT_SETTINGS.parkAgentsOnLaunch;

  return (
    <>
      <span className="form__label">YOLO mode</span>
      <Segmented
        ariaLabel="YOLO mode"
        options={ON_OFF}
        value={defaultYolo}
        onChange={(on) => updateSettings({ defaultYolo: on })}
      />
      <span className="settings__hint">
        New agents run without permission prompts — each creation dialog can
        still switch it per agent
      </span>

      <span className="form__label">Suspended agents</span>
      <Segmented
        ariaLabel="Suspended agents"
        options={SUSPENDED_AGENT_PLACEMENTS.map((placement) => ({
          value: placement,
          label: SUSPENDED_OPTIONS[placement].label,
          ariaLabel: `Suspended agents: ${SUSPENDED_OPTIONS[placement].label}`,
        }))}
        value={suspendedAgentPlacement}
        onChange={(placement) => updateSettings({ suspendedAgentPlacement: placement })}
      />
      <span className="settings__hint">
        {SUSPENDED_OPTIONS[suspendedAgentPlacement].hint}
      </span>

      <span className="form__label">On launch</span>
      {/* The words the pane's own card will use for what this produces.
          "Suspended" is reserved for a pane the USER stopped, which carries
          a timestamp this one has no equivalent of. */}
      <Segmented
        ariaLabel="On launch"
        options={[
          { value: false, label: "Running" },
          { value: true, label: "Stopped" },
        ]}
        value={parkAgentsOnLaunch}
        onChange={(parked) => updateSettings({ parkAgentsOnLaunch: parked })}
      />
      <span className="settings__hint">
        {parkAgentsOnLaunch
          ? "Restored agents wait, stopped — resume each one from its pane"
          : "Restored agents resume their sessions right away"}
      </span>

      <ArtifactsRows />
      <McpServerRow />
      <ArmRefusals />
      <StagingTrims />
    </>
  );
}
