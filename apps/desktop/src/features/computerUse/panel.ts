import type { Gesture } from './GestureTrail';

import type { LiveProtocol } from '../live/liveTransport';
import { liveModelInfo } from '../live/duplexPreference.ts';

export interface FastVoiceChoice {
  connectionId: string;
  protocol: LiveProtocol;
  model: string;
}

export interface FastModelChoice {
  connectionId: string;
  provider: string;
  providerEndpointId: string | null;
  model: string;
}

export type WorkflowCommand = 'pause'|'resume'|'retry'|'cancel';
export type AnnotationCommand = 'list'|'undo'|'redo'|'clear'|'dismiss';
export interface AnnotationState { enabled:boolean; displays:{index:number;count:number;ids:string[]}[] }
export interface ControlWorkflow {
  id: string;
  state: 'queued'|'running'|'ready'|'paused'|'done'|'cancelled'|'expired'|'blocked';
  remaining: number;
  matchedSteps?: number;
  totalSteps?: number;
  limit?: number;
  expiresAt?: number;
  reason?: string;
}

// This only controls the visibility of the one-click shortcut. The host
// validates the exact request, selected window and remaining work.
export function suggestLongTask(request: string): boolean {
  if (request.length>4096 || /[?？]|提交|支付|删除|发送|转账|打开|切换|不要|别点|如果|取消|确认|等我|禁止|请勿|直到|等到|回车|\b(?:send|delete|pay|submit|open|switch|unless|if|cancel|wait|stop|until|not|confirm)\b/iu.test(request)) return false;
  const parts = request.trim().split(/[,，;；。\r\n]+|然后|接着|随后|最后|再(?=点击?|单击|选择|选中|输入|键入|滚动|拖动|拖拽|移动到|移到|按|[向往][上下][滚滑])|\s+(?:and then|then|and|next|finally|after that)\s+/iu)
    .map(part=>part.trim()).filter(Boolean);
  return parts.length>=2 && parts.length<=24 && parts.every(part=>
    /点|单击|选择|选中|聚焦|滚动|[向往][上下][滚滑]|移动|移到|悬停|拖动|拖拽|输入|键入|(?:按下?\s*|\bpress\s+)(?:shift\+)?tab\b|\b(?:click|move|drag|tap|type|scroll|select|focus|hover)\b/iu.test(part));
}

export interface PanelLaunch {
  workflowApproved?: boolean;
  rebind?: { id:string; key:string };
  voiceTicket?: string;
  fastModel?: FastModelChoice;
  useModelReasoning?: boolean;
  adaptive?: boolean;
  signal: AbortSignal;
}
export type PanelSubmit = (text: string, instructions?: string, launch?: PanelLaunch) => Promise<boolean>;

export type ComputerPanelCommand =
  | {kind:'liveText'; id:string; captureId:string; text:string}
  | { kind: 'submit'; id: string; text: string; recordingId?: string; workflowApproved?: boolean; recoveryKey?: string }
  | { kind: 'workflow'; action: WorkflowCommand; id: string }
  | { kind: 'annotation'; action: AnnotationCommand; displayIndex: number; workspace: string }
  | { kind: 'stop'; launchId?: string; runId?: string; dictationId?: string }
  | { kind: 'startDictation'; id:string; liveView?:boolean; continuous?:boolean; after?:string }
  | { kind: 'finishDictation' | 'cancelDictation'; id: string }
  | { kind: 'clear'; recoveryId?: string }
  | { kind: 'recall' | 'collapse' | 'expand' | 'drag' | 'close' };

export type ComputerPanelAction =
  | (ComputerPanelCommand & {epoch: string})
  | {kind: 'inline' | 'nativeClose' | 'rendererLost'};

export type SpeechStatus = 'understanding' | 'noAction' | 'targetChanged' | 'screenDelayed' | 'invalidAction' | 'noTranscript';

export interface ComputerPanelData {
  workflowAvailable?: boolean;
  workflow?: ControlWorkflow;
  annotationAvailable?: boolean;
  annotations?: AnnotationState;
  epoch: string;
  workspaceId?:string|null;
  runId?: string;
  // Host run identity is for correlating the native Stop only. The panel
  // action still carries the independent renderer's stream token above.
  controlRunId?: string;
  // Compatibility field checked by the native panel's capture handshake.
  plan: false;
  busy: boolean;
  canSend: boolean;
  approval: boolean;
  review?:import('../../types/conversation').ApprovalRequest;
  path?: Gesture[];
  operationSource?: import('./operationSource').OperationSource;
  displays?: import('./operationSource').DisplayOverview;
  notice: string;
  answered?: boolean;
  guideVisible?: boolean;
  canRecall?: boolean;
  recovered?: {id:string;text:string;workflowId?:string;recoveryKey?:string};
  progress?: 'accepted'|'viewing'|'checking'|'operating'|'draining'|'recognizing'|'connecting'|'discarded';
  response?: {id: string; accepted: boolean; listenAgain?: boolean};
  micBlocked: boolean;
  realtime?: {model: string; protocol?: LiveProtocol; hint?: string; sharing?: boolean; textInput?: boolean; app?: string; speech?: SpeechStatus; unconfirmed?: boolean};
  continuous?: boolean;
  handsFree?: boolean;
  dictation?: { id: string; recording: boolean; processing: boolean; levels: number[] };
  transcript?: { id: string; text: string; auto: boolean; listenAgain?: boolean };
  pet?: boolean;
}

export interface ComputerPanelView {
  owner: string;
  revision: number;
  collapsed: boolean;
  data: ComputerPanelData;
}

export const TOGGLE_EVENT = 'nexa:toggle-computer-use';
export const PANEL_PREFERENCES = 'nexa.computerUse.preferences';

// Host errors can include account names, service URLs and unpublished text.
// Only a fixed set of recovery messages is suitable for an always-on-top bar.
export function panelErrorKey(cause: unknown, voice = false) {
  const detail = cause instanceof Error ? cause.name + ' ' + cause.message : String(cause);
  if (/uncertain|unconfirmed|may have been delivered|persistence_failed/i.test(detail)) return 'settings.fastCheckPrevious';
  if (detail.includes('Nexa Mode requires a direct API model')) return 'settings.fastNeedsDirectModel';
  if (voice && /notallowederror|permission.denied|microphone.permission/i.test(detail)) return 'voice.permissionDenied';
  if (/missing.*(?:api.key|configuration)|no.*model configured|select a.*model/i.test(detail)) return 'chat.noConfigError';
  if (/disconnect|connection (?:failed|closed)|network error|timed out/i.test(detail)) return 'settings.fastConnectionLost';
  return voice ? 'settings.computerUseSpeechSetup' : 'settings.fastFailed';
}

export type SurfaceMode = 'auto' | 'screen' | 'tools';
export interface ComputerPreferences {
  surfaceMode?: SurfaceMode;
  surfaceProjectId?: string;
  voiceMode?: 'auto' | 'dictate';
  realtime?: FastVoiceChoice;
  fastModel?: FastModelChoice;
  useModelReasoning?: boolean;
  adaptive?: boolean;
  rapidReply?: boolean;
  autoSend: boolean;
  continuous?: boolean;
  instructions: string;
  pet?: boolean;
}

export function allowsRealtime(prefs: ComputerPreferences): boolean {
  // Realtime speech tickets carry no project grant. Dictation uses the
  // typed path and keeps the selected workspace attached to this turn.
  return (!prefs.surfaceMode || prefs.surfaceMode === 'auto') && !prefs.surfaceProjectId?.trim();
}

// The selected folder paths, project name, history and system prompt stay
// out of the request. The host resolves and revalidates the project by ID.
export function controlSurface(prefs: ComputerPreferences) {
  const mode = prefs.surfaceMode ?? 'auto';
  const projectId = mode === 'screen' ? undefined : prefs.surfaceProjectId?.trim();
  if (mode === 'auto' && !projectId) return undefined;
  return { mode, ...(projectId && {projectId}) };
}

// This selector is also checked in Rust against the saved connection and
// the full request. Pinned control models and custom instructions win.
export function supportsRapidReply(
  actor: {provider:string; model:string; baseUrl?:string|null}|undefined|null,
  settings: ComputerPreferences,
) {
  if (actor?.provider!=='qwen' || actor.model!=='qwen4-max' || !actor.baseUrl ||
      settings.fastModel || settings.useModelReasoning || settings.instructions.trim())return false;
  try {
    const url=new URL(actor.baseUrl);
    return url.origin==='https://token-plan.cn-beijing.maas.aliyuncs.com' &&
      !url.username && !url.password && !url.search && !url.hash;
  } catch { return false; }
}

export function readComputerPreferences(): ComputerPreferences {
  try {
    const value = JSON.parse(localStorage.getItem(PANEL_PREFERENCES) || '{}');
    const model = value.fastModel;
    const fastModel = model && typeof model.connectionId === 'string' && typeof model.provider === 'string'
      && typeof model.model === 'string' ? {connectionId:model.connectionId,provider:model.provider,
        providerEndpointId:typeof model.providerEndpointId === 'string' ? model.providerEndpointId : null,model:model.model} : undefined;
    const voice = value.realtime;
    const realtime = typeof voice?.connectionId === 'string' && typeof voice.model === 'string' &&
      (['geminiLive','openAiRealtime','qwenRealtime'].includes(voice.protocol)
        || (voice.protocol === 'openRouterRealtime'
          && liveModelInfo(voice.protocol, voice.model)?.capabilities?.fastControl === true))
      ? {connectionId:voice.connectionId, protocol:voice.protocol, model:voice.model} : undefined;
    const surfaceMode = value.surfaceMode === 'screen' || value.surfaceMode === 'tools' ? value.surfaceMode : 'auto';
    const surfaceProjectId = typeof value.surfaceProjectId === 'string' && value.surfaceProjectId.trim()
      ? value.surfaceProjectId.trim() : undefined;
    return { surfaceMode, surfaceProjectId, realtime, rapidReply:value.rapidReply!==false, voiceMode:value.voiceMode==='dictate'?'dictate':'auto', fastModel, adaptive:value.adaptive===true, useModelReasoning: value.useModelReasoning === true, autoSend: value.autoSend !== false, instructions: typeof value.instructions === 'string' ? value.instructions : '',
      continuous: value.autoSend !== false && (value.continuous === true || value.autoSend===undefined),
      pet: typeof value.pet === 'boolean' ? value.pet : undefined };
  } catch {
    return { autoSend:true, continuous:true, instructions: '' };
  }
}
