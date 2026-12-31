import { progressStore } from './progressStore';
import { invoke } from "@tauri-apps/api/core";
import { listen } from '@tauri-apps/api/event';
import { connectEventSubscriptions } from './eventSubscriptions';
import { accountSnapshotRequest, invalidateAccountSnapshot } from './accountSnapshotRequest';
import { createTerminalInputWriter } from './terminalInput';
export interface FontAsset {
  id: string;
  name: string;
  family: string;
  format: string;
  path: string;
  bytes: number;
}
export const listFontAssets = () => invoke<FontAsset[]>('list_font_assets_cmd');
export const importFontAssets = (sourcePath: string) => invoke<FontAsset[]>('import_font_assets_cmd', { sourcePath });
export const removeFontAsset = (assetId: string) => invoke<void>('remove_font_asset_cmd', { assetId });
export interface TurnFileChange {
  path: string;
  absolutePath: string;
  operation: string;
  additions: number | null;
  deletions: number | null;
  contentKind: string;
  partial: boolean;
  revision: number;
}
export interface TurnFileChangeSummary {
  turnId: string;
  revision: number;
  files: TurnFileChange[];
  additions: number;
  deletions: number;
  unknownFiles: number;
  partial: boolean;
  pending?: boolean;
}
export const getConversationFileChanges = (conversationId: string, turnIds?: string[]) => invoke<TurnFileChangeSummary[]>('get_conversation_file_changes_cmd', { conversationId, turnIds });
export const getTurnFileDiff = (conversationId: string, turnId: string, absolutePath: string) => invoke<import('../components/chat/FileDiffPreview').FileDiffArtifact>('get_turn_file_diff_cmd', { conversationId, turnId, absolutePath });
import { invalidateExternalAgentCatalogs, invalidateSubscriptionModels, loadSubscriptionModels, reconcileSubscriptionAccount } from './subscriptionModelCatalog';
import { desktopModelChoices } from '../features/models/desktopModelChoices';
import type {
  Source,
  ScanError,
  EvidenceCard,
  SearchResult,
  SearchFilters,
  IngestResult,
  IndexStats,
  QueryLog,
  Feedback,
  EmbedResult,
} from "../types";
import type { PrivacyConfig } from "../types/privacy";
import type { Project, CreateProjectInput, UpdateProjectInput } from "../types/project";
import type { EmbedderConfig } from "../types/embedder";
import type { OcrConfig } from "../types/ocr";
import type {
  MediaAnalysisWarning,
  MediaRuntimeStatus,
  VideoConfig,
  TranscriptChunk,
  TranscriptSegment,
  VideoMetadata,
  VisualEvent,
} from "../types/video";
import type {
  CreateMediaJobRequest,
  DeleteMediaAssetOccurrenceRequest,
  MediaAssetRecord,
  MediaJobSnapshot,
  MediaProviderEventRecord,
  RequestMediaJobCancellation,
  RequestMediaJobRemoteDeletion,
  RequestMediaAssetDeletion,
} from "../types/mediaGeneration";
import type {
  SettingsMigrationReportV2,
  CapabilityBindingV2,
  SettingsProfileV2,
  SettingsSchemaStateV2,
  SettingsScopeV2,
} from "../types/settingsSchemaV2";
import type {
  CapabilityRegistryProjection,
  RegistryActivationRecord,
  RegistryReadMode,
  RegistryScope,
} from "../types/capabilityRegistry";
import type {
  AgentConfig,
  AppConfig,
  CompanionSettings,
  SaveAgentConfigInput,
  Conversation,
  ConversationMessage,
  ConversationTurn,
  InteractionRequest,
  InteractionResponse,
  SubmitInteractionResponse,
  AgentTaskRun,
  AgentTaskRunListItem,
  AgentTaskRunPageCursor,
  AgentTaskRunSummaryPage,
  AgentTaskRunEvent,
  AgentRunEvent,
  UsageSnapshot,
  AgentTurnHandle,
  AgentSubtaskRun,
  AgentExecutionGraph,
  AgentTaskArtifact,
  AgentTaskArtifactSummary,
  AgentTaskArtifactMetadata,
  AgentTaskArtifactVersion,
  CreateAgentTaskArtifactInput,
  UpdateAgentTaskArtifactInput,
  CapabilityPackageView,
  PackageHealthState,
  PackageHostSnapshot,
  ToolAccessInfo,
  ConversationStats,
  ConversationSearchResult,
  ImageAttachment,
  CheckpointHistory,
  CheckpointBranch,
  FileCheckpoint,
  FileCheckpointRestore,
  UserMemory,
  AgentProceduralMemory,
  WebSearchConfig,
  WebSearchProviderStatus,
  TextToSpeechConfig,
} from "../types/conversation";
import type {
  McpServer,
  SaveMcpServerInput,
  McpToolInfo,
  McpConfigReloadReport,
  DiscoveredSkillBundle,
  Skill,
  SaveSkillInput,
  SkillChangeProposal,
  SkillProposalStatus,
  AppliedSkillChange,
  RegisteredSkillFileSyncReport,
  UserExtensionLayout,
} from "../types/extensions";
import type {
  Trajectory,
  TrajectoryRedactionProfile,
  TrajectoryStoreSummary,
  EvalPack,
  EvalReport,
  StoredTrajectoryEvalReport,
  TrajectoryReplayRequest,
  TrajectoryReplayReport,
  TrajectoryReplayExecution,
  TrajectoryReplayRuntimeMode,
} from "../types/trace";
import type { DeveloperEvalSmokeReport, QualityEvalReport } from "../types/qualityEval";
import type {
  BrowserEvidenceCapture,
  InvestigationGraph,
  LearningGovernanceSnapshot,
  SaveWorkflowAutomationInput,
  TaskOrchestratorDeliveryEnvelope,
  TaskOrchestratorExecutionTicket,
  TaskOrchestratorWorkflowLaunch,
  TaskOrchestratorWorkflowStartOutcome,
  TaskResumeCheckpoint,
  TaskResumePrompt,
  WorkflowAutomation,
  WorkflowCatalogTemplate,
  WorkflowAutomationDueRun,
  WorkflowAutomationRun,
  WorkflowAutomationSchedulerEvent,
  WorkflowSchedulePreview,
} from "../types/workflows";
import type {
  DreamArtifact,
  DreamArtifactFilters,
  DreamRun,
  DreamRunEvent,
  StartDreamInput,
  UpdateDreamArtifactInput,
} from "../types/dreaming";
import type { ProviderPreset } from "./providerPresets";
import { invalidatePickerReads, type ProviderModelCatalogSnapshot } from "./providerModelCatalog";
import {
  buildAgentChatRequest,
  type AgentChatRequestInput,
} from "./agentChatRequest";

export type {
  AgentCollaborationMode,
  AgentChatRequestInput,
  AgentExecutionMode,
  AgentPowerMode,
  CustomOrchestrationOptions,
  MoaPresetId,
  MoaRoleModels,
  WorkerRoutes,
  OrchestrationProfile,
} from "./agentChatRequest";

export type {
  DreamArtifact,
  DreamArtifactFilters,
  DreamRun,
  DreamRunEvent,
  StartDreamInput,
  UpdateDreamArtifactInput,
} from "../types/dreaming";

// ── Sources ─────────────────────────────────────────────────────────────

export const addSource = (
  rootPath: string,
  includeGlobs: string[],
  excludeGlobs: string[],
) => invoke<Source>("add_source", { kind: "local_folder", rootPath, includeGlobs, excludeGlobs });

export const listSources = () => invoke<Source[]>("list_sources");

export const deleteSource = (sourceId: string) =>
  invoke<void>("delete_source", { sourceId });

export const scanSource = (sourceId: string) =>
  invoke<IngestResult>("scan_source", { sourceId });

export const scanAllSources = () =>
  invoke<IngestResult[]>("scan_all_sources");

export const listKnowledgeJobs = () => invoke<import('../types/ingest').KnowledgeJob[]>('list_knowledge_jobs');
export const getSourceIndexHealth = () => invoke<import('../types/ingest').SourceIndexHealth[]>('get_source_index_health');
export interface KnowledgeServicesConfig { rerankerUrl: string; parserUrl: string; rerankerTimeoutMs: number; parserTimeoutSeconds: number; maxCandidates: number }
export const getKnowledgeServicesConfig = () => invoke<KnowledgeServicesConfig>('get_knowledge_services_config');
export const saveKnowledgeServicesConfig = (config: KnowledgeServicesConfig) => invoke<void>('save_knowledge_services_config', { config });
export const listResearchSets = () => invoke<import('../types/research').ResearchSetSummary[]>('list_research_sets');
export const getResearchSet = (id: string) => invoke<import('../types/research').ResearchSet>('get_research_set', { id });
export const createResearchSet = (input: { title: string; questions: string[]; documents: import('../types/evidence').EvidenceRef[] }) => invoke<import('../types/research').ResearchSet>('create_research_set', { input });
export const refreshResearchSet = (id: string) => invoke<import('../types/research').ResearchSet>('refresh_research_set', { id });
export const reviewResearchCell = (input: { setId: string; documentId: string; questionIndex: number; expectedRevision: number; reviewState: string; note: string }) => invoke<import('../types/research').ResearchSet>('review_research_cell', { input });
export const deleteResearchSet = (id: string) => invoke<void>('delete_research_set', { id });

export const getScanErrors = (sourceId: string) =>
  invoke<ScanError[]>('get_scan_errors_cmd', { sourceId });

export const clearScanErrors = (sourceId: string) =>
  invoke<void>('clear_scan_errors_cmd', { sourceId });

export const clearScanError = (sourceId: string, path: string) =>
  invoke<void>('clear_scan_error_cmd', { sourceId, path });

// ── Search ──────────────────────────────────────────────────────────────

export const search = (queryText: string, limit?: number, offset?: number, filters?: SearchFilters) =>
  invoke<SearchResult>("search", { queryText, limit, offset, filters });

export const getEvidenceCard = (chunkId: string, reference?: import('../types/evidence').EvidenceRef) =>
  reference ? invoke<EvidenceCard>('resolve_evidence_ref', { reference }) : invoke<EvidenceCard>("get_evidence_card", { chunkId });

export const getEvidenceContext = (reference: import('../types/evidence').EvidenceRef) => invoke<import('../types/evidence').EvidenceContext>('get_evidence_context', { reference });
export const getDocumentOutline = (reference: import('../types/evidence').EvidenceRef, afterIndex?: number | null) => invoke<import('../types/evidence').DocumentOutline>('get_document_outline', { reference, afterIndex });

export const getEvidenceCards = (chunkIds: string[]) =>
  invoke<EvidenceCard[]>('get_evidence_cards', { chunkIds });

// ── Index ───────────────────────────────────────────────────────────────

export const getIndexStats = () => invoke<IndexStats>("get_index_stats");

export const rebuildIndex = () => invoke<void>("rebuild_index");

// ── Query Log ───────────────────────────────────────────────────────────

export const getRecentQueries = (limit?: number) =>
  invoke<QueryLog[]>("get_recent_queries", { limit });

export const clearRecentQueries = () =>
  invoke<void>("clear_recent_queries");

// ── Hybrid Search ───────────────────────────────────────────────────────

export const hybridSearch = (queryText: string, limit?: number, offset?: number, filters?: SearchFilters) =>
  invoke<SearchResult>('hybrid_search', { queryText, filters, limit, offset });

// ── Embeddings ──────────────────────────────────────────────────────────

export const embedSource = (sourceId: string) =>
  invoke<EmbedResult>('embed_source', { sourceId });

export const rebuildEmbeddings = () =>
  invoke<EmbedResult>('rebuild_embeddings');

// ── Feedback ────────────────────────────────────────────────────────────

export const addFeedback = (chunkId: string, queryText: string, action: string) =>
  invoke<Feedback>('add_feedback', { chunkId, queryText, action });

export const getFeedbackForQuery = (queryText: string) =>
  invoke<Feedback[]>('get_feedback_for_query', { queryText });

export const deleteFeedback = (feedbackId: string) =>
  invoke<void>('delete_feedback', { feedbackId });

export interface MessageFeedback {
  id: string;
  messageId: string;
  conversationId: string;
  rating: number;
  note: string | null;
  createdAt: string;
}

/** Save message-level thumbs up/down. rating: +1 upvote, -1 downvote, 0 clear. */
export const setMessageFeedback = (
  messageId: string,
  conversationId: string,
  rating: number,
  note?: string,
) =>
  invoke<MessageFeedback>('set_message_feedback_cmd', {
    messageId,
    conversationId,
    rating,
    note: note ?? null,
  });

export const getMessageFeedback = (messageId: string) =>
  invoke<MessageFeedback | null>('get_message_feedback_cmd', { messageId });

// ── Sources (extra) ─────────────────────────────────────────────────────

export const getSource = (sourceId: string) =>
  invoke<Source>('get_source', { sourceId });

export interface SourceTreeNode {
  name: string;
  path: string;
  relativePath: string;
  kind: 'directory' | 'file';
  extension?: string | null;
  sizeBytes?: number | null;
  modifiedAt?: string | null;
  indexed: boolean;
  documentId?: string | null;
  chunkCount?: number | null;
  children?: SourceTreeNode[] | null;
  childrenTruncated: boolean;
}

export interface SourceTree {
  sourceId: string;
  rootPath: string;
  relativePath: string;
  nodes: SourceTreeNode[];
  totalEntries: number;
  truncated: boolean;
}

export const listSourceTree = (
  sourceId: string,
  relativePath?: string,
  depth?: number,
  limit?: number,
  offset = 0,
) => invoke<SourceTree>('list_source_tree_cmd', {
  sourceId,
  relativePath: relativePath ?? null,
  depth: depth ?? null,
  limit: limit ?? null,
  offset,
});

export const updateSource = (
  sourceId: string,
  includeGlobs: string[],
  excludeGlobs: string[],
  watchEnabled: boolean,
  rootPath?: string | null,
) => invoke<Source>('update_source', {
  sourceId,
  rootPath: rootPath ?? null,
  includeGlobs,
  excludeGlobs,
  watchEnabled,
});

// ── Privacy ─────────────────────────────────────────────────────────────

export const getPrivacyConfig = () =>
  invoke<PrivacyConfig>('get_privacy_config');

export const savePrivacyConfig = (config: PrivacyConfig) =>
  invoke<void>('save_privacy_config', { config });

// ── Embedder Config ──────────────────────────────────────────────────

export const getEmbedderConfig = () =>
  invoke<EmbedderConfig>('get_embedder_config_cmd');

export const saveEmbedderConfig = (config: EmbedderConfig) =>
  invoke<void>('save_embedder_config_cmd', { config });

export const testApiConnection = (apiKey: string, baseUrl: string, model: string, dimensions: number, connectionId?: string | null) =>
  invoke<boolean>('test_api_connection_cmd', { apiKey, baseUrl, model, dimensions, connectionId });

export const checkLocalModel = (localModel?: string, modelPath?: string) =>
  invoke<boolean>('check_local_model_cmd', { localModel, modelPath });

export const downloadLocalModel = (localModel?: string, modelPath?: string) =>
  progressStore.runDownload('modelDownload', () => invoke<void>('download_local_model_cmd', { localModel, modelPath }));

export const cancelModelDownload = () =>
  invoke<void>('cancel_model_download_cmd');

export const deleteLocalModel = (localModel?: string, modelPath?: string) =>
  invoke<void>('delete_local_model_cmd', { localModel, modelPath });

// ── File ────────────────────────────────────────────────────────────────

export const openFileInDefaultApp = (path: string) =>
  invoke<void>('open_file_in_default_app', { path });

export const showInFileExplorer = (path: string) =>
  invoke<void>('show_in_file_explorer', { path });

// ── Terminal ────────────────────────────────────────────────────────────

export type TerminalShell = string;

export interface ShellProfile {
  id: string;
  label: string;
  program: string;
  kind: string;
  distribution?: string | null;
}
export interface ShellDiscovery {
  profiles: ShellProfile[];
  defaultProfileId: string;
  warnings: string[];
}
export const discoverShellEnvironments = () =>
  invoke<ShellDiscovery>('discover_shell_environments_cmd');

export interface TerminalAppearance {
  source?: string | null;
  fontFamily?: string | null;
  fontSize?: number | null;
  fontWeight?: number | null;
  cursorStyle?: 'block' | 'underline' | 'bar' | null;
  theme?: Record<string, string>;
}

export const getTerminalAppearance = (shell: string, light: boolean) =>
  invoke<TerminalAppearance>('terminal_appearance_cmd', { shell, light });

export interface TerminalStartInput {
  cwd?: string | null;
  shell?: TerminalShell | string | null;
  rows?: number | null;
  cols?: number | null;
  conversationId?: string | null;
}

export interface TerminalSessionInfo {
  id: string;
  shell: string;
  cwd: string;
  processId?: number | null;
  workspaceOwner?: string | null;
  conversationId?: string | null;
}

export interface TerminalSessionSnapshot {
  session: TerminalSessionInfo;
  output: string;
  outputStart: number;
  outputEnd: number;
}

export interface TerminalEvent {
  sessionId: string;
  kind: 'data' | 'exit' | 'error' | 'detached';
  data?: string | null;
  outputStart?: number | null;
  outputEnd?: number | null;
  exitCode?: number | null;
  signal?: string | null;
}

export const startTerminalSession = (input: TerminalStartInput) =>
  invoke<TerminalSessionInfo>('terminal_start_session_cmd', { input });

export const writeTerminalSession = createTerminalInputWriter((sessionId, data) =>
  invoke<void>('terminal_write_session_cmd', { sessionId, data }));

export const resizeTerminalSession = (sessionId: string, rows: number, cols: number) =>
  invoke<void>('terminal_resize_session_cmd', { sessionId, rows, cols });

export const closeTerminalSession = (sessionId: string) =>
  invoke<void>('terminal_close_session_cmd', { sessionId });

export const selectTerminalSession = (sessionId: string, conversationId: string) =>
  invoke<TerminalSessionInfo>('terminal_select_session_cmd', { sessionId, conversationId });

export const snapshotTerminalSession = (sessionId: string, maxChars = 24_000) =>
  invoke<TerminalSessionSnapshot>('terminal_snapshot_session_cmd', { sessionId, maxChars });

export const listTerminalSessions = (conversationId?: string) =>
  invoke<TerminalSessionInfo[]>('terminal_list_sessions_cmd', { conversationId: conversationId ?? null });

// ── Browser Workspace ─────────────────────────────────────────────────

export type BrowserControlOwner =
  | { type: 'none' }
  | { type: 'user' }
  | { type: 'agent'; callId: string };

export interface BrowserBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface BrowserTabInfo {
  id: string;
  sessionId: string;
  url: string;
  title: string;
  active: boolean;
  loading: boolean;
  status: string;
}

export interface BrowserSessionInfo {
  id: string;
  conversationId?: string | null;
  profileId: string;
  activeTabId?: string | null;
  tabs: BrowserTabInfo[];
  controlOwner: BrowserControlOwner;
  workspaceVisible: boolean;
  cleanupPending: boolean;
  visibilityRevision: number;
  visibilityRequested: boolean;
  visibilityRequestRevision?: number | null;
}

export interface BrowserCreateInput {
  conversationId?: string | null;
  profileId?: string | null;
  url?: string | null;
  openInitialUrlOnReuse?: boolean;
  bounds?: BrowserBounds | null;
}

export interface BrowserEvent {
  kind: string;
  payload: Record<string, unknown>;
  sequence?: number;
}

export interface BrowserElementArtifact {
  kind: 'element';
  url: string;
  title: string;
  ref: string;
  tag: string;
  role: string;
  name: string;
  href?: string | null;
  inputType?: string | null;
  bounds: BrowserBounds;
  locatorFingerprint: Record<string, string | null | undefined>;
  userEpoch: number;
}

export interface BrowserRegionArtifact {
  kind: 'region';
  capture: 'coordinatesOnly';
  url: string;
  title: string;
  bounds: BrowserBounds;
  userEpoch: number;
}

export type BrowserPickArtifact = BrowserElementArtifact | BrowserRegionArtifact;

export const createBrowserSession = (input: BrowserCreateInput) =>
  invoke<BrowserSessionInfo>('browser_create_session_cmd', { input });

export const listBrowserSessions = () =>
  invoke<BrowserSessionInfo[]>('browser_list_sessions_cmd');

export const activeBrowserSession = (conversationId: string) =>
  invoke<BrowserSessionInfo | null>('browser_active_session_cmd', { conversationId });

export const openBrowserTab = (sessionId: string, url: string, bounds?: BrowserBounds | null) =>
  invoke<BrowserTabInfo>('browser_open_tab_cmd', { sessionId, url, bounds: bounds ?? null });

export const openBrowserPopup = (
  sessionId: string,
  sourceTabId: string,
  url: string,
  bounds?: BrowserBounds | null,
) => invoke<BrowserTabInfo>('browser_open_popup_cmd', {
  sessionId,
  sourceTabId,
  url,
  bounds: bounds ?? null,
});

export const navigateBrowserTab = (sessionId: string, tabId: string, url: string) =>
  invoke<BrowserTabInfo>('browser_navigate_cmd', { sessionId, tabId, url });

export const activateBrowserTab = (sessionId: string, tabId: string) =>
  invoke<BrowserSessionInfo>('browser_activate_tab_cmd', { sessionId, tabId });

export const setBrowserBounds = (
  sessionId: string,
  bounds: BrowserBounds,
  visible: boolean,
  visibilityRevision: number,
) => invoke<void>('browser_set_bounds_cmd', {
  sessionId,
  bounds,
  visible,
  visibilityRevision,
});

export const goBackBrowserTab = (sessionId: string, tabId: string) =>
  invoke<void>('browser_go_back_cmd', { sessionId, tabId });

export const goForwardBrowserTab = (sessionId: string, tabId: string) =>
  invoke<void>('browser_go_forward_cmd', { sessionId, tabId });

export const reloadBrowserTab = (sessionId: string, tabId: string) =>
  invoke<void>('browser_reload_cmd', { sessionId, tabId });

export const stopBrowserTab = (sessionId: string, tabId: string) =>
  invoke<void>('browser_stop_cmd', { sessionId, tabId });

export const beginBrowserElementPick = (sessionId: string, tabId: string) =>
  invoke<void>('browser_begin_element_pick_cmd', { sessionId, tabId });

export const beginBrowserRegionPick = (sessionId: string, tabId: string) =>
  invoke<void>('browser_begin_region_pick_cmd', { sessionId, tabId });

export const takeBrowserPick = (sessionId: string, tabId: string) =>
  invoke<BrowserPickArtifact | null>('browser_take_pick_cmd', { sessionId, tabId });

export const selectedBrowserText = (sessionId: string, tabId: string) =>
  invoke<string>('browser_selected_text_cmd', { sessionId, tabId });

export const acquireBrowserControl = (sessionId: string, owner: 'user' | 'none') =>
  invoke<BrowserSessionInfo>('browser_acquire_control_cmd', { sessionId, owner });

export const closeBrowserTab = (sessionId: string, tabId: string) =>
  invoke<BrowserSessionInfo | null>('browser_close_tab_cmd', { sessionId, tabId });

export const closeBrowserSession = (sessionId: string) =>
  invoke<void>('browser_close_session_cmd', { sessionId });

export interface FilePreview {
  path: string;
  displayName: string;
  sourceId: string | null;
  agentEditAllowed?: boolean;
  officeSourceSha256?: string;
  canRenderPdfPage?: boolean;
  sourceName: string;
  extension: string;
  mimeType: string;
  kind: 'markdown' | 'text' | 'code' | 'document' | 'binary' | string;
  language?: string | null;
  content?: string | null;
  encoding?: string | null;
  editable: boolean;
  sizeBytes: number;
  modifiedAt?: string | null;
  hash: string;
  lineCount: number;
  firstLine?: number;
  truncated: boolean;
  warning?: string | null;
  structuredPreview?: StructuredPreview | null;
  renderedPreview?: RenderedPreview | null;
  capabilities?: PreviewCapabilities | null;
}

export interface PreviewCapabilities {
  canRenderStructured: boolean;
  canExtractText: boolean;
  needsExternalRuntime: boolean;
  structuredUnavailableReason?: string | null;
}

export type StructuredPreview = DocumentStructuredPreview | WorkbookStructuredPreview;

export interface DocumentStructuredPreview {
  type: 'document';
  blocks: DocumentPreviewBlock[];
  assets: PreviewAsset[];
}

export interface WorkbookStructuredPreview {
  type: 'workbook';
  sheets: WorkbookPreviewSheet[];
  limits: WorkbookPreviewLimits;
  truncated: boolean;
}

export type DocumentPreviewBlock =
  | { type: 'slide'; number: number; text: string; notes: string; slideCount?: number; layout?: import('../features/preview/SlideDeck').SlideLayout }
  | DocumentHeadingBlock
  | DocumentParagraphBlock
  | DocumentListBlock
  | DocumentTableBlock
  | DocumentImageBlock
  | DocumentSectionBlock
  | { type: 'wordPart'; id: string; part: string; blocks: DocumentPreviewBlock[] }
  | DocumentPageBreakBlock
  | DocumentUnsupportedBlock;

export interface DocumentHeadingBlock {
  sourceParagraph?: number;
  format?: DocumentParagraphFormat;
  type: 'heading';
  level: number;
  runs: DocumentPreviewRun[];
  alignment?: string | null;
}

export interface DocumentParagraphBlock {
  extractedLineStart?: number;
  extractedLineEnd?: number;
  format?: DocumentParagraphFormat;
  sourceParagraph?: number;
  type: 'paragraph';
  runs: DocumentPreviewRun[];
  alignment?: string | null;
}

export interface DocumentListBlock {
  type: 'list';
  ordered: boolean;
  level: number;
  items: DocumentPreviewListItem[];
}

export interface DocumentTableBlock {
  sourceTable?: number;
  columns?: number[];
  type: 'table';
  rows: DocumentPreviewTableRow[];
}

export interface DocumentImageBlock {
  type: 'image';
  assetId: string;
  sourceParagraph?: number;
  width?: number;
  alignment?: string;
  alt?: string | null;
}

export interface DocumentSectionBlock {
  type: 'wordSection';
  parts: Record<string, string>;
  titlePage: boolean;
  evenOdd: boolean;
  continuous: boolean;
  width?: number | null;
  height?: number | null;
  margins?: [number, number, number, number] | null;
}

export interface DocumentParagraphFormat {
  before?: number | null;
  after?: number | null;
  left?: number | null;
  right?: number | null;
  firstLine?: number | null;
  line?: number | null;
  lineRule?: string | null;
}

export interface DocumentPageBreakBlock {
  type: 'pageBreak';
}

export interface DocumentUnsupportedBlock {
  type: 'unsupported';
  message: string;
}

export interface DocumentPreviewRun {
  text: string;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  color?: string | null;
  backgroundColor?: string | null;
  fontSize?: string | null;
  hyperlink?: string | null;
  fontPoints?: number;
  fontFamily?: string;
  strike?: boolean;
  verticalAlign?: string;
  inlineImage?: Pick<DocumentImageBlock, 'assetId' | 'alt' | 'width'>;
  pageField?: 'PAGE' | 'NUMPAGES';
}

export interface DocumentPreviewListItem {
  sourceParagraph?: number;
  format?: DocumentParagraphFormat;
  runs: DocumentPreviewRun[];
}

export interface DocumentPreviewTableRow {
  sourceRow?: number;
  header?: boolean;
  cells: DocumentPreviewTableCell[];
}

export interface DocumentPreviewTableCell {
  blocks: DocumentPreviewBlock[];
  rowSpan?: number;
  colSpan?: number;
  fill?: string;
  verticalAlign?: string;
}

export interface PreviewAsset {
  id: string;
  kind: string;
  mimeType: string;
  path: string;
  width?: number | null;
  height?: number | null;
}

export interface WorkbookPreviewLimits {
  maxSheets: number;
  maxRows: number;
  maxColumns: number;
}

export type WorkbookWindow = [sheet: number, row: number, column: number];

export interface WorkbookCellStyle {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  wrap?: boolean;
  fontSize?: number | null;
  color?: string | null;
  background?: string | null;
  horizontal?: string | null;
  vertical?: string | null;
  numberFormat?: string | null;
  borders?: number;
}

export interface WorkbookPreviewSheet {
  name: string;
  index: number;
  startRow?: number;
  startColumn?: number;
  originRow?: number;
  originColumn?: number;
  loaded?: boolean;
  hidden?: boolean;
  rowHeights?: Record<number, number>;
  columnWidths?: Record<number, number>;
  styles?: Record<number, WorkbookCellStyle>;
  rowCount: number;
  columnCount: number;
  previewRowCount: number;
  previewColumnCount: number;
  cells: WorkbookPreviewCell[];
  mergedRanges: WorkbookPreviewMergedRange[];
  truncated: boolean;
}

export interface WorkbookPreviewCell {
  row: number;
  column: number;
  value: string;
  dataType: string;
  formula?: string | null;
  display?: string | null;
  style?: number;
}

export interface WorkbookPreviewMergedRange {
  startRow: number;
  startColumn: number;
  endRow: number;
  endColumn: number;
}

export interface RenderedPreviewPage {
  page: number;
  path: string;
}

export interface RenderedPreview {
  kind: 'office-pages' | string;
  dpi: number;
  pageCount: number;
  truncated: boolean;
  pages: RenderedPreviewPage[];
}

export interface FileSaveResult {
  preview: FilePreview;
  checkpointId: string;
  bytesWritten: number;
  reindexStatus: string;
  reindexDetail?: string | null;
}

export type { WorkflowCatalogTask, WorkflowCatalogTemplate } from '../types/workflows';

export const previewFile = (path: string, conversationId?: string, verifyContentHash = false, startLine?: number, focusSlide?: number, sheetWindow?: WorkbookWindow) =>
  invoke<FilePreview>('preview_file_cmd', {
    path,
    conversationId: conversationId ?? null,
    ...(verifyContentHash ? { verifyContentHash: true } : {}),
    ...(startLine ? { startLine } : {}),
    ...(focusSlide ? { focusSlide } : {}),
    ...(sheetWindow ? { sheetWindow } : {}),
  });

export const saveTextFile = (
  path: string,
  content: string,
  expectedHash?: string | null,
) =>
  invoke<FileSaveResult>('save_text_file_cmd', {
    input: {
      path,
      content,
      expectedHash: expectedHash ?? null,
    },
  });

export interface SaveGeneratedImageInput {
  outputPath: string;
  sourcePath?: string | null;
  dataUrl?: string | null;
  mediaType?: string | null;
}

export interface SaveGeneratedImageResult {
  path: string;
  bytesWritten: number;
}

export const readInlineImageDataUrl = (path: string, conversationId: string | null) =>
  invoke<string>('read_inline_image_data_url_cmd', { path, conversationId });

export const readGeneratedImageDataUrl = (path: string, mediaType?: string | null) =>
  invoke<string>('read_generated_image_data_url_cmd', {
    path,
    mediaType: mediaType ?? null,
  });

export const saveGeneratedImage = (input: SaveGeneratedImageInput) =>
  invoke<SaveGeneratedImageResult>('save_generated_image_cmd', { input });

// ── Index (extra) ───────────────────────────────────────────────────────

export const optimizeFtsIndex = () =>
  invoke<void>('optimize_fts_index');

// ── Watcher ─────────────────────────────────────────────────────────────

export interface WatchedSourceInfo {
  sourceId: string;
  rootPath: string;
}

export const startWatching = (sourceId: string) =>
  invoke<void>('start_watching', { sourceId });

export const stopWatching = (sourceId: string) =>
  invoke<void>('stop_watching', { sourceId });

export const getWatcherStatus = () =>
  invoke<WatchedSourceInfo[]>('get_watcher_status');

// ── Personas ─────────────────────────────────────────────────────────────

export interface PersonaProfile {
  id: string;
  name: string;
  description: string;
  instructions: string;
  enabled: boolean;
  builtin?: boolean;
  defaultSkillIds?: string[];
  createdAt?: string;
  updatedAt?: string;
}

export interface SavePersonaInput {
  id?: string | null;
  name: string;
  description: string;
  instructions: string;
  enabled: boolean;
  defaultSkillIds: string[];
}

export const listPersonas = () =>
  invoke<PersonaProfile[]>('list_personas_cmd');

export const savePersona = (input: SavePersonaInput) =>
  invoke<PersonaProfile>('save_persona_cmd', { input });

export const deletePersona = (id: string) =>
  invoke<void>('delete_persona_cmd', { id });

export const togglePersona = (id: string, enabled: boolean) =>
  invoke<void>('toggle_persona_cmd', { id, enabled });

// ── Agent Config ────────────────────────────────────────────────────────

export interface CodexRateLimitWindow {
  usedPercent: number | null;
  windowDurationMins: number | null;
  resetsAt: number | null;
}

export interface CodexRateLimitBucket {
  id: string;
  name: string | null;
  planType: string | null;
  primary: CodexRateLimitWindow | null;
  secondary: CodexRateLimitWindow | null;
}

export interface CodexAccountIdentity {
  accountType: string;
  email: string | null;
  planType: string | null;
}

export interface CodexAccountUsage {
  lifetimeTokens: number | null;
  currentStreakDays: number | null;
}

export interface CodexLoginDescriptor {
  loginId: string;
  kind: 'browser' | 'deviceCode';
  authUrl: string | null;
  verificationUrl: string | null;
  userCode: string | null;
}

export interface CodexLoginCompletion {
  success: boolean;
  error: string | null;
}

export interface CodexAccountSnapshot {
  available: boolean;
  runtimeVersion: string | null;
  errorCode: string | null;
  requiresOpenaiAuth: boolean | null;
  account: CodexAccountIdentity | null;
  rateLimits: CodexRateLimitBucket[];
  usage: CodexAccountUsage | null;
  pendingLogin: CodexLoginDescriptor | null;
  lastLogin: CodexLoginCompletion | null;
}

export const getCodexAccountSnapshot = async () => {
  const snapshot = await accountSnapshotRequest('openai_codex', () => invoke<CodexAccountSnapshot>('get_codex_account_snapshot_cmd'));
  if (snapshot.available) reconcileSubscriptionAccount('openai_codex', snapshot.account ? `${snapshot.account.accountType}:${snapshot.account.email}` : null);
  return snapshot;
};

export const startCodexAccountLogin = (kind: 'browser' | 'deviceCode') => {
  invalidateAccountSnapshot('openai_codex');
  invalidateSubscriptionModels('openai_codex');
  return invoke<CodexLoginDescriptor>('start_codex_account_login_cmd', { kind });
};

export const cancelCodexAccountLogin = async (loginId: string) => {
  invalidateAccountSnapshot('openai_codex');
  try { await invoke<void>('cancel_codex_account_login_cmd', { loginId }); }
  finally { invalidateAccountSnapshot('openai_codex'); }
};

export const logoutCodexAccount = async () => {
  invalidateAccountSnapshot('openai_codex');
  const snapshot = await invoke<CodexAccountSnapshot>('logout_codex_account_cmd');
  invalidateAccountSnapshot('openai_codex');
  reconcileSubscriptionAccount('openai_codex', null);
  return snapshot;
};

export interface CopilotModelSummary {
  supportsReasoningEffort?: boolean | null;
  serviceTiers?: import('../features/models/modelChoices').ServiceTier[];
  contextTiers?: { id: 'default' | 'long_context'; promptTokenLimit: number | null }[];
  contextWindow?: number;
  id: string;
  name: string;
  reasoningEfforts: string[];
}

export interface CopilotQuotaSnapshot {
  id: string;
  remainingPercent: number | null;
  resetDate: string | null;
  unlimited: boolean;
}

export interface CopilotAccountSnapshot {
  available: boolean;
  runtimeVersion: string | null;
  errorCode: string | null;
  authenticated: boolean;
  entitlementVerified: boolean;
  catalogRead?: boolean;
  authType: string | null;
  login: string | null;
  host: string | null;
  models: CopilotModelSummary[];
  quotas: CopilotQuotaSnapshot[];
  loginPending: boolean;
  loginError: string | null;
}

export const getCopilotAccountSnapshot = async () => {
  const snapshot = await accountSnapshotRequest('github_copilot', () => invoke<CopilotAccountSnapshot>('get_copilot_account_snapshot_cmd'));
  if (snapshot.available) reconcileSubscriptionAccount('github_copilot',
    snapshot.authenticated ? `${snapshot.host}:${snapshot.login}` : null,
    snapshot.catalogRead || snapshot.entitlementVerified ? snapshot.models : undefined);
  return snapshot;
};

export const listSubscriptionModels = loadSubscriptionModels;

export const startCopilotAccountLogin = () => {
  invalidateAccountSnapshot('github_copilot');
  invalidateSubscriptionModels('github_copilot');
  return invoke<void>('start_copilot_account_login_cmd');
};

export const cancelCopilotAccountLogin = async () => {
  invalidateAccountSnapshot('github_copilot');
  try { await invoke<void>('cancel_copilot_account_login_cmd'); }
  finally { invalidateAccountSnapshot('github_copilot'); }
};

// Chat, Settings and Computer Use often mount together. Share only the read
// in flight, never retain a list containing credentials after it settles.
let configRead: Promise<AgentConfig[]> | undefined;
export const listAgentConfigs = () => {
  if (configRead) return configRead;
  const request = invoke<AgentConfig[]>('list_agent_configs_cmd').finally(() => {
    if (configRead === request) configRead = undefined;
  });
  configRead = request;
  return request;
};

const configListeners = new Set<() => void>();
let stopConfigEvents: (() => void) | undefined;
export const onAgentConfigsChanged = (changed: () => void) => {
  configListeners.add(changed);
  stopConfigEvents ??= connectEventSubscriptions([
    active => listen('agent-configs-changed', () => {
      if (!active()) return;
      configRead = undefined;
      invalidatePickerReads();
      desktopModelChoices.invalidate();
      configListeners.forEach(listener => listener());
    }),
  ], () => {}).stop;
  return () => {
    configListeners.delete(changed);
    if (!configListeners.size) {
      stopConfigEvents?.();
      stopConfigEvents = undefined;
    }
  };
};

export const saveAgentConfig = async (config: SaveAgentConfigInput) => {
  const generation = desktopModelChoices.generation();
  const result = await invoke<AgentConfig>('save_agent_config_cmd', { config });
  if (generation === desktopModelChoices.generation()) {
    configRead = undefined;
    invalidatePickerReads();
    desktopModelChoices.invalidate();
  }
  return result;
};

export const deleteAgentConfig = async (id: string) => {
  await invoke<void>('delete_agent_config_cmd', { id });
  configRead = undefined;
  invalidateExternalAgentCatalogs({ agentConfigId: id });
};

export const setDefaultAgentConfig = async (id: string) => {
  await invoke<void>('set_default_agent_config_cmd', { id });
  configRead = undefined;
};

export const getSettingsSchemaStateV2 = () =>
  invoke<SettingsSchemaStateV2>('get_settings_schema_state_v2_cmd');

export const listSettingsProfilesV2 = () =>
  invoke<SettingsProfileV2[]>('list_settings_profiles_v2_cmd');

export const saveSettingsProfileV2 = (
  profile: SettingsProfileV2,
  expectedRevision?: number | null,
) =>
  invoke<SettingsProfileV2>('save_settings_profile_v2_cmd', {
    profile,
    expectedRevision: expectedRevision ?? null,
  });

export const saveCapabilityBindingV2 = (
  scope: SettingsScopeV2,
  capabilityId: string,
  binding: CapabilityBindingV2,
  expectedProfileRevision: number,
) => invoke<SettingsProfileV2>('save_capability_binding_v2_cmd', {
  scope,
  capabilityId,
  binding,
  expectedProfileRevision,
});

export const deleteVisionObservationCache = (
  attachmentHash: string,
  profileHash?: string | null,
) => invoke<number>('delete_vision_observation_cache_cmd', {
  attachmentHash,
  profileHash: profileHash ?? null,
});

export const clearVisionObservationCache = () =>
  invoke<number>('clear_vision_observation_cache_cmd');

export const migrateSettingsSchemaV2 = () =>
  invoke<SettingsMigrationReportV2>('migrate_settings_schema_v2_cmd');

export const rollbackSettingsSchemaV2 = () =>
  invoke<boolean>('rollback_settings_schema_v2_cmd');

export const getCapabilityRegistryProjection = (scope: RegistryScope = {}) =>
  invoke<CapabilityRegistryProjection>('get_capability_registry_projection_cmd', { scope });

export const setCapabilityRegistryReadMode = (
  capabilityId: string,
  scope: SettingsScopeV2,
  mode: RegistryReadMode,
  expectedRevision: number,
) => invoke<RegistryActivationRecord>('set_capability_registry_read_mode_cmd', {
  capabilityId,
  scope,
  mode,
  expectedRevision,
});

export const testAgentConnection = (config: SaveAgentConfigInput) =>
  invoke<ProviderModelCatalogSnapshot>('test_agent_connection_cmd', { config });

export const importGithubCopilotApiToken = () =>
  invoke<string>('import_github_copilot_api_token_cmd');

export const refreshProviderModelCatalog = async (config: SaveAgentConfigInput, manual = true) => {
  const snapshot = await invoke<ProviderModelCatalogSnapshot>('refresh_provider_model_catalog_cmd', { config });
  if (manual && snapshot?.liveDiscoverySucceeded) desktopModelChoices.invalidate();
  return snapshot;
};

export const listProviderPresets = () =>
  invoke<ProviderPreset[]>('list_provider_presets_cmd');

export const listWorkflowTemplates = () =>
  invoke<WorkflowCatalogTemplate[]>('list_workflow_templates_cmd');

export const listWorkflowPackages = (projectId?: string) =>
  invoke<import('../types/workflows').WorkflowPackageCatalog>('list_workflow_packages_cmd', { projectId: projectId || null });

function notifyScheduleChange<T>(value: T): T {
  window.dispatchEvent(new Event('nexa:schedules-changed'));
  return value;
}

export const saveWorkflowAutomation = (input: SaveWorkflowAutomationInput) => {
  const { scheduleConfig, recipe, expectedRevision, ...coreInput } = input;
  return invoke<WorkflowAutomation>('save_workflow_automation_cmd', {
    input: coreInput,
    scheduleConfig: scheduleConfig ?? null,
    recipe: recipe ?? null,
    expectedRevision: expectedRevision ?? null,
  }).then(notifyScheduleChange);
};

export const previewWorkflowAuthoring = (input: SaveWorkflowAutomationInput) => {
  const { scheduleConfig, recipe, expectedRevision: _expectedRevision, ...coreInput } = input;
  return invoke<import('../types/workflows').WorkflowAuthoringPreview>('preview_workflow_authoring_cmd', { input: coreInput, scheduleConfig: scheduleConfig ?? null, recipe: recipe ?? null });
};

export const previewSavedWorkflowRun = (id: string, inputs?: import('../types/workflows').WorkflowInputs) =>
  invoke<import('../types/workflows').WorkflowAuthoringPreview>('preview_saved_workflow_run_cmd', { id, inputs: inputs ?? null });

export const listWorkflowRunHistory = (id: string, before?: string, limit = 25) =>
  invoke<import('../types/workflows').WorkflowRunHistoryEntry[]>('list_workflow_run_history_cmd', { id, before: before ?? null, limit });

export const getWorkflowRunSnapshot = (runId: string) =>
  invoke<import('../types/workflows').WorkflowRunSnapshot | null>('get_workflow_run_snapshot_cmd', { runId });

export const listWorkflowAutomations = () =>
  invoke<WorkflowAutomation[]>('list_workflow_automations_cmd');

export const getAgentTaskRunSummary = (runId: string) =>
  invoke<AgentTaskRunListItem | null>('get_agent_task_run_summary_cmd', { runId });

export const deleteWorkflowAutomation = (id: string) =>
  invoke<void>('delete_workflow_automation_cmd', { id }).then(notifyScheduleChange);

export const setWorkflowAutomationEnabled = (id: string, enabled: boolean) =>
  invoke<WorkflowAutomation>('set_workflow_automation_enabled_cmd', { id, enabled }).then(notifyScheduleChange);

export const listDueWorkflowAutomations = (now?: string | null) =>
  invoke<WorkflowAutomationDueRun[]>('list_due_workflow_automations_cmd', { now: now ?? null });

export const previewWorkflowAutomationPrompt = (id: string) =>
  invoke<string>('preview_workflow_automation_prompt_cmd', { id });

export const previewWorkflowAutomationSchedule = (
  cron: string,
  timezone: string,
  after?: string | null,
  limit = 5,
) => invoke<WorkflowSchedulePreview>('preview_workflow_automation_schedule_cmd', {
  cron,
  timezone,
  after: after ?? null,
  limit,
});

export const prepareWorkflowAutomationDelivery = (id: string) =>
  invoke<TaskOrchestratorDeliveryEnvelope>('prepare_workflow_automation_delivery_cmd', { id });

export const prepareDueWorkflowAutomationDelivery = (id: string, now?: string | null) =>
  invoke<TaskOrchestratorDeliveryEnvelope>('prepare_due_workflow_automation_delivery_cmd', {
    id,
    now: now ?? null,
  });

export const queueWorkflowAutomationDelivery = (id: string, summary?: string | null) =>
  invoke<TaskOrchestratorExecutionTicket>('queue_workflow_automation_delivery_cmd', {
    id,
    summary: summary ?? null,
  });

export const startWorkflowAutomationRun = (
  id: string,
  conversationId?: string | null,
  summary?: string | null,
  options?: import('../types/workflows').WorkflowRunOptions,
) => invoke<TaskOrchestratorWorkflowStartOutcome>('start_workflow_automation_run_cmd', {
  id,
  conversationId: conversationId ?? null,
  summary: summary ?? null,
  options: options ?? null,
});

export const queueDueWorkflowAutomationDelivery = (
  id: string,
  now?: string | null,
  summary?: string | null,
) =>
  invoke<TaskOrchestratorExecutionTicket>('queue_due_workflow_automation_delivery_cmd', {
    id,
    now: now ?? null,
    summary: summary ?? null,
  });

export const startDueWorkflowAutomationRun = (
  id: string,
  now?: string | null,
  conversationId?: string | null,
  summary?: string | null,
) =>
  invoke<TaskOrchestratorWorkflowStartOutcome>('start_due_workflow_automation_run_cmd', {
    id,
    now: now ?? null,
    conversationId: conversationId ?? null,
    summary: summary ?? null,
  });

export const listWorkflowAutomationApprovals = () =>
  invoke<WorkflowAutomationRun[]>('list_workflow_automation_approvals_cmd');

export const approveWorkflowAutomationRun = (
  runId: string,
  conversationId?: string | null,
) => invoke<TaskOrchestratorWorkflowLaunch>('approve_workflow_automation_run_cmd', {
  runId,
  conversationId: conversationId ?? null,
});

export const denyWorkflowAutomationRun = (runId: string) =>
  invoke<WorkflowAutomationRun>('deny_workflow_automation_run_cmd', { runId });

export const recordWorkflowAutomationRun = (
  automationId: string,
  status: string,
  taskRunId?: string | null,
  summary?: string | null,
) => invoke<WorkflowAutomationRun>('record_workflow_automation_run_cmd', {
  automationId,
  taskRunId: taskRunId ?? null,
  status,
  summary: summary ?? null,
});

export const listWorkflowAutomationSchedulerEvents = (
  automationId?: string | null,
  limit?: number | null,
) =>
  invoke<WorkflowAutomationSchedulerEvent[]>('list_workflow_automation_scheduler_events_cmd', {
    automationId: automationId ?? null,
    limit: limit ?? null,
  });

export const listWorkflowAutomationSchedulerEventsForTaskRun = (
  taskRunId: string,
  limit?: number | null,
) =>
  invoke<WorkflowAutomationSchedulerEvent[]>('list_workflow_automation_scheduler_events_for_task_run_cmd', {
    taskRunId,
    limit: limit ?? null,
  });

export const exportWorkflowAutomationTrajectory = (
  workflowRunId: string,
  redactionProfile?: TrajectoryRedactionProfile,
) =>
  invoke<Trajectory>('export_workflow_automation_trajectory_cmd', {
    workflowRunId,
    redactionProfile,
  });

// ── Conversations ───────────────────────────────────────────────────────

export const createConversation = (
  provider: string,
  model: string,
  systemPrompt?: string,
  projectId?: string,
  personaId?: string | null,
) =>
  invoke<Conversation>('create_conversation_cmd', {
    provider,
    model,
    systemPrompt,
    projectId,
    personaId: personaId ?? null,
  });

export const createConversationWithContext = (
  provider: string,
  model: string,
  systemPrompt?: string,
  collectionContext?: Conversation['collectionContext'],
  projectId?: string,
  personaId?: string | null,
) => invoke<Conversation>('create_conversation_cmd', {
  provider,
  model,
  systemPrompt,
  collectionContext,
  projectId,
  personaId: personaId ?? null,
});

export const listConversations = () => invoke<Conversation[]>('list_conversations_cmd');

export const listArchivedConversations = () =>
  invoke<Conversation[]>('list_archived_conversations_cmd');

export const getConversation = (id: string) =>
  invoke<[Conversation, ConversationMessage[]]>('get_conversation_cmd', { id });

export const conversationGoal = (
  conversationId: string,
  action: import('./goalContext').GoalControl = 'status',
  goalId?: string,
) => invoke<{ goal: import('./goalContext').GoalSnapshot | null }>(
  'conversation_goal_cmd', { conversationId, action, goalId },
);

export const getConversationTurns = (conversationId: string) =>
  invoke<ConversationTurn[]>('get_conversation_turns_cmd', { conversationId });

export const getConversationTimelinePage = (conversationId: string, request: import('./conversationTimeline').TimelinePageRequest = {}) =>
  invoke<import('../types/conversation').ConversationTimelinePage>('get_conversation_timeline_page_cmd', { conversationId, ...request });

export const getConversationTimelineDetails = (conversationId: string, anchorMessageId: string) =>
  invoke<import('../types/conversation').ConversationTimelineDetails>('get_conversation_timeline_details_cmd', { conversationId, anchorMessageId });

export const listInteractionRequests = (
  conversationId: string | null = null,
  includeTerminal = false,
) => invoke<InteractionRequest[]>('list_interaction_requests_cmd', {
  conversationId,
  includeTerminal,
});

export const getInteractionRequest = (interactionId: string) =>
  invoke<InteractionRequest>('get_interaction_request_cmd', { interactionId });

export const markInteractionPresented = (interactionId: string) =>
  invoke<InteractionRequest>('mark_interaction_presented_cmd', { interactionId });

export const markInteractionPartiallyAnswered = (interactionId: string) =>
  invoke<InteractionRequest>('mark_interaction_partially_answered_cmd', { interactionId });

export const appendInteractionSupplement = (interactionId: string, content: string) =>
  invoke<ConversationMessage>('append_interaction_supplement_cmd', { interactionId, content });

export const submitInteractionResponse = (input: SubmitInteractionResponse) =>
  invoke<InteractionResponse>('submit_interaction_response_cmd', { input });

export const getInteractionResponse = (interactionId: string) =>
  invoke<InteractionResponse>('get_interaction_response_cmd', { interactionId });

export const acknowledgeInteraction = (interactionId: string) =>
  invoke<InteractionRequest>('acknowledge_interaction_cmd', { interactionId });

export const cancelInteraction = (interactionId: string) =>
  invoke<InteractionRequest>('cancel_interaction_cmd', { interactionId });

export const supersedeInteraction = (interactionId: string) =>
  invoke<InteractionRequest>('supersede_interaction_cmd', { interactionId });

export const failInteraction = (interactionId: string) =>
  invoke<InteractionRequest>('fail_interaction_cmd', { interactionId });

export const getAgentTaskRuns = (conversationId: string) =>
  invoke<AgentTaskRun[]>('get_agent_task_runs_cmd', { conversationId });

export const listRecentAgentTaskRuns = (limit = 50) =>
  invoke<AgentTaskRunListItem[]>('list_recent_agent_task_runs_cmd', { limit });

export const listAgentTaskRunSummaries = (
  limit = 25,
  cursor: AgentTaskRunPageCursor | null = null,
  status: string | null = null,
  projectId: string | null = null,
) => invoke<AgentTaskRunSummaryPage>('list_agent_task_run_summaries_cmd', {
  limit,
  cursor,
  status,
  projectId,
});

export const getAgentTaskRunEvents = (runId: string) =>
  invoke<AgentTaskRunEvent[]>('get_agent_task_run_events_cmd', { runId });

export const getAgentTaskRunPlan = (runId: string) =>
  invoke<Record<string, unknown> | null>('get_agent_task_run_plan_cmd', { runId });

export const refineChatDraft = (connectionId: string, model: string, draft: string) =>
  invoke<string>('refine_chat_draft_cmd', {connectionId, modelSelection: {model}, draft});

export interface DatabaseStorageStats { protection?: 'legacy'|'encrypted'|'pending'|'deferred'|null; allocatedBytes: number; reusableBytes: number; optimizationTempBytes: number; mainFileBytes: number | null; walBytes: number | null }
export const getDatabaseStorageStats = () => invoke<DatabaseStorageStats>('get_database_storage_stats_cmd');
export interface StorageDetail { path: string; table: string | null; bytes: number; cleanup: string }
export interface StorageUsage { agentAccess?: boolean; totalBytes: number; categories: { id: string; bytes: number; details?: StorageDetail[] }[]; partial: boolean; activeConversations: number; archivedConversations: number; database: DatabaseStorageStats }
export interface ConversationStorageCursor { id: string; updatedAt: string }
export interface ConversationStorageEntry extends ConversationStorageCursor { title: string; archivedAt: string | null }
export interface ConversationStoragePage { entries: ConversationStorageEntry[]; next: ConversationStorageCursor | null }
export interface StorageOptimization {
  protectedFields?: number;
  packedEntries: number;
  packedBytes: number;
  reclaimedBytes: number;
  status: 'complete' | 'inUse' | 'lowSpace' | 'pendingCheckpoint';
}
export interface StorageService {
  protect?: (enabled:boolean) => Promise<void>;
  optimize: () => Promise<StorageOptimization>;
  setReportAccess?: (allowed: boolean) => Promise<void>;
  usage: () => Promise<StorageUsage>;
  page: (scope: string, cursor?: ConversationStorageCursor | null) => Promise<ConversationStoragePage>;
  archive: (ids: string[]) => Promise<number>;
  remove: (ids: string[]) => Promise<number>;
}
export const storageService: StorageService = {
  protect: enabled => invoke('schedule_database_protection_cmd',{enabled}),
  optimize: () => invoke('optimize_local_storage_cmd'),
  setReportAccess: allowed => invoke('set_storage_report_access_cmd', { allowed }),
  usage: () => invoke('get_storage_usage_cmd'),
  page: (scope, cursor) => invoke('get_conversation_storage_page_cmd', { scope, cursor }),
  archive: ids => invoke('archive_conversations_batch_cmd', { ids }),
  remove: ids => invoke('delete_conversations_batch_cmd', { ids }),
};

export const getAgentTaskHistory = (runId: string, includeDeveloper = false) =>
  invoke<import('./streaming/taskCenterHistory').TaskCenterHistoryItem[]>(
    'get_agent_task_history_cmd', { runId, includeDeveloper },
  );

export const getAgentRunEvents = (runId: string, afterEventSeq?: number) =>
  invoke<AgentRunEvent[]>('get_agent_run_events_cmd', { runId, afterEventSeq });

export type CompanionState =
  | 'idle'
  | 'thinking'
  | 'searching'
  | 'browsing'
  | 'readingFiles'
  | 'runningTool'
  | 'coding'
  | 'waitingForApproval'
  | 'waitingForUser'
  | 'reviewing'
  | 'succeeded'
  | 'failed'
  | 'cancelled'
  | 'sleeping';

export interface CompanionProjection {
  runId: string;
  state: CompanionState;
  label: string;
  sourceEventSeq?: number | null;
  terminal: boolean;
}

export type CompanionPackDialect = 'nexa_v1' | 'nexa_v2' | 'codex_tui_v1' | 'codex_desktop_v2';

export interface NormalizedCompanionAnimation {
  frames: number[];
  fps: number;
  looping: boolean;
  fallback: string | null;
}

export interface NormalizedCompanionPack {
  id: string;
  displayName: string;
  description: string | null;
  dialect: CompanionPackDialect;
  compatibility: 'native' | 'compatible' | 'experimental';
  spritesheetPath: string;
  contentHash: string;
  frame: { width: number; height: number; columns: number; rows: number };
  animations: Record<string, NormalizedCompanionAnimation>;
  experimentalFeatures: string[];
  managed: boolean;
}

export interface CompanionPackCatalog {
  packs: NormalizedCompanionPack[];
  errors: Array<{ manifestPath: string; message: string }>;
}

export interface CompanionAssetData {
  dataUrl: string;
  contentHash: string;
}

export const getCompanionProjection = (runId: string) =>
  invoke<CompanionProjection>('get_companion_projection_cmd', { runId });

export const getGlobalCompanionProjection = () =>
  invoke<CompanionProjection | null>('get_global_companion_projection_cmd');

export const updateCompanionSettings = (patch: Partial<CompanionSettings>) =>
  invoke<CompanionSettings>('update_companion_settings_cmd', { patch });

export const getCompanionSettings = () =>
  invoke<CompanionSettings>('get_companion_settings_cmd');

export const scanCompanionPacks = () =>
  invoke<CompanionPackCatalog>('scan_companion_packs_cmd');

export const importCompanionPack = (manifestPath: string) =>
  invoke<NormalizedCompanionPack>('import_companion_pack_cmd', { manifestPath });

export const readCompanionAsset = (petId: string, contentHash: string) =>
  invoke<CompanionAssetData>('read_companion_asset_cmd', { petId, contentHash });

export const deleteManagedCompanionPack = (petId: string, contentHash: string) =>
  invoke<void>('delete_managed_companion_pack_cmd', { petId, contentHash });

export interface CompanionWindowDiagnostics {
  platform: string;
  windowAvailable: boolean;
  rendererReady: boolean;
  visible: boolean;
  clickThrough: boolean;
  lastError: string | null;
  limitations: string[];
}

export interface CompanionCommandResult {
  message: string;
  openSettings: boolean;
}

export const companionRendererReady = () =>
  invoke<void>('companion_renderer_ready_cmd');

export const showCompanion = () => invoke<void>('show_companion_cmd');
export const hideCompanion = () => invoke<void>('hide_companion_cmd');
export const toggleCompanion = () => invoke<void>('toggle_companion_cmd');
export const persistCompanionPosition = () => invoke<void>('persist_companion_position_cmd');
export const resetCompanionPosition = () => invoke<void>('reset_companion_position_cmd');
export const setCompanionInteraction = (mode: 'smart' | 'locked' | 'click_through') =>
  invoke<void>('set_companion_interaction_cmd', { mode });
export const getCompanionWindowDiagnostics = () =>
  invoke<CompanionWindowDiagnostics>('get_companion_window_diagnostics_cmd');
export const executeCompanionCommand = (input: string) =>
  invoke<CompanionCommandResult>('companion_command_cmd', { input });

export const getRunUsageSnapshot = (runId: string) =>
  invoke<UsageSnapshot | null>('get_run_usage_snapshot_cmd', { runId });

export const getConversationUsageSnapshot = (conversationId: string) =>
  invoke<UsageSnapshot | null>('get_conversation_usage_snapshot_cmd', { conversationId });

export interface UsageAnalyticsFilter {
  startAt?: string | null;
  endAt?: string | null;
  providerId?: string | null;
  modelId?: string | null;
  operationKind?: string | null;
  modelIds?: string[] | null;
  timeBucket?: 'day' | 'week' | 'month' | null;
}

export interface UsageTotals {
  requestCount: number;
  agentRunCount: number;
  promptTokens: number;
  completionTokens: number;
  thinkingTokens: number;
  totalTokens: number;
  cacheReadTokens: number;
  cacheMissTokens: number;
  cacheCreationTokens: number;
  cacheHitRate?: number | null;
  estimatedCostMicros?: number | null;
  currency?: string | null;
  providerReportedPercent: number;
  normalizedPercent: number;
  estimatedPercent: number;
  unknownPercent: number;
}

export interface UsageBreakdownRow {
  key: string;
  providerId?: string | null;
  modelId?: string | null;
  requestCount: number;
  agentRunCount: number;
  turnCount: number;
  successCount: number;
  promptTokens: number;
  completionTokens: number;
  thinkingTokens: number;
  totalTokens: number;
  cacheReadTokens: number;
  cacheMissTokens: number;
  estimatedCostMicros?: number | null;
}

export interface UsageTimeSeriesPoint {
  date: string;
  requestCount: number;
  promptTokens: number;
  completionTokens: number;
  thinkingTokens: number;
  totalTokens?: number;
  cacheReadTokens: number;
  cacheMissTokens: number;
  cacheCreationTokens: number;
  estimatedCostMicros?: number | null;
}

export interface UsageAnalytics {
  totals: UsageTotals;
  byModel: UsageBreakdownRow[];
  byOperation: UsageBreakdownRow[];
  timeSeries: UsageTimeSeriesPoint[];
  availableFilters?: { providers: string[]; models: string[]; operations: string[] };
}

export const getAiUsageAnalytics = (filter: UsageAnalyticsFilter) =>
  invoke<UsageAnalytics>('get_ai_usage_analytics_cmd', { filter });

export const deleteAiUsageRecords = (filter: UsageAnalyticsFilter) =>
  invoke<number>('delete_ai_usage_records_cmd', { filter });

export const exportAiUsage = (filter: UsageAnalyticsFilter, format: 'csv' | 'json', path: string) =>
  invoke<void>('export_ai_usage_cmd', { filter, format, path });

export const getAgentSubtaskRuns = (runId: string) =>
  invoke<AgentSubtaskRun[]>('get_agent_subtask_runs_cmd', { runId });

export const getAgentExecutionGraph = (runId: string) =>
  invoke<AgentExecutionGraph>('get_agent_execution_graph_cmd', { runId });

export const getAgentTaskArtifacts = (runId: string) =>
  invoke<AgentTaskArtifactSummary[]>('get_agent_task_artifacts_cmd', { runId });

export const listAgentTaskArtifactSummaries = (runId: string) =>
  invoke<AgentTaskArtifactMetadata[]>('list_agent_task_artifact_summaries_cmd', { runId });

export const getAgentTaskArtifactDetail = (runId: string, artifactId: string) =>
  invoke<AgentTaskArtifactSummary>('get_agent_task_artifact_detail_cmd', { runId, artifactId });

export const listPersistedAgentTaskArtifacts = (runId: string) =>
  invoke<AgentTaskArtifact[]>('list_persisted_agent_task_artifacts_cmd', { runId });

export const createAgentTaskArtifact = (runId: string, input: CreateAgentTaskArtifactInput) =>
  invoke<AgentTaskArtifact>('create_agent_task_artifact_cmd', { runId, input });

export const updateAgentTaskArtifact = (artifactId: string, input: UpdateAgentTaskArtifactInput) =>
  invoke<AgentTaskArtifact>('update_agent_task_artifact_cmd', { artifactId, input });

export const listAgentTaskArtifactVersions = (artifactId: string) =>
  invoke<AgentTaskArtifactVersion[]>('list_agent_task_artifact_versions_cmd', { artifactId });

export const pauseAgentTaskRun = (runId: string) =>
  invoke<TaskResumeCheckpoint>('pause_agent_task_run_cmd', { runId });

export const listTaskResumeCheckpoints = (runId: string) =>
  invoke<TaskResumeCheckpoint[]>('list_task_resume_checkpoints_cmd', { runId });

export const getTaskResumePrompt = (runId: string) =>
  invoke<TaskResumePrompt>('get_task_resume_prompt_cmd', { runId });

export const getInvestigationGraph = (runId: string) =>
  invoke<InvestigationGraph>('get_investigation_graph_cmd', { runId });

export const listToolAccessMap = () =>
  invoke<ToolAccessInfo[]>('list_tool_access_map_cmd');

export const listWorkerToolAccess = () =>
  invoke<ToolAccessInfo[]>('list_tool_access_map_cmd', { workerOnly: true });

export const getLearningGovernanceSnapshot = () =>
  invoke<LearningGovernanceSnapshot>('get_learning_governance_snapshot_cmd');

export const captureBrowserEvidence = (
  url: string,
  maxLength?: number | null,
  mode?: string | null,
) => invoke<BrowserEvidenceCapture>('capture_browser_evidence_cmd', {
  url,
  maxLength: maxLength ?? null,
  mode: mode ?? null,
});

export const listCapabilityPackages = (options?: { includeRuntimeChecks?: boolean }) =>
  invoke<CapabilityPackageView[]>('list_capability_packages_cmd', {
    includeRuntimeChecks: options?.includeRuntimeChecks ?? false,
  });

export const getPackageHostSnapshot = (projectId?: string) =>
  invoke<PackageHostSnapshot>('get_package_host_snapshot_cmd', { projectId: projectId || null });

export const setPackageHostPackageEnabled = (packageId: string, enabled: boolean, projectId?: string) =>
  invoke<PackageHostSnapshot>('set_package_host_package_enabled_cmd', { packageId, enabled, projectId: projectId || null });

export const setPackageHostPackageHealth = (
  packageId: string,
  healthState: PackageHealthState,
  projectId?: string,
) => invoke<PackageHostSnapshot>('set_package_host_package_health_cmd', {
  packageId,
  healthState,
  projectId: projectId || null,
});

export const listProjectTools = (sourceScope?: string[] | null) =>
  invoke<import('../types/project-tool').ProjectToolCatalog>('list_project_tools_cmd', {
    sourceScope: sourceScope ?? null,
  });

export const deleteConversation = (id: string) =>
  invoke<void>('delete_conversation_cmd', { id });

export const archiveConversation = (id: string) =>
  invoke<Conversation>('archive_conversation_cmd', { id });

export const unarchiveConversation = (id: string) =>
  invoke<Conversation>('unarchive_conversation_cmd', { id });

export const deleteConversationsBatch = (ids: string[], scope?: 'active' | 'archived') =>
  invoke<number>('delete_conversations_batch_cmd', { ids, scope });

export const deleteAllConversations = () =>
  invoke<number>('delete_all_conversations_cmd');

export const renameConversation = (id: string, title: string) =>
  invoke<void>('rename_conversation_cmd', { id, title });

export const generateTitle = (conversationId: string) =>
  invoke<string>('generate_title_cmd', { conversationId });

export const updateConversationSystemPrompt = (id: string, systemPrompt: string) =>
  invoke<void>('update_conversation_system_prompt_cmd', { id, systemPrompt });

export const updateConversationCollectionContext = (
  id: string,
  collectionContext: Conversation['collectionContext'],
) => invoke<void>('update_conversation_collection_context_cmd', { id, collectionContext });

export const updateConversationPersona = (id: string, personaId?: string | null) =>
  invoke<Conversation>('update_conversation_persona_cmd', { id, personaId: personaId ?? null });

export const updateConversationModel = (id: string, provider: string, model: string, agentConfigId?: string, modelSelection?: import('../features/models/modelChoices').TurnModelSelection | null) =>
  invoke<Conversation>('update_conversation_model_cmd', { id, provider, model, agentConfigId, modelSelection });

// ── Projects ────────────────────────────────────────────────────────────

export const createProject = (input: CreateProjectInput) =>
  invoke<Project>('create_project_cmd', { input });

export const createWorkspaceFolder = (path: string) =>
  invoke<string>('create_workspace_folder_cmd', { path });

export const listProjects = () => invoke<Project[]>('list_projects_cmd');

export const getProject = (id: string) =>
  invoke<Project>('get_project_cmd', { id });

export const updateProject = (id: string, input: UpdateProjectInput) =>
  invoke<Project>('update_project_cmd', { id, input });

export const deleteProject = (id: string) =>
  invoke<void>('delete_project_cmd', { id });

export interface ProjectMemory {
  id: string;
  projectId: string;
  kind: string;
  title: string;
  content: string;
  source: string;
  pinned: boolean;
  archived: boolean;
  confidence?: number;
  expiresAt?: string | null;
  conflictStatus?: string;
  createdAt: string;
  updatedAt: string;
}

export interface CreateProjectMemoryInput {
  kind?: string | null;
  title?: string | null;
  content: string;
  pinned?: boolean | null;
  source?: string | null;
  confidence?: number | null;
  expiresAt?: string | null;
  conflictStatus?: string | null;
}

export interface UpdateProjectMemoryInput {
  kind?: string | null;
  title?: string | null;
  content?: string | null;
  pinned?: boolean | null;
  archived?: boolean | null;
  confidence?: number | null;
  expiresAt?: string | null;
  conflictStatus?: string | null;
}

export const listProjectMemories = (projectId: string) =>
  invoke<ProjectMemory[]>('list_project_memories_cmd', { projectId });

export interface ConversationEpisode {
  id: string;
  projectId: string;
  conversationId: string;
  turnId: string;
  runId: string;
  summary: string;
  evidence: string[];
  createdAt: string;
  updatedAt: string;
}

export interface ProjectEvent {
  id: string;
  projectId: string;
  conversationId?: string | null;
  turnId?: string | null;
  eventType: string;
  title: string;
  summary: string;
  provenance: Record<string, unknown>;
  confidence: number;
  reviewState: 'observed' | 'needs_review' | 'accepted' | 'rejected';
  validFrom?: string | null;
  validTo?: string | null;
  createdAt: string;
  updatedAt: string;
}

export type ProjectWorkspaceItemKind =
  | 'decision'
  | 'constraint'
  | 'task'
  | 'artifact'
  | 'open_question'
  | 'source';

export type ProjectWorkspaceItemStatus = 'active' | 'open' | 'completed' | 'superseded';

export interface ProjectWorkspaceItem {
  id: string;
  projectId: string;
  conversationId?: string | null;
  turnId?: string | null;
  runId?: string | null;
  kind: ProjectWorkspaceItemKind;
  status: ProjectWorkspaceItemStatus;
  title: string;
  summary: string;
  evidence: string[];
  provenance: Record<string, unknown>;
  reviewState: 'observed' | 'needs_review' | 'accepted' | 'rejected';
  createdAt: string;
  updatedAt: string;
}

export interface RelatedProjectChat {
  conversationId: string;
  title: string;
  episodeCount: number;
  latestSummary: string;
  relevanceScore: number;
  updatedAt: string;
}

export interface ProjectWorkspaceSnapshot {
  projectId: string;
  brief: string;
  instructions: string;
  episodes: ConversationEpisode[];
  events: ProjectEvent[];
  decisions: ProjectWorkspaceItem[];
  constraints: ProjectWorkspaceItem[];
  tasks: ProjectWorkspaceItem[];
  artifacts: ProjectWorkspaceItem[];
  openQuestions: ProjectWorkspaceItem[];
  sources: ProjectWorkspaceItem[];
  sourceScope: string[];
  relatedChats: RelatedProjectChat[];
}

export const getProjectWorkspace = (projectId: string, query?: string) =>
  invoke<ProjectWorkspaceSnapshot>('get_project_workspace_cmd', { projectId, query });

export interface KnowledgeClaim {
  id: string;
  projectId?: string | null;
  subject: string;
  predicate: string;
  object: string;
  claimStatus: 'active' | 'contested' | 'superseded';
  reviewState: 'needs_review' | 'accepted' | 'rejected';
  confidence: number;
  validFrom?: string | null;
  validTo?: string | null;
  provenance: Record<string, unknown>;
  evidenceRefs: string[];
  createdAt: string;
  updatedAt: string;
}

export interface KnowledgeEvent {
  id: string;
  projectId?: string | null;
  eventKind: string;
  title: string;
  description: string;
  confidence: number;
  reviewState: 'needs_review' | 'accepted' | 'rejected';
  validFrom?: string | null;
  validTo?: string | null;
  provenance: Record<string, unknown>;
  evidenceRefs: string[];
  createdAt: string;
  updatedAt: string;
}

export interface NarrativeEvidencePlan {
  query: string;
  intent: 'factual' | 'temporal' | 'causal' | 'comparative' | 'decision_trace' | 'open_loop';
  narrativeMode: string;
  coreConclusion: string;
  eventSequence: KnowledgeEvent[];
  supportingClaims: KnowledgeClaim[];
  opposingClaims: KnowledgeClaim[];
  supersededClaims: KnowledgeClaim[];
  openQuestions: KnowledgeClaim[];
}

export interface CreateKnowledgeClaimInput {
  subject: string;
  predicate: string;
  object: string;
  claimStatus?: 'active' | 'contested' | 'superseded' | null;
  reviewState?: 'needs_review' | 'accepted' | 'rejected' | null;
  confidence?: number | null;
  validFrom?: string | null;
  validTo?: string | null;
  provenance?: Record<string, unknown> | null;
  sourceRef?: string | null;
  sourceExcerpt?: string | null;
}

export const getProjectNarrative = (projectId: string, query: string) =>
  invoke<NarrativeEvidencePlan>('get_project_narrative_cmd', { projectId, query });

export const createProjectKnowledgeClaim = (
  projectId: string,
  input: CreateKnowledgeClaimInput,
) => invoke<KnowledgeClaim>('create_project_knowledge_claim_cmd', { projectId, input });

export const reviewProjectKnowledgeClaim = (
  id: string,
  reviewState: 'needs_review' | 'accepted' | 'rejected',
) => invoke<KnowledgeClaim>('review_project_knowledge_claim_cmd', { id, reviewState });

export const createProjectMemory = (projectId: string, input: CreateProjectMemoryInput) =>
  invoke<ProjectMemory>('create_project_memory_cmd', { projectId, input });

export const updateProjectMemory = (id: string, input: UpdateProjectMemoryInput) =>
  invoke<ProjectMemory>('update_project_memory_cmd', { id, input });

export const deleteProjectMemory = (id: string) =>
  invoke<void>('delete_project_memory_cmd', { id });

export const conversationMemoryImpact = (conversationId: string) =>
  invoke<[number, number]>('conversation_memory_impact_cmd', { conversationId });

export const moveConversationToProject = (conversationId: string, projectId: string) =>
  invoke<void>('move_conversation_to_project_cmd', { conversationId, projectId });

export const removeConversationFromProject = (conversationId: string) =>
  invoke<void>('remove_conversation_from_project_cmd', { conversationId });

// ── Agent Chat ──────────────────────────────────────────────────────────

export const agentChat = (input: AgentChatRequestInput, onLaunch?: (idempotencyKey: string) => void) => {
  const request = buildAgentChatRequest(input);
  onLaunch?.(request.idempotencyKey);
  return invoke<AgentTurnHandle>('agent_chat_cmd', { request });
};

export const agentSteer = (conversationId: string, message: string) =>
  invoke<void>('agent_steer_cmd', { conversationId, message });

export const agentLowerReasoningAndRetry = (conversationId: string) =>
  invoke<void>('agent_lower_reasoning_and_retry_cmd', { conversationId });

export type AgentStopTarget = { runId: string } | { interactionId: string } | { idempotencyKey: string };

export const agentStop = (conversationId: string, target: AgentStopTarget) =>
  invoke<void>('agent_stop_cmd', { conversationId, target });

export type ContextWindowAuthority =
  | 'user_override'
  | 'catalog'
  | 'model_profile'
  | 'provider_managed';

export interface ModelContextWindowResolution {
  capacityTokens: number | null;
  authority: ContextWindowAuthority;
}

export interface ModelContextPolicy {
  manualReasoningEffort?: string;
  contextWindow: number | null;
  autoCompactPercent: number | null;
  contextTier?: 'default' | 'long_context';
}

export interface ModelContextPolicySnapshot {
  model: string;
  policy: ModelContextPolicy;
  modelLimit: number | null;
  effectiveContextWindow: number | null;
  contextAuthority: ContextWindowAuthority;
  responseTokenLimit: number;
  responseReserveTarget: number;
  responseReserveIsAutomatic: boolean;
  responseReserve: number;
  defaultCompactPercent: number;
  maxCompactPercent?: number;
  safetyReserve: number;
  promptBudget: number | null;
  triggerTokens: number | null;
  managedByProvider: boolean;
  contextTiers?: NonNullable<CopilotModelSummary['contextTiers']>;
}

export const getModelContextPolicy = (agentConfigId: string, model: string) =>
  invoke<ModelContextPolicySnapshot>('get_model_context_policy_cmd', { agentConfigId, model });

export const saveModelContextPolicy = (agentConfigId: string, model: string, policy: ModelContextPolicy) =>
  invoke<ModelContextPolicySnapshot>('save_model_context_policy_cmd', { agentConfigId, model, policy });

export const getModelContextWindowResolution = (
  provider: string,
  baseUrl: string | null | undefined,
  model: string,
) => invoke<ModelContextWindowResolution>('get_model_context_window_resolution', {
  provider,
  baseUrl: baseUrl ?? null,
  model,
});

// ── Image Attachment ────────────────────────────────────────────────────

export const prepareImageAttachment = (path: string) =>
  invoke<ImageAttachment>('prepare_image_attachment', { path });

// ── Conversation Sources ────────────────────────────────────────────────

export const setConversationSources = (conversationId: string, sourceIds: string[]) =>
  invoke<void>('set_conversation_sources_cmd', { conversationId, sourceIds });

export const getConversationSources = (conversationId: string) =>
  invoke<string[]>('get_conversation_sources_cmd', { conversationId });

// ── Conversation Maintenance ────────────────────────────────────────

export const getConversationStats = () =>
  invoke<ConversationStats>('get_conversation_stats_cmd');

export const cleanupEmptyConversations = (daysOld: number) =>
  invoke<number>('cleanup_empty_conversations_cmd', { daysOld });

export interface CompactConversationResult {
  conversationId: string;
  messagesBefore: number;
  messagesAfter: number;
  tokensBefore: number;
  tokensAfter: number;
  evictedMessages: number;
}

export type ContextCompactionPhase =
  | 'waiting_for_boundary'
  | 'queued'
  | 'planning'
  | 'summarizing'
  | 'validating'
  | 'committing';

export type ActivityState =
  | 'queued'
  | 'starting'
  | 'running'
  | 'ready'
  | 'waiting_input'
  | 'quiet'
  | 'suspended'
  | 'cancelling'
  | 'completed'
  | 'failed'
  | 'cancelled'
  | 'orphaned'
  | 'superseded'
  | 'timed_out';

export interface ContextCompactionHandle {
  operationId: string;
  conversationId: string;
  snapshotVersion: string;
  state: ActivityState;
  phase: ContextCompactionPhase;
}

export interface ContextCompactionResult extends CompactConversationResult {
  checkpointId: string | null;
  summaryKind: string;
  fallbackReason: string | null;
}

export interface ActivityEvent {
  activityId: string;
  seq: number;
  timestamp: string;
  kind: string;
  payload: Record<string, unknown>;
}

export interface ActivityObservation {
  record: {
    activityId: string;
    state: ActivityState;
    startedAt: string;
    updatedAt: string;
    completedAt?: string | null;
    lastEventSeq: number;
  };
  cursor: number;
  events: ActivityEvent[];
  timedOut: boolean;
}

export const startContextCompaction = (
  conversationId: string,
  idempotencyKey: string,
) => invoke<ContextCompactionHandle>('start_context_compaction_cmd', {
  request: { conversationId, idempotencyKey },
});

export const observeContextCompaction = (operationId: string, afterSeq: number) =>
  invoke<ActivityObservation>('observe_context_compaction_cmd', { operationId, afterSeq });

export const cancelContextCompaction = (operationId: string) =>
  invoke<void>('cancel_context_compaction_cmd', { operationId });

export const createMediaGenerationJob = (request: CreateMediaJobRequest) =>
  invoke<MediaJobSnapshot>('create_media_generation_job_cmd', { request });

export const getMediaGenerationJob = (jobId: string) =>
  invoke<MediaJobSnapshot>('get_media_generation_job_cmd', { jobId });

export const listRecoverableMediaGenerationJobs = () =>
  invoke<MediaJobSnapshot[]>('list_recoverable_media_generation_jobs_cmd');

export const listMediaGenerationProviderEvents = (
  jobId: string,
  afterSequence = 0,
  limit = 100,
) => invoke<MediaProviderEventRecord[]>('list_media_generation_provider_events_cmd', {
  jobId,
  afterSequence,
  limit,
});

export const requestMediaGenerationCancellation = (request: RequestMediaJobCancellation) =>
  invoke<MediaJobSnapshot>('request_media_generation_cancellation_cmd', { request });

export const requestMediaGenerationRemoteDeletion = (request: RequestMediaJobRemoteDeletion) =>
  invoke<MediaJobSnapshot>('request_media_generation_remote_deletion_cmd', { request });

export const deleteMediaGenerationAssetOccurrence = (
  request: DeleteMediaAssetOccurrenceRequest,
) => invoke<MediaJobSnapshot>('delete_media_generation_asset_occurrence_cmd', { request });

export const deleteMediaGenerationAsset = (request: RequestMediaAssetDeletion) =>
  invoke<MediaAssetRecord>('delete_media_generation_asset_cmd', { request });

/** @deprecated Compatibility adapter for pre-operation-protocol callers. */
export const compactConversation = (conversationId: string) =>
  invoke<CompactConversationResult>('compact_conversation_cmd', { conversationId });

export const searchChatHistory = (query: string, archived: boolean, before: [string, string] | null) =>
  invoke<import('../components/chat/ConversationHistorySearch').HistoryPage>('search_chat_history_cmd', { query, archived, before });

export const searchConversations = (query: string, limit?: number) =>
  invoke<ConversationSearchResult[]>('search_conversations_cmd', { query, limit });

// ── Checkpoints ─────────────────────────────────────────────────────

export const listCheckpoints = (conversationId: string) =>
  invoke<CheckpointHistory>('list_checkpoints_cmd', { conversationId });

export const restoreCheckpoint = (checkpointId: string) =>
  invoke<ConversationMessage[]>('restore_checkpoint_cmd', { checkpointId });

export const branchCheckpoint = (checkpointId: string) =>
  invoke<CheckpointBranch>('branch_checkpoint_cmd', { checkpointId });

export interface ToolStep { conversationId: string; turnId: string; callId: string }
export interface RewindPreview { revision: string; recordedTrace: boolean; untrackedCommands: boolean; tools: string[]; files: string[]; issues: string[] }
export const previewToolStep = (step: ToolStep) => invoke<RewindPreview>('preview_tool_step_cmd', { step });
export const rewindToolStep = (step: ToolStep, revision: string, branchId: string, restoreFiles: boolean) =>
  invoke<Conversation>('rewind_tool_step_cmd', { step, revision, branchId, restoreFiles });

export const deleteCheckpoint = (checkpointId: string) =>
  invoke<void>('delete_checkpoint_cmd', { checkpointId });

export const listFileCheckpoints = (conversationId?: string | null) =>
  invoke<FileCheckpoint[]>('list_file_checkpoints_cmd', { conversationId: conversationId ?? null });

export const restoreFileCheckpoint = (checkpointId: string) =>
  invoke<FileCheckpointRestore>('restore_file_checkpoint_cmd', { checkpointId });

export const deleteFileCheckpoint = (checkpointId: string) =>
  invoke<void>('delete_file_checkpoint_cmd', { checkpointId });

// ── User Memory ────────────────────────────────────────────────────────

export const listUserMemories = () =>
  invoke<UserMemory[]>('list_user_memories_cmd');

export const createUserMemory = (content: string, pinned = false) =>
  invoke<UserMemory>('create_user_memory_cmd', { content, pinned });

export const updateUserMemory = (id: string, content: string) =>
  invoke<UserMemory>('update_user_memory_cmd', { id, content });

export const deleteUserMemory = (id: string) =>
  invoke<void>('delete_user_memory_cmd', { id });

export const listAgentProceduralMemories = (limit = 20, query = '') =>
  invoke<AgentProceduralMemory[]>('list_agent_procedural_memories_cmd', { limit, query });

export const deleteAgentProceduralMemory = (id: string) =>
  invoke<void>('delete_agent_procedural_memory_cmd', { id });

// ── OCR ─────────────────────────────────────────────────────────────

export const getOcrConfig = () =>
  invoke<OcrConfig>('get_ocr_config_cmd');

export const saveOcrConfig = (config: OcrConfig) =>
  invoke<void>('save_ocr_config_cmd', { config });

export const checkOcrModels = (config: OcrConfig) =>
  invoke<boolean>('check_ocr_models_cmd', { config });

export const downloadOcrModels = (config: OcrConfig) =>
  progressStore.runDownload('ocrDownload', () => invoke<void>('download_ocr_models_cmd', { config }));

export const deleteOcrModels = (config: OcrConfig) =>
  invoke<void>('delete_ocr_models_cmd', { config });

export interface ManagedModelPaths {
  root: string;
  embedding: string;
  ocr: string;
  whisper: string;
}

export const getManagedModelPaths = (root?: string, localModel?: string) =>
  invoke<ManagedModelPaths>('get_managed_model_paths_cmd', { root, localModel });

export const consolidateModelStorage = (root?: string) =>
  invoke<{ paths: ManagedModelPaths; copiedFiles: number; copiedBytes: number; retainedSources: string[] }>(
    'consolidate_model_storage_cmd', { root },
  );

// ── App Config ──────────────────────────────────────────────────────

export const getAppConfig = (resolveSpeech = false) =>
  invoke<AppConfig>('get_app_config_cmd', { resolveSpeech });

export const linkProviderCapabilities = (connectionId: string, patch: import('./providerCapabilityLinks').CapabilityPatch) =>
  invoke<void>('link_provider_capabilities_cmd', { connectionId, patch });

export const saveAppConfig = (config: AppConfig) =>
  invoke<void>('save_app_config_cmd', { config });

export const saveComputerUseMode = (mode: NonNullable<AppConfig['computerUseMode']>) =>
  invoke<void>('save_computer_use_mode_cmd', { mode });

export const updateTrayMenu = (locale: string) =>
  invoke<void>('update_tray_menu_cmd', { locale });

export interface SpeechPreview {
  assetId: string;
  path: string;
  mediaType: string;
  bytes: number;
}

export const synthesizeSpeechPreview = (text: string, config?: TextToSpeechConfig) =>
  invoke<SpeechPreview>('synthesize_speech_preview_cmd', { text, config });

export interface ClearSpeechCacheResult {
  removedFiles: number;
  removedBytes: number;
}

export const clearSpeechCache = () =>
  invoke<ClearSpeechCacheResult>('clear_speech_cache_cmd');

export const refreshTtsVoiceCatalog = (config: TextToSpeechConfig) =>
  invoke<import('./ttsVoiceCatalog').TtsVoiceCatalogSnapshot>(
    'refresh_tts_voice_catalog_cmd',
    { config },
  );

export interface ThemeBackgroundAsset {
  assetId: string;
  path: string;
  mediaType: string;
  bytes: number;
}

export interface AppearanceRegistry {
  version: 2;
  initialized: boolean;
  revision: number;
  activeThemeId: string;
  previousThemeId?: string | null;
  plugins: import('./themeProfile').ThemeResourcePlugin[];
}

export const getAppearanceRegistry = () =>
  invoke<AppearanceRegistry>('get_appearance_registry_cmd');

export const hydrateAppearanceRegistry = (
  plugins: import('./themeProfile').ThemeResourcePlugin[],
  activeThemeId: string,
) => invoke<AppearanceRegistry>('hydrate_appearance_registry_cmd', { plugins, activeThemeId });

export const applyAppearancePlugin = (plugin: import('./themeProfile').ThemeResourcePlugin) =>
  invoke<AppearanceRegistry>('apply_appearance_plugin_cmd', { plugin });

export const activateAppearance = (themeId: string) =>
  invoke<AppearanceRegistry>('activate_appearance_cmd', { themeId });

export const rollbackAppearance = () =>
  invoke<AppearanceRegistry>('rollback_appearance_cmd');

export const removeAppearance = (themeId: string) =>
  invoke<AppearanceRegistry>('remove_appearance_cmd', { themeId });

export const generateThemeResourcePlugin = (description: string) =>
  invoke<import('./themeProfile').ThemeResourcePlugin>('generate_theme_resource_plugin_cmd', {
    description,
  });

export const generateThemeBackground = (prompt: string) =>
  invoke<ThemeBackgroundAsset>('generate_theme_background_cmd', { prompt });

export const importThemeBackground = (sourcePath: string) =>
  invoke<ThemeBackgroundAsset>('import_theme_background_cmd', { sourcePath });

export const resolveThemeBackground = (assetId: string) =>
  invoke<ThemeBackgroundAsset>('resolve_theme_background_cmd', { assetId });

export const garbageCollectThemeAssets = (retainedAssetIds: string[]) =>
  invoke<ClearSpeechCacheResult>('garbage_collect_theme_assets_cmd', { retainedAssetIds });

export const getWebSearchStatus = (webSearch?: WebSearchConfig) =>
  invoke<WebSearchProviderStatus[]>('get_web_search_status_cmd', { webSearch });

export type OfficeRuntimeStatus = 'ready' | 'degraded' | 'missing' | 'blocked';

export interface OfficeDependencyStatus {
  id: string;
  label: string;
  kind: string;
  required: boolean;
  status: string;
  version?: string | null;
  path?: string | null;
  detail?: string | null;
  installHint?: string | null;
}

export interface OfficeRuntimeReadiness {
  status: OfficeRuntimeStatus;
  summary: string;
  pythonPath?: string | null;
  appManagedPythonPath?: string | null;
  appManagedEnvPath: string;
  skillScriptPath: string;
  requirementsPath: string;
  canPrepare: boolean;
  canInstallPythonPackages: boolean;
  needsPythonInstall: boolean;
  pythonDownloadUrl: string;
  dependencies: OfficeDependencyStatus[];
}

export interface OfficePrepareAction {
  name: string;
  status: string;
  detail?: string | null;
}

export interface OfficePrepareResult {
  success: boolean;
  actions: OfficePrepareAction[];
  readiness: OfficeRuntimeReadiness;
}

export const checkOfficeRuntime = () =>
  invoke<OfficeRuntimeReadiness>('check_office_runtime_cmd');

export const prepareOfficeRuntime = () =>
  invoke<OfficePrepareResult>('prepare_office_runtime_cmd');

// ── Setup Wizard ────────────────────────────────────────────────────

export const getWizardState = () =>
  invoke<import('../types/wizard').WizardState>('get_wizard_state_cmd');

export const setWizardCompleted = () =>
  invoke<void>('set_wizard_completed_cmd');

export const resetWizard = () =>
  invoke<void>('reset_wizard_cmd');

// ── Video ───────────────────────────────────────────────────────────

export const getVideoConfig = () =>
  invoke<VideoConfig>('get_video_config_cmd');

export const saveVideoConfig = (config: VideoConfig) =>
  invoke<void>('save_video_config_cmd', { config });

export const getMediaRuntimeStatus = () =>
  invoke<MediaRuntimeStatus>('get_media_runtime_status_cmd');

export const checkWhisperModel = (config: VideoConfig) =>
  invoke<boolean>('check_whisper_model_cmd', { config });

export const downloadWhisperModel = (config: VideoConfig) =>
  progressStore.runDownload('videoDownload', () => invoke<void>('download_whisper_model_cmd', { config }));

export const deleteWhisperModel = () =>
  invoke<void>('delete_whisper_model_cmd');

export const checkFfmpeg = (config: VideoConfig) =>
  invoke<boolean>('check_ffmpeg_cmd', { config });

export const downloadFfmpeg = () =>
  progressStore.runDownload('ffmpegDownload', () => invoke<string>('download_ffmpeg_cmd'));

export interface VoiceAudioSpoolStarted {
  sessionId: string;
  sampleRate: number;
  maxChunkBytes: number;
  maxAudioBytes: number;
}

export interface VoiceAudioSpoolProgress {
  sessionId: string;
  acceptedBytes: number;
  audioBytes: number;
  durationMs: number;
  nextSequence: number;
}

export interface VoiceAudioSpoolDescriptor {
  sessionId: string;
  audioBytes: number;
  durationMs: number;
  sampleRate: number;
  checksumSha256: string;
  createdAtMs: number;
  expiresAtMs: number;
  target: {
    provider: string;
    apiStyle: string;
    model: string;
    configurationFingerprintSha256: string;
  };
}

export interface VoiceAudioSpoolListEntry {
  sessionId: string;
  state: 'recording' | 'ready' | 'deletionPending';
  descriptor?: VoiceAudioSpoolDescriptor;
}

export interface VoiceAudioSpoolTranscriptionResult {
  transcript: string;
  cleanupPending: boolean;
}

export const startVoiceAudioSpool = (sampleRate: number) =>
  invoke<VoiceAudioSpoolStarted>('start_voice_audio_spool_cmd', { sampleRate });

export const appendVoiceAudioSpool = (
  sessionId: string,
  sequence: number,
  audioData: Uint8Array,
) => invoke<VoiceAudioSpoolProgress>('append_voice_audio_spool_cmd', audioData, {
  headers: {
    'x-nexa-voice-session-id': sessionId,
    'x-nexa-voice-sequence': String(sequence),
  },
});

export const finishVoiceAudioSpool = (sessionId: string) =>
  invoke<VoiceAudioSpoolDescriptor>('finish_voice_audio_spool_cmd', { sessionId });

export const listVoiceAudioSpools = () =>
  invoke<VoiceAudioSpoolListEntry[]>('list_voice_audio_spools_cmd');

export const transcribeVoiceAudioSpool = (sessionId: string) =>
  invoke<VoiceAudioSpoolTranscriptionResult>('transcribe_voice_audio_spool_cmd', { sessionId });

export const cancelVoiceAudioSpool = (sessionId: string) =>
  invoke<void>('cancel_voice_audio_spool_cmd', { sessionId });

export const startRealtimeTranscription = () =>
  invoke<string>('start_realtime_transcription_cmd');

export const appendRealtimeTranscriptionAudio = (sessionId: string, audioData: Uint8Array) =>
  invoke<void>('append_realtime_transcription_audio_cmd', audioData, {
    headers: { 'x-nexa-session-id': sessionId },
  });

export const finishRealtimeTranscription = (sessionId: string) =>
  invoke<string>('finish_realtime_transcription_cmd', { sessionId });

export const cancelRealtimeTranscription = (sessionId: string) =>
  invoke<void>('cancel_realtime_transcription_cmd', { sessionId });

// ── Skills ──────────────────────────────────────────────────────────────

export interface SkillRunComparison {
  rows: Array<{ withSkill: boolean; sessions: number; completed: number; meanTools: number; meanTokens: number; meanSeconds: number }>;
  approvedText?: string | null;
}

export const compareSkillRuns = (id: string) =>
  invoke<SkillRunComparison>('compare_skill_runs_cmd', { id });

export const listSkills = () =>
  invoke<Skill[]>('list_skills_cmd');

export const saveSkill = (input: SaveSkillInput) =>
  invoke<Skill>('save_skill_cmd', { input });

export const deleteSkill = (id: string) =>
  invoke<void>('delete_skill_cmd', { id });

export const toggleSkill = (id: string, enabled: boolean) =>
  invoke<void>('toggle_skill_cmd', { id, enabled });

export const listBuiltinSkills = () =>
  invoke<Skill[]>('list_builtin_skills_cmd');

const normalizeSkillList = (skills: Skill[] | null | undefined): Skill[] =>
  Array.isArray(skills) ? skills : [];

export const listAllSkills = async () => {
  const [builtinResult, userResult] = await Promise.all([
    listBuiltinSkills(),
    listSkills(),
  ]);
  const builtins = normalizeSkillList(builtinResult);
  const userSkills = normalizeSkillList(userResult);
  const builtinIds = new Set(builtins.map((skill) => skill.id));
  const filteredUserSkills = userSkills.filter(
    (skill) => !builtinIds.has(skill.id),
  );
  return [...builtins, ...filteredUserSkills];
};

export const listActiveSkills = async () =>
  (await listAllSkills()).filter((skill) => skill.enabled);

export const importSkillFromMd = (content: string) =>
  invoke<Skill>('import_skill_from_md_cmd', { content });

export const parseSkillMarkdown = (content: string) =>
  invoke<SaveSkillInput>('parse_skill_markdown_cmd', { content });

export const inspectSkillInstallSource = (source: string) =>
  invoke<DiscoveredSkillBundle[]>('inspect_skill_install_source_cmd', { source });

export const inspectSkillInstallSources = (sources: string[]) =>
  invoke<DiscoveredSkillBundle[]>('inspect_skill_install_sources_cmd', { sources });

export const installSkillsFromSources = (
  sources: string[],
  selection: import('../types/extensions').SkillInstallSelection[],
  replaceExisting: boolean,
  acceptBlockedWarnings: boolean,
) => invoke<Skill[]>('install_skills_from_sources_cmd', { sources, selection, replaceExisting, acceptBlockedWarnings });

export const installSkillsFromSource = (
  source: string,
  replaceExisting: boolean,
  acceptBlockedWarnings: boolean,
) => invoke<Skill[]>('install_skills_from_source_cmd', {
  source,
  replaceExisting,
  acceptBlockedWarnings,
});

export const exportSkillToMd = (skillId: string) =>
  invoke<string>('export_skill_to_md_cmd', { skillId });

export const scanSkillContent = (content: string) =>
  invoke<import('../types/extensions').SkillWarning[]>('scan_skill_content_cmd', { content });

export const listSkillChangeProposals = (
  status: SkillProposalStatus | null = 'pending',
  limit = 20,
) =>
  invoke<SkillChangeProposal[]>('list_skill_change_proposals_cmd', { status, limit });

export const applySkillChangeProposal = (id: string) =>
  invoke<AppliedSkillChange>('apply_skill_change_proposal_cmd', { id });

export const rejectSkillChangeProposal = (id: string) =>
  invoke<SkillChangeProposal>('reject_skill_change_proposal_cmd', { id });

export const discoverSkillsInDirectory = (directory: string) =>
  invoke<DiscoveredSkillBundle[]>('discover_skills_in_directory_cmd', { directory });

export const importSkillsFromDirectory = (directory: string) =>
  invoke<Skill[]>('import_skills_from_directory_cmd', { directory });

export const getUserExtensionLayout = () =>
  invoke<UserExtensionLayout>('get_user_extension_layout_cmd');

export const reloadUserSkillFiles = () =>
  invoke<RegisteredSkillFileSyncReport>('reload_user_skill_files_cmd');

// ── MCP Servers ─────────────────────────────────────────────────────────

export const listMcpServers = () =>
  invoke<McpServer[]>('list_mcp_servers_cmd');

export const getMcpOAuthStatus = (id: string) =>
  invoke<import('../types/extensions').McpOAuthStatus>('get_mcp_oauth_status_cmd', { id });
export const configureMcpOAuth = (id: string, config: import('../types/extensions').McpOAuthConfig | null) =>
  invoke<import('../types/extensions').McpOAuthStatus>('configure_mcp_oauth_cmd', { id, config });
export const beginMcpOAuth = (id: string) =>
  invoke<import('../types/extensions').McpOAuthStatus>('begin_mcp_oauth_cmd', { id });
export const disconnectMcpOAuth = (id: string, revokeRemote: boolean) =>
  invoke<{ localDisconnected: boolean; remoteRevocation: string }>('disconnect_mcp_oauth_cmd', { id, revokeRemote });

export const prepareMcpConfigFile = () =>
  invoke<string>('prepare_mcp_config_file_cmd');

export const reloadMcpConfigFile = () =>
  invoke<McpConfigReloadReport>('reload_mcp_config_file_cmd');

export const saveMcpServer = (input: SaveMcpServerInput) =>
  invoke<McpServer>('save_mcp_server_cmd', { input });

export const deleteMcpServer = (id: string) =>
  invoke<void>('delete_mcp_server_cmd', { id });

export const toggleMcpServer = (id: string, enabled: boolean) =>
  invoke<void>('toggle_mcp_server_cmd', { id, enabled });

export const testMcpServer = (id: string) =>
  invoke<McpToolInfo[]>('test_mcp_server_cmd', { id });

export const testMcpServerDirect = (input: {
  name: string;
  transport: string;
  command?: string | null;
  args?: string | null;
  url?: string | null;
  envJson?: string | null;
  headersJson?: string | null;
}) =>
  invoke<McpToolInfo[]>('test_mcp_server_direct_cmd', input);

export const listMcpTools = (serverId: string) =>
  invoke<McpToolInfo[]>('list_mcp_tools_cmd', { serverId });

// ── Video Analysis ──────────────────────────────────────────────────

export const analyzeVideo = (path: string) =>
  invoke<{
    transcript: string;
    segmentCount: number;
    transcriptSegments: TranscriptSegment[];
    durationSecs: number | null;
    frameTextsCount: number;
    frameTexts: string[];
    visualEvents: VisualEvent[];
    warnings: MediaAnalysisWarning[];
    thumbnailPath: string | null;
    metadata: VideoMetadata | null;
  }>('analyze_video_cmd', { path });

export const getVideoTranscript = (filePath: string) =>
  invoke<TranscriptChunk[]>('get_video_transcript_cmd', { filePath });

export const getVideoMetadata = (filePath: string) =>
  invoke<VideoMetadata>('get_video_metadata_cmd', { filePath });

// ── Agent trajectories ─────────────────────────────────────────────

export const exportAgentTaskTrajectory = (
  runId: string,
  redactionProfile?: TrajectoryRedactionProfile,
) =>
  invoke<Trajectory>('export_agent_task_trajectory_cmd', {
    runId,
    redactionProfile,
  });

export const saveAgentTrajectory = (trajectory: Trajectory) =>
  invoke<TrajectoryStoreSummary>('save_agent_trajectory_cmd', { trajectory });

export const loadAgentTrajectory = (trajectoryId: string) =>
  invoke<Trajectory>('load_agent_trajectory_cmd', { trajectoryId });

export const listAgentTrajectories = (limit?: number) =>
  invoke<TrajectoryStoreSummary[]>('list_agent_trajectories_cmd', { limit });

export const runTrajectoryEvalPack = (pack: EvalPack) =>
  invoke<EvalReport>('run_trajectory_eval_pack_cmd', { pack });

export const compareTrajectoryReplay = (request: TrajectoryReplayRequest) =>
  invoke<TrajectoryReplayReport>('compare_trajectory_replay_cmd', { request });

export const replayTrajectorySession = (
  trajectoryId: string,
  runtimeMode?: TrajectoryReplayRuntimeMode,
) =>
  invoke<TrajectoryReplayExecution>('replay_trajectory_session_cmd', {
    trajectoryId,
    runtimeMode,
  });

export const runStoredTrajectorySmokeEval = (limit?: number) =>
  invoke<StoredTrajectoryEvalReport>('run_stored_trajectory_smoke_eval_cmd', { limit });

export const runDeveloperEvalSmokeWorkflow = (trajectoryLimit?: number) =>
  invoke<DeveloperEvalSmokeReport>('run_developer_eval_smoke_workflow_cmd', { trajectoryLimit });

export const runDeveloperEvalNightlyWorkflow = () =>
  invoke<DeveloperEvalSmokeReport>('run_developer_eval_nightly_workflow_cmd');

export const runAgentQualityEval = () =>
  invoke<QualityEvalReport>('run_agent_quality_eval_cmd');

// ── Knowledge Compilation ───────────────────────────────────────────

import type {
  CompileResult,
  CompileStats,
  KnowledgeGraph,
  KnowledgeGraphFilters,
  KnowledgeMap,
  HealthReport,
} from '../types/knowledge';

export const compileDocument = (docId: string) =>
  invoke<CompileResult>('compile_document_cmd', { docId });

export const compilePendingDocuments = (limit?: number) =>
  invoke<CompileResult[]>('compile_pending_documents_cmd', { limit: limit ?? 10 });

export const getCompileStats = () =>
  invoke<CompileStats>('get_compile_stats_cmd');

export const getKnowledgeMap = (limit?: number) =>
  invoke<KnowledgeMap>('get_knowledge_map_cmd', { limit: limit ?? 50 });

export const getKnowledgeGraph = (filters?: KnowledgeGraphFilters) =>
  invoke<KnowledgeGraph>('get_knowledge_graph_cmd', {
    explore: filters?.explore,
    limit: filters?.limit ?? 80,
    sourceId: filters?.sourceId ?? null,
    pathPrefix: filters?.pathPrefix ?? null,
    entityTypes: filters?.entityTypes ?? [],
    relationTypes: filters?.relationTypes ?? [],
    minStrength: filters?.minStrength ?? null,
  });

export const runKnowledgeHealthCheck = (staleDays?: number) =>
  invoke<HealthReport>('run_knowledge_health_check_cmd', { staleDays: staleDays ?? 90 });

export const compileAfterScan = (limit?: number) =>
  invoke<CompileResult[]>('compile_after_scan_cmd', { limit: limit ?? 10 });

// ── Dreaming / Insights ─────────────────────────────────────────────

export const startDream = (input?: StartDreamInput) =>
  invoke<DreamRun>('start_dream_cmd', { input: input ?? { triggerKind: 'manual' } });

export const listDreamRuns = (limit?: number) =>
  invoke<DreamRun[]>('list_dream_runs_cmd', { limit: limit ?? 20 });

export const listDreamRunEvents = (runId: string) =>
  invoke<DreamRunEvent[]>('list_dream_run_events_cmd', { runId });

export const listDreamArtifacts = (filters?: DreamArtifactFilters) =>
  invoke<DreamArtifact[]>('list_dream_artifacts_cmd', {
    status: filters?.status ?? null,
    kind: filters?.kind ?? null,
    limit: filters?.limit ?? 50,
  });

export const applyDreamArtifact = (artifactId: string) =>
  invoke<DreamArtifact>('apply_dream_artifact_cmd', { artifactId });

export const updateDreamArtifact = (artifactId: string, input: UpdateDreamArtifactInput) =>
  invoke<DreamArtifact>('update_dream_artifact_cmd', { artifactId, input });

export const rejectDreamArtifact = (artifactId: string) =>
  invoke<DreamArtifact>('reject_dream_artifact_cmd', { artifactId });

export const undoDreamArtifact = (artifactId: string) =>
  invoke<DreamArtifact>('undo_dream_artifact_cmd', { artifactId });

// ── Knowledge Loop ──────────────────────────────────────────────────

export interface KnowledgeGap {
  topic: string;
  queryCount: number;
  avgConfidence: number;
  suggestion: string;
}

export const getKnowledgeGaps = (minQueries?: number) =>
  invoke<KnowledgeGap[]>('get_knowledge_gaps_cmd', { minQueries: minQueries ?? 2 });

export const suggestExplorations = (limit?: number) =>
  invoke<string[]>('suggest_explorations_cmd', { limit: limit ?? 10 });


// ── Tool Approval ────────────────────────────────────────────────────
import type { ApprovalDecisionValue, ToolPermissionPolicyList } from '../types';

export const approveToolCall = (requestId: string, decision: ApprovalDecisionValue) =>
  invoke<void>('approve_tool_call_cmd', { requestId, decision });

export const listPendingToolApprovals = () =>
  invoke<import('./attentionInbox').PendingApprovalSnapshot[]>('list_pending_tool_approvals_cmd');

export const listToolPermissionPolicies = () =>
  invoke<ToolPermissionPolicyList>('list_tool_permission_policies_cmd');

export const deleteToolPermissionPolicy = (
  scope: 'session' | 'forever',
  permissionKey: string,
) => invoke<void>('delete_tool_permission_policy_cmd', { scope, permissionKey });

export const clearToolPermissionPolicies = () =>
  invoke<void>('clear_tool_permission_policies_cmd');

export const discoverOpenRouterImageModels = () => invoke<import("./imageProviderCatalogHydration").RuntimeImageProviderPreset["models"]>("discover_openrouter_image_models_cmd");
