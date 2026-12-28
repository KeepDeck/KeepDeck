// The app imports each registration at its own lifetime boundary. The build
// runs every export, including features that may be off on the user's deck.
export { registerCoreCommands } from "./coreCommands";
export { registerTaskCommands } from "./tasks/taskCommands";
export { registerMailCommands } from "./mail/mailCommands";
export { registerArtifactCommands } from "./artifacts/artifactCommands";
