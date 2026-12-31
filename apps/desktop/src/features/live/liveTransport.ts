import type { ModelChoicesLoader, TurnModelSelection } from '../models/modelChoices';
import type { DuplexSelection } from './duplexPreference';
export type LiveProtocol = 'openAiRealtime' | 'openRouterRealtime' | 'geminiLive' | 'qwenRealtime' | 'qwenAudioLive' | 'grokVoice' | 'stepRealtime';
export type LivePhase = 'connecting' | 'listening' | 'analyzing' | 'stopping' | 'stopped' | 'error';
import type { Locale } from '../../i18n/types';
export type MeetingSkill = 'minutes' | 'translate' | 'actions' | 'questions';
export interface MeetingNotes {
  revision: number;
  people: Record<string, string>;
  aliases?: Record<string, string>;
  edits: Record<string, {speaker?: string; text?: string; marked?: boolean}>;
}
export interface MeetingSettings { skill: MeetingSkill; language: Locale; notes: MeetingNotes }
export interface MeetingResult { skill: MeetingSkill; language: Locale; text: string; atMs: number }
export interface LiveEntry { speakerId?: string; id: string; role: string; text: string; atMs: number; complete: boolean }
/** Host-side timings only. An absent observation is distinct from zero milliseconds. */
export interface LiveTransportMetrics {
  setupMs: number | null;
  reconnects: number;
  lastReconnectMs: number | null;
  lastFrameQueueMs: number | null;
  lastFrameWriteMs: number | null;
  lastCaptureToIngressMs?: number | null;
  prefetchedFrames?: number;
  prefetchedResponses?: number;
  lastAudioQueueMs: number | null;
  lastCommitAckMs: number | null;
  lastTranscriptMs: number | null;
  localTranscriptPairs?: number;
  localTranscriptMatches?: number;
  lastPairedLocalMs?: number | null;
  lastPairedRemoteMs?: number | null;
  lastResponseAckMs: number | null;
  duplicateFrames: number;
  staleFrames: number;
  controlsRevoked: number;
  audioCommits?: number;
  unexpectedCommits?: number;
  responseRequests?: number;
  responseStarts?: number;
}
export interface LiveMetrics {
  /** Latest cumulative provider snapshot, independent of local microphone audioMs. */
  providerUsage?: { seconds: number; activeSeconds?: number; pausedSeconds?: number; finalized: boolean };
  framesReceived: number;
  framesSubmitted: number;
  framesReplaced: number;
  audioMs: number;
  lastResponseMs: number | null;
  omittedEntries: number;
  transport?: LiveTransportMetrics;
}
export interface LiveSnapshot {
  /** The executing host and this exact protocol accept typed turns in this session. */
  textInput?: boolean;
  meetingResult?: MeetingResult;
  meeting?: MeetingSettings;
  pendingDelegations?: LiveDelegation[];
  voiceConversation?: boolean;
  id: string; mode: LiveProtocol | 'incremental'; model: string; phase: LivePhase;
  sampleRate: number; startedAt: string; sequence: number; entries: LiveEntry[];
  metrics: LiveMetrics; error: string | null;
}
export interface LiveRecord { snapshot: LiveSnapshot; summary: string | null }
export interface LiveConnection {
  /** The host executing tools owns the preference, including for a paired client. */
  computerUseMode?: 'standard' | 'fast';
  id: string; name: string; model: string; isDefault: boolean; externalAgent?: boolean;
  nativeProtocols: LiveProtocol[];
  duplexModels?: Partial<Record<LiveProtocol, string[]>>;
  duplexVoices?: Partial<Record<LiveProtocol, Record<string, { presets: string[]; custom: boolean }>>>;
  audioOnlyModels?: string[];
  toolModels?: string[];
  sessionDelegationModels?: string[];
  sessionDelegationHandler?: 'host' | 'client';
  duplexOnly?: boolean; voiceConversation?: boolean;
  vision: 'supported' | 'unsupported' | 'unknown';
}
export interface MeetingAsrSelection { connectionId: string | null; presetId: string; model: string }
export interface MeetingAsrChoice { selection: MeetingAsrSelection; account: string | null; nativeDiarization: boolean; isDefault: boolean }
export interface StartLiveRequest {
  asr?: MeetingAsrSelection;
  meeting?: Pick<MeetingSettings, 'skill' | 'language'>;
  voice?: string;
  chatTools?: boolean;
  agentMode?: { executionMode: 'normal' | 'plan'; powerMode?: 'standard' | 'nexus'; collaborationMode?: 'direct' | 'mixtureOfAgents' };
  conversationId?: string;
  voiceConversation?: boolean;
  modelSelection?: TurnModelSelection | null;
  connectionId: string; protocol: LiveProtocol | null; nativeModel: string | null; nativeEndpoint: string | null;
  microphone: boolean; images: boolean; purpose: string; intervalSeconds: number;
}
export interface LiveRecordRef { id: string; startedAt: string; model: string }
export interface LiveDelegation { id: string; prompt: string }
export type DuplexDelegate = (prompt: string, signal: AbortSignal, callId: string) => Promise<string>;
export type LiveEvent = { sessionId: string; sequence: number } & (
  { type: 'meetingResult'; result: MeetingResult } |
  { type: 'delegations'; pending: LiveDelegation[] } |
  { type: 'outputAudio'; itemId: string; contentIndex: number; data: string } |
  { type: 'playbackInterrupted' } |
  { type: 'state'; phase: LivePhase; error: string | null } |
  { type: 'entry'; entry: LiveEntry } | { type: 'metrics'; metrics: LiveMetrics }
);
export interface PhoneCapture {
  id: string; localOnly: boolean; keepAudio: boolean; foregroundOnly: boolean;
  muted: boolean; stopping: boolean; finished: boolean; samples: number; sampleRate: number;
  gaps: number; captionGaps: number; disconnected: boolean; bufferedMs: number; droppedMs: number;
  error: string | null;
}
export interface PhoneMeetingState { capture: PhoneCapture; snapshot: LiveSnapshot | null }
export interface PhoneMeetings {
  speech(): Promise<boolean>;
  recordings: import('./meetingAudio').NativeRecordings;
  start(request: StartLiveRequest | null, keepAudio: boolean, requestId: string): Promise<PhoneMeetingState>;
  activate(requestId: string, accept: boolean): Promise<void>;
  status(sessionId?: string, sequence?: number, revision?: number): Promise<PhoneMeetingState | null>;
  acknowledge(sessionId: string): Promise<void>;
  mute(sessionId: string, muted: boolean): Promise<void>;
  stop(sessionId: string): Promise<PhoneMeetingState | null>;
}
/** Optional pacing for an already selected display track. This interface
 * cannot open a capture device or grant access to another source. */
export interface LiveScreenSender {
  tick: () => void;
  reset: () => void;
  close: () => void;
}
export interface LiveScreenInput {
  track: MediaStreamTrack;
  intervalMs: number;
  read: () => Promise<string | null>;
  send: (jpeg: string) => Promise<unknown>;
  epoch: () => number | null;
  onError: (error: unknown) => void;
}
export interface LiveTransport {
  /** Native, system-approved screen observation on this phone only. */
  startPhoneScreen?: (request: StartLiveRequest) => Promise<LiveSnapshot>;
  foregroundScreenSender?: (input: LiveScreenInput) => LiveScreenSender;
  phoneMeetings?: PhoneMeetings;
  preferenceKey?: string;
  nativeScreenCapture?: boolean;
  incrementalMicrophone?: boolean;
  /** Ordered sends that may await acknowledgements concurrently (desktop defaults to one). */
  audioWindow?: number;
  recoverAudio?: () => void;
  connection?(listener: (state: 'connected' | 'reconnecting' | 'closed') => void): () => void;
  isTransientError?(error: unknown): boolean;
  connections(): Promise<LiveConnection[]>;
  speechChoices?(): Promise<MeetingAsrChoice[]>;
  recentChats?(): Promise<{ id: string; title: string }[]>;
  startBoundTask?(conversationId: string, sessionId: string, callId: string, prompt: string, signal: AbortSignal): Promise<string>;
  duplexPreference?(): Promise<DuplexSelection | null>;
  models?: ModelChoicesLoader;
  start(request: StartLiveRequest): Promise<LiveSnapshot>;
  snapshot(sessionId: string): Promise<LiveSnapshot>;
  text?(sessionId: string, text: string): Promise<void>;
  frame(sessionId: string, mimeType: string, data: string): Promise<void>;
  audio(sessionId: string, data: Uint8Array): Promise<void>;
  truncatePlayback?(sessionId: string, position: PlaybackPosition): Promise<void>;
  resolveDelegation?(sessionId: string, id: string, result: string): Promise<void>;
  stop(sessionId: string): Promise<LiveSnapshot>;
  editMeeting?(sessionId: string, meeting: MeetingSettings): Promise<MeetingSettings>;
  summarize(sessionId: string, connectionId: string, modelSelection?: TurnModelSelection | null): Promise<LiveRecord>;
  list(): Promise<LiveRecordRef[]>;
  olderRecords?(before: [startedAt: string, id: string]): Promise<LiveRecordRef[]>;
  load(sessionId: string): Promise<LiveRecord>;
  deleteRecord?(sessionId: string): Promise<void>;
  subscribe(listener: (event: LiveEvent) => void): Promise<() => void>;
}
export interface PlaybackPosition { itemId: string; contentIndex: number; audioEndMs: number; playbackOverrun?: boolean }
export const liveEnded = (phase: LivePhase) => phase === 'stopped' || phase === 'error';
export function encodeLiveAudio(data: Uint8Array): string {
  // Paired peers use JSON. Prefer native Base64 where the WebView has it.
  const native = (data as Uint8Array & { toBase64?: () => string }).toBase64;
  if (native) return native.call(data);
  const chunks: string[] = [];
  for (let offset = 0; offset < data.length; offset += 8192) {
    chunks.push(String.fromCharCode(...data.subarray(offset, offset + 8192)));
  }
  return btoa(chunks.join(''));
}
export function applyLiveEvent(snapshot: LiveSnapshot, event: LiveEvent): LiveSnapshot {
  if (snapshot.id !== event.sessionId || event.sequence <= snapshot.sequence) return snapshot;
  const next = { ...snapshot, sequence: event.sequence };
  if (event.type === 'state') return { ...next, phase: event.phase, error: event.error };
  if (event.type === 'metrics') return { ...next, metrics: event.metrics };
  if (event.type === 'meetingResult') return { ...next, meetingResult: event.result };
  if (event.type === 'delegations') return { ...next, pendingDelegations: event.pending };
  if (event.type !== 'entry') return next;
  const entries = [...snapshot.entries];
  const index = entries.findIndex(entry => entry.id === event.entry.id);
  if (index < 0) entries.push(event.entry); else entries[index] = event.entry;
  return { ...next, entries: entries.slice(-160) };
}
