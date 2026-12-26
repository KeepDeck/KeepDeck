import type { ComponentType } from "react";
import { StorageSection } from "./StorageSection";
import { ExperimentalSection } from "./ExperimentalSection";
import { GeneralSection } from "./GeneralSection";
import { NotificationsSection } from "./NotificationsSection";
import { TeamRolesSection } from "./TeamRolesSection";
import { TerminalSection } from "./TerminalSection";
import { UpdatesSection } from "./UpdatesSection";

/** One page of the settings dialog ([F6]): a nav entry plus the panel it
 * shows. Sections read and write the settings store themselves — the dialog
 * shell only switches between them, so adding a setting never widens a
 * component contract, it just adds a row here (or a control to a section).
 * Plugins are NOT listed here: each installed plugin is its own dynamic nav
 * section (see SettingsDialog) — there is no all-plugins page. */
export interface SettingsSection {
  id: string;
  label: string;
  Component: ComponentType<SettingsSectionProps>;
}

/** What the dialog tells every section: whether it is the one shown. The
 * dialog keeps hidden sections mounted, so a section that does work while
 * shown (a poll) stops on this, not on unmount. */
export interface SettingsSectionProps {
  active: boolean;
}

export const SETTINGS_SECTIONS: readonly SettingsSection[] = [
  { id: "general", label: "General", Component: GeneralSection },
  { id: "terminal", label: "Terminal", Component: TerminalSection },
  { id: "storage", label: "Storage", Component: StorageSection },
  { id: "notifications", label: "Notifications", Component: NotificationsSection },
  { id: "experimental", label: "Experimental", Component: ExperimentalSection },
  { id: "team-roles", label: "Team roles", Component: TeamRolesSection },
  { id: "updates", label: "Updates", Component: UpdatesSection },
];
