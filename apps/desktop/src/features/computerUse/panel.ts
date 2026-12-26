import type { Gesture } from './GestureTrail';

import type { LiveProtocol } from '../live/liveTransport';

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

export interface PanelLaunch {
  voiceTicket?: string;
  fastModel?: FastModelChoice;
  observeForeground?: boolean;
  useModelReasoning?: boolean;
  signal: AbortSignal;
}
export type PanelSubmit = (text: string, instructions?: string, launch?: PanelLaunch) => Promise<boolean>;

export type ComputerPanelCommand =
  | {kind:'liveText'; id:string; captureId:string; text:string}
  | { kind: 'submit'; id: string; text: string; recordingId?: string }
  | { kind: 'stop'; launchId?: string; runId?: string; dictationId?: string }
  | { kind: 'startDictation'; id:string; continuous?:boolean; after?:string }
  | { kind: 'finishDictation' | 'cancelDictation'; id: string }
  | { kind: 'clear' | 'collapse' | 'expand' | 'drag' | 'close' };

export type ComputerPanelAction =
  | (ComputerPanelCommand & {epoch: string})
  | {kind: 'inline' | 'nativeClose' | 'rendererLost'};

export type SpeechStatus = 'understanding' | 'noAction' | 'targetChanged' | 'screenDelayed' | 'invalidAction' | 'noTranscript';

export interface ComputerPanelData {
  epoch: string;
  workspaceId?:string|null;
  runId?: string;
  plan: boolean;
  busy: boolean;
  canSend: boolean;
  approval: boolean;
  review?:import('../../types/conversation').ApprovalRequest;
  path?: Gesture[];
  notice: string;
  response?: {id: string; accepted: boolean; listenAgain?: boolean};
  micBlocked: boolean;
  realtime?: {model: string; textInput?: boolean; app?: string; speech?: SpeechStatus; unconfirmed?: boolean};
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

export interface ComputerPreferences {
  voiceMode?: 'auto' | 'dictate';
  realtime?: FastVoiceChoice;
  fastModel?: FastModelChoice;
  observeForeground?: boolean;
  useModelReasoning?: boolean;
  autoSend: boolean;
  continuous?: boolean;
  instructions: string;
  pet?: boolean;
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
      ['geminiLive','openAiRealtime','qwenRealtime'].includes(voice.protocol)
      ? {connectionId:voice.connectionId, protocol:voice.protocol, model:voice.model} : undefined;
    return { realtime, voiceMode:value.voiceMode==='dictate'?'dictate':'auto', fastModel, observeForeground:value.observeForeground !== false, useModelReasoning: value.useModelReasoning === true, autoSend: value.autoSend !== false, instructions: typeof value.instructions === 'string' ? value.instructions : '',
      continuous: value.autoSend !== false && (value.continuous === true || value.autoSend===undefined),
      pet: typeof value.pet === 'boolean' ? value.pet : undefined };
  } catch {
    return { autoSend:true, continuous:true, observeForeground:true, instructions: '' };
  }
}
