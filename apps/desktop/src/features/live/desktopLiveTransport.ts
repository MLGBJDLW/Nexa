import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { LiveEvent, LiveTransport } from './liveTransport';
import { legacyDuplexPreference, type DuplexSelection } from './duplexPreference';
import { cachedModelChoices } from '../models/modelChoices';

let checkedLegacyPreference = false;
export async function readDesktopDuplexPreference(): Promise<DuplexSelection | null> {
  const legacy = checkedLegacyPreference ? null : legacyDuplexPreference('desktop');
  const selection = await invoke<DuplexSelection | null>('live_duplex_preference_cmd', { legacy });
  checkedLegacyPreference = true;
  return selection;
}

export const desktopLiveTransport: LiveTransport = {
  preferenceKey: 'desktop',
  nativeScreenCapture: true,
  connections: () => invoke('live_connections_cmd'),
  speechChoices: () => invoke('meeting_asr_choices_cmd'),
  recentChats: () => invoke('list_conversations_cmd'),
  duplexPreference: readDesktopDuplexPreference,
  models: cachedModelChoices((connectionId, probe) => invoke('model_choices_cmd', { connectionId, model: probe?.model })),
  start: request => invoke('start_live_cmd', { request }),
  snapshot: sessionId => invoke('live_snapshot_cmd', { sessionId }),
  text: (sessionId, text) => invoke('live_text_cmd', { sessionId, text }),
  frame: (sessionId, mimeType, data) => invoke('live_frame_cmd', { sessionId, mimeType, data }),
  audio: (sessionId, data) => invoke('live_audio_cmd', data, { headers: { 'x-nexa-live-session': sessionId } }),
  truncatePlayback: (sessionId, position) => invoke('truncate_live_playback_cmd', { sessionId, ...position }),
  resolveDelegation: (sessionId, id, result) => invoke('live_resolve_delegation_cmd', { sessionId, id, result }),
  stop: sessionId => invoke('stop_live_cmd', { sessionId }),
  editMeeting: (sessionId, meeting) => invoke('edit_live_meeting_cmd', { sessionId, meeting }),
  summarize: (sessionId, connectionId, modelSelection) => invoke('summarize_live_cmd', { sessionId, connectionId, modelSelection }),
  list: () => invoke('list_live_records_cmd'),
  olderRecords: before => invoke('list_live_records_cmd', { before }),
  load: sessionId => invoke('load_live_record_cmd', { sessionId }),
  deleteRecord: sessionId => invoke('delete_live_record_cmd', { sessionId }),
  subscribe: listener => listen<LiveEvent>('live:event', event => listener(event.payload)),
};

export async function saveDuplexPreference(selection: DuplexSelection) {
  await invoke('save_live_duplex_preference_cmd', { selection });
  window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
}
