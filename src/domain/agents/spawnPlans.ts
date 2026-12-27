/** The lifecycle machine uses the origin to decide when to check the
 * registry and whether to retry the same conversation after a quiet exit. */
export type ResumeOrigin = "restore" | "manual";

/** What the live-session registry said about a session the CLI just refused
 * to resume. `null` is its own answer: the agent's plugin has no registry
 * capability, and the question was never asked. */
export type LiveRegistryAnswer = "live" | "absent" | "unknown";

/** The explicit action an exited-agent card asks the application to take. */
export type AgentRestartMode = "resume" | "fresh";
