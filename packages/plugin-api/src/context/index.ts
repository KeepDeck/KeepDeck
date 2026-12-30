/** The runtime half of a plugin: the context handed to `activate` and the
 * role interfaces it aggregates — one module per concern. */
export type {
  AgentContribution,
  AgentHooks,
  AgentIcon,
  AgentHistory,
  AgentIconPath,
  AgentLiveSession,
  AgentLiveSessions,
  AgentSessionFacts,
  AgentSessionStub,
  AgentTranscriptEntry,
  TranscriptPage,
  AgentBinding,
  AgentBindingReport,
  AgentCompanion,
  AgentPresentation,
  CompanionCover,
  ForkDiscard,
  ForkPlanInput,
  ForkPreparation,
  PluginAgents,
  ResumePlanInput,
  Shortfall,
  SpawnPlanInput,
  SharedClientPlan,
  SpawnPlanOutput,
  McpDeckSocket,
  McpHttpServerSpec,
  McpServerSpec,
  McpStdioServerSpec,
  SpawnMcpInput,
  SpawnSkill,
  SpawnSkillsInput,
  CwdArm,
  SpawnArmOutput,
  SpawnTarget,
} from "./agents.ts";
export {
  ARM_CAPS,
  fitsArmCaps,
  isAgentPresentation,
  isDeckServer,
  mapMcpServers,
  mcpHttpHeaders,
} from "./agents.ts";
export type {
  AgentStatus,
  AgentStatusEvent,
  DeliverableMail,
  MailReplyInput,
  MailReplyRenderer,
  ProgramStatus,
  StatusNormalizer,
  StatusNormalization,
  StatusPayload,
  StatusReduction,
  StatusWaitReason,
  AgentPermissionMode,
} from "./status.ts";
export {
  admitMail,
  admittedNormalizer,
  actorFromFields,
  collectsAtTurnEnd,
  mailAskArgs,
  type AgentMail,
  type EventActor,
  type EventAttribution,
  type MailAdmission,
  type MailChannel,
} from "./agentEvents.ts";
export {
  decodeStatusPayload,
  additionalContextReply,
  frameTeammateMail,
  sealTag,
  turnFailedEvent,
  unmatchedFailure,
} from "./status.ts";
export {
  updateQuestionCalls,
  reduceQuestionStatus,
  isQuestionState,
  type QuestionCalls,
  type QuestionState,
} from "./questionCalls.ts";
export type {
  AccountUsage,
  AgentUsage,
  ApiActivity,
  AgentLimits,
  CallTokens,
  ExtraUsage,
  CarriedRecord,
  LimitsNormalizer,
  LimitsRead,
  NormalizedUsage,
  PaneUsage,
  RecordRef,
  SessionRow,
  SessionStart,
  SessionTotal,
  StoreRow,
  UsageCall,
  UsageNormalizer,
  UsagePart,
  UsageProof,
  SessionFiles,
  UsageTail,
  UsageWindow,
} from "./usage.ts";
export {
  allowanceWindow,
  asCount,
  asFiniteNumber,
  asNonEmptyString,
  carriedRecord,
  clampPercent,
  parseJsonRecord,
  PERIOD_MINUTES,
  percentWindow,
  reportedLimits,
  tailWatches,
  toHundredths,
  utcMonthBefore,
} from "./usage.ts";
export {
  COMMAND_ARG_TYPES,
  COMMAND_ERROR_CODES,
  type CommandArgSpec,
  type CommandArgType,
  type CommandArgs,
  type CommandError,
  type CommandInfo,
  type CommandResult,
  type PluginCommandSpec,
  type PluginCommands,
} from "./commands.ts";
export { releasedSince } from "./cliVersion.ts";
export { errorMessage, parseInstant, sha256Hex, shellQuote } from "./authoring.ts";
export { launchPlans, yoloFloor, yoloSwitch, type ForkLaunch, type LaunchAdapter, type ResumeLaunch } from "./launchPlans.ts";
export {
  fileStub,
  pageOfWalk,
  readStoreDir,
  sessionHistory,
  type SessionStore,
} from "./sessionHistory.ts";
export { isJsonRecord, isJsonValue, keyList, type JsonValue } from "../json.ts";
export {
  firstMeaningfulUserTurn,
  textFromParts,
  titleText,
  transcriptRole,
  trimmedText,
} from "./historyText.ts";
export type { PluginContext } from "./context.ts";
export type { Disposable, WatchHandle } from "./disposable.ts";
export {
  downloadPercent,
  type DownloadIntegrity,
  type DownloadPhase,
  type DownloadRequest,
  type DownloadSource,
  type DownloadState,
  type DownloadTarget,
  type PluginDownloads,
} from "./downloads.ts";
export type { PluginEvents } from "./events.ts";
export type { HostSettingsSnapshot, PluginHostFacts } from "./hostFacts.ts";
export type { PluginLogger } from "./log.ts";
export type { PluginNotify, PluginNotifyInput } from "./notifications.ts";
export type {
  FileOpenHandler,
  FileOpenRequest,
  PluginFileOpeners,
} from "./openers.ts";
export type { KeepDeckPlugin } from "./plugin.ts";
export type {
  FsEntry,
  FsEntryKind,
  FsFile,
  FsPreview,
  FsPreviewMode,
  FsPreviewResult,
  FsReadFileOptions,
  GitBlob,
  GitBranches,
  GitChangedFile,
  GitCommit,
  GitDiff,
  GitDiffOptions,
  GitHistory,
  GitHistoryOptions,
  GitStatus,
  GitStatusEntry,
  PluginFs,
  PluginFsWrite,
  FsCopyOptions,
  PluginSqlite,
  SqlAnswer,
  PluginGit,
  PluginOpener,
  PluginPorts,
  PluginServices,
  PluginClipboard,
  PluginSessionEvent,
  PluginSessionHandle,
  PluginTerminalHandle,
  PluginExec,
  PluginExecOutcome,
  PluginExecRequest,
  PluginRpc,
  RpcAnswer,
  RpcCall,
  PluginHttp,
  HttpGet,
  HttpAnswer,
  PluginEnv,
  PluginSessions,
  PluginSpawnOptions,
} from "./services.ts";
export type {
  GitChange, GitCommitChange, GitCommitKind, GitCommitPage, GitCommitRange, GitRangeChoice, GitCommitRequirements, GitCommitResult, GitCommitSide,
  GitRewriteRequest, GitRewritePlan, GitRewriteStep, GitRewriteStatus,
  GitConflictAction, GitConflictChoice, GitConflictOutcome, GitIntegrationKind, GitIntegrationPlan, GitBranchAction, GitBranchPlan,
  GitReflog, GitReflogReason, GitReflogEntry,
  GitAccess, GitDirection, GitContact, GitContactPurpose, GitAdvertisement, GitFetchPlan, GitPushPlan, GitPushCheck, GitPendingPush, GitTrackingChange,
  GitSubmodule, GitSubmodulePlan, GitSubmoduleSelection, GitSubmoduleState,
  GitDiscardAction, GitDiscardFile, GitDiscardImage, GitDiscardPlan, GitDiscardPoint, GitRecoveryKind,
  GitResetAction, GitResetFile, GitResetMode, GitResetPlan, GitResetPoint,
  GitStashAction, GitStashEntry, GitStashFile, GitStashKey, GitStashKind, GitStashPlan,
  GitTag, GitTagAction, GitTagPlan, GitAmend, GitCommitPlan, GitRemote, GitRemoteAction, GitRemotePlan, GitWorktree, GitWorktreeAction, GitWorktreePlan,
  GitComparison, GitConflictBlock, GitConflictFile, GitConflictSide, GitContent, GitDetail, GitExtent, GitFailure, GitFile, GitFileVersion,
  GitGraphPage, GitGraphRow, GitHead, GitIndexAction, GitIndexChange, GitIndexRecovery, GitIndexResult, GitIndexSelection, GitLineEdit, GitLineRange, GitLocalView, GitMovement, GitName, GitNotice,
  GitOperation, GitOperations, GitSetupAccess, GitRebaseBackend, GitReference, GitRepository,
  GitTraceMode, GitTracePage,
  GitResult, GitScope, GitSearch, GitSnapshot, GitStage, GitTreeDirectory, GitTreeEntry, GitTreeKind, GitTreePage,
} from "./gitOperations.ts";
export type * from "./gitReview.ts";
export {
  chained,
  createSessionStore,
  jsonl,
  type ChainRequest,
  type JsonlRequest,
  type PluginSessionStore,
  type ReadBudget,
  type ReadOutcome,
  type ReadScope,
  type ReadStop,
  type SessionCursor,
  type SessionFormat,
  type SessionReader,
} from "./sessionRead.ts";
export {
  CARRIED_RECORD,
  type RecordMatch,
  type SessionTailDialect,
  type TailLane,
  type TailTarget,
  type TailWatch,
} from "./sessionTail.ts";
export {
  CONTENT_CAP,
  walkSession,
  type SessionDialect,
  type WalkedSession,
} from "./sessionWalk.ts";
export type {
  PluginSpeech,
  SpeechCapture,
  SpeechCaptureOptions,
  SpeechDevice,
  SpeechEngine,
  SpeechErrorKind,
  SpeechLevel,
  SpeechSilenceReason,
  SpeechStartOptions,
  SpeechTranscript,
} from "./speech.ts";
export { SPEECH_ERROR_KINDS, speechErrorKind } from "./speech.ts";
export type {
  CustomSettingsFieldProps,
  PluginSettings,
  SettingsField,
  SettingsSectionContribution,
} from "./settings.ts";
export { declaredKeys, mergeSectionValues } from "./settings.ts";
export type {
  PaneSnapshot,
  TeamSnapshot,
  WorkspaceRef,
  WorkspaceSnapshot,
} from "./snapshots.ts";
export { openPluginTerminal } from "./terminal.ts";
export type { PluginResources } from "./resources.ts";
export type { PluginKV, PluginStorage, PluginWorkspaces } from "./storage.ts";
export {
  oneAtATime,
  publishCopy,
  publishFiles,
  type OneAtATime,
  VIEW_FINGERPRINT_FILE,
  type PublishedCopy,
  type PublishedFile,
  type PublishingFsWrite,
  type PublishingRead,
} from "./publish.ts";
export {
  composeSkillFile,
  frontmatterLine,
  frontmatterObstacle,
  frontmatterTextOf,
  hasUsableSkillDescription,
  normalizeSkillDescription,
  parseSkillFile,
  renameSkillFile,
  type ParsedSkill,
  type SkillDraft,
  type SkillFileRename,
} from "./skill.ts";
export type {
  ViewContribution,
  ViewFacts,
  ViewInstance,
  VisibleView,
  OverlayContribution,
  PaneActionContribution,
  PluginUi,
  TerminalViewProps,
  TopBarActionContribution,
} from "./ui.ts";
