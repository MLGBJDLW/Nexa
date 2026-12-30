import { useEffect, useState } from 'react';
import { allowsRealtime, type ComputerPreferences, type FastVoiceChoice } from './panel';
import { desktopLiveTransport } from '../live/desktopLiveTransport';
import type { LiveConnection } from '../live/liveTransport';
import { supportsOpenRouterControl, type DuplexSelection } from '../live/duplexPreference';

export function fastVoiceModels(list: LiveConnection[]) {
  return list.flatMap(connection => connection.externalAgent ? [] :
    (['openAiRealtime','geminiLive','qwenRealtime','openRouterRealtime'] as const).flatMap(protocol =>
      (connection.duplexModels?.[protocol] ?? [])
        .filter(model=>protocol === 'openRouterRealtime'
          ? supportsOpenRouterControl(connection,model)
          : connection.toolModels?.includes(model) && !connection.audioOnlyModels?.includes(model))
        .map(model=>({connectionId:connection.id,protocol,model,name:connection.name}))));
}

// Never silently choose an unrelated account. Prefer a compatible saved
// voice selection, then the current chat's own visual realtime capability.
export function automaticVoice(list: LiveConnection[], saved?: DuplexSelection | null, current?: string) {
  const models = fastVoiceModels(list);
  const match = saved
    ? models.find(item=>item.connectionId===saved.connectionId && item.model===saved.model && item.protocol===saved.protocol)
      ?? (saved.protocol === 'openRouterRealtime' ? undefined : models.find(item=>item.connectionId===saved.connectionId))
    : models.find(item=>item.connectionId===current);
  if (!match) return undefined;
  const {connectionId,protocol,model} = match;
  return {connectionId,protocol,model};
}

export function useFastVoiceChoice(prefs:ComputerPreferences, current?:string) {
  const enabled = allowsRealtime(prefs);
  const pinnedRouter = prefs.realtime?.protocol === 'openRouterRealtime' ? prefs.realtime : undefined;
  const follow = enabled && (!!pinnedRouter || (!prefs.realtime && prefs.voiceMode!=='dictate'));
  const [revision,refresh]=useState(0);
  const [result,setResult]=useState<{current?:string; revision:number; pinned?: string; choice?:FastVoiceChoice}>();
  const pinned = pinnedRouter && JSON.stringify([pinnedRouter.connectionId,pinnedRouter.model]);
  useEffect(()=>{
    if (!follow) {setResult(undefined);return;}
    const changed=()=>refresh(n=>n+1);
    window.addEventListener('nexa:duplex-preference-changed',changed);
    let active=true;
    void Promise.all([desktopLiveTransport.connections(),pinnedRouter ?? desktopLiveTransport.duplexPreference?.()])
      .then(([list,saved])=>{
        const choice=automaticVoice(list,saved,current);
        if(active) setResult({current,revision,pinned,choice});
      })
      .catch(()=>{if(active) setResult({current,revision,pinned});});
    return ()=>{active=false;window.removeEventListener('nexa:duplex-preference-changed',changed);};
  },[follow,current,revision,pinned]);
  const pending=follow && (!result || result.current!==current || result.revision!==revision || result.pinned!==pinned);
  return {pending,revision,choice:enabled ? (follow ? (!pending ? result?.choice : undefined) : prefs.realtime) : undefined};
}
