/**
 * How the last try to open the task boards ended — the shared
 * enable-status cell as this feature's one instance, so the dialog can say
 * WHY they are shut (another KeepDeck process owns the claim, an unwritable
 * home) instead of the store's one sentence.
 */
import { createEnableStatus } from "../enableStatus";

export { refusalOf } from "../enableStatus";

/** The app's one status. */
export const tasksEnableStatus = createEnableStatus();
