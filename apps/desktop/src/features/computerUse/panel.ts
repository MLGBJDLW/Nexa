import type { ImageAttachment, VisionTurnOverride } from '../../types/conversation';
import type { VoiceAvailability, VoiceStatus } from '../live/ChatDuplexControl';
import type { Gesture } from './GestureTrail';

export interface PanelScreenshot {
  id: string;
  agentId: string;
  image: ImageAttachment;
  vision: VisionTurnOverride | null;
}
export interface PanelLaunch {
  signal: AbortSignal;
  onConversationAllocated?: (id: string) => void;
}
export type PanelSubmit = (text: string, instructions?: string, shot?: PanelScreenshot, launch?: PanelLaunch) => Promise<boolean>;

export type ComputerPanelCommand =
  | { kind: 'submit'; id: string; text: string; voiceId?: string; screenshotId?: string; recordingId?: string }
  | { kind: 'detach'; screenshotId: string }
  | { kind: 'stop'; launchId?: string; runId?: string; voiceId?: string; dictationId?: string }
  | { kind: 'startDictation'; id:string; continuous?:boolean; after?:string }
  | { kind: 'finishDictation' | 'cancelDictation'; id: string }
  | { kind: 'setMute'; voiceId: string; muted: boolean }
  | { kind: 'endVoice'; voiceId: string }
  | { kind: 'settings'; section?: 'voice' | 'dictation' }
  | { kind: 'startVoice' | 'chat' | 'source' | 'clear' | 'collapse' | 'expand' | 'drag' | 'close' };

export type ComputerPanelAction =
  | (ComputerPanelCommand & {epoch: string})
  | {kind: 'inline' | 'nativeClose' | 'rendererLost'};

export interface ComputerPanelData {
  epoch: string;
  runId?: string;
  fast: boolean;
  plan: boolean;
  model: string;
  busy: boolean;
  canSend: boolean;
  approval: boolean;
  path?: Gesture[];
  voiceAvailability: VoiceAvailability;
  voiceId?: string;
  screenshotId?: string;
  voiceBusy: boolean;
  voiceStatus?: VoiceStatus;
  heard?: string;
  runTokens?: number;
  muted: boolean;
  sharing: boolean;
  frames: number;
  reply: string;
  replyReady?: boolean;
  notice: string;
  response?: {id: string; accepted: boolean; listenAgain?: boolean};
  micBlocked: boolean;
  continuous?: boolean;
  handsFree?: boolean;
  dictation?: { id: string; recording: boolean; processing: boolean; partial: string };
  transcript?: { id: string; text: string; auto: boolean };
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
  autoSend: boolean;
  continuous?: boolean;
  instructions: string;
  pet?: boolean;
}

export function readComputerPreferences(): ComputerPreferences {
  try {
    const value = JSON.parse(localStorage.getItem(PANEL_PREFERENCES) || '{}');
    return { autoSend: value.autoSend === true, instructions: typeof value.instructions === 'string' ? value.instructions : '',
      continuous: value.autoSend === true && value.continuous === true,
      pet: typeof value.pet === 'boolean' ? value.pet : undefined };
  } catch {
    return { autoSend: false, instructions: '' };
  }
}
