import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { agentSteer, deleteConversation, listAgentConfigs, onAgentConfigsChanged } from '../../lib/api';
import { useAgentStream } from '../../lib/useAgentStream';
import { useApprovalQueue } from '../../lib/useApprovalQueue';
import { modelSelectionForConfig } from '../../lib/conversationModelSelection';
import { streamStore } from '../../lib/streamStore';
import type { AgentConfig } from '../../types/conversation';
import type { ComputerPreferences, PanelSubmit } from './panel';
import { useFastVoiceChoice } from './voiceRoute';

// A panel owns a private run stream. Opening it does not write anything,
// navigate, bind a chat draft, or gain access to a chat's files and tools.
export function useFastWorkspace(owner:string, preferences:ComputerPreferences) {
  const [agentConfig,setAgent]=useState<AgentConfig|null>(null);
  const [loading,setLoading]=useState(true);
  const [error,setError]=useState('');
  const [activeId,setId]=useState<string>();
  const session=useRef<string|undefined>(undefined);
  const voiceBound=useRef(false);
  const creating=useRef(false);
  const mounted=useRef(false);
  const stream=useAgentStream(activeId??null);
  const voice=useFastVoiceChoice(preferences,agentConfig?.id);
  // Rotate the host-issued workspace on a route change. No previous
  // microphone ticket, conversation or pending allocation crosses accounts.
  const scope=JSON.stringify([owner,agentConfig?.id,agentConfig?.provider,agentConfig?.baseUrl,
    modelSelectionForConfig(agentConfig),voice.revision,preferences.voiceMode,preferences.realtime,preferences.fastModel,preferences.instructions,
    preferences.observeForeground,preferences.useModelReasoning]);
  const epoch=useMemo(()=>crypto.randomUUID(),[scope]);
  const currentEpoch=useRef(epoch);
  useLayoutEffect(()=>{
    if(currentEpoch.current===epoch)return;
    currentEpoch.current=epoch;
    if(activeId&&stream.isStreaming)stream.stop(activeId);
    session.current=undefined;
    setId(undefined);
    setError('');
  },[epoch,activeId,stream]);
  const {current:approval}=useApprovalQueue(activeId??'');
  useLayoutEffect(()=>{mounted.current=true;return ()=>{mounted.current=false;};},[]);
  useEffect(()=>{
    let revision=0;
    const refresh=()=>{
      const request=++revision;
      void listAgentConfigs().then(rows=>{
        if(request===revision)setAgent(rows.find(row=>row.isDefault)??rows[0]??null);
      }).catch(cause=>{if(request===revision)setError(String(cause));})
        .finally(()=>{if(request===revision)setLoading(false);});
    };
    const unsubscribe=onAgentConfigsChanged(refresh);
    refresh();
    return ()=>{++revision;unsubscribe();};
  },[]);
  const ensure=useCallback(async(signal:AbortSignal,forVoice=false)=>{
    signal.throwIfAborted();
    // Automatic voice discovery may finish after the first typed launch.
    // Never abort that text turn just because an audio route was found.
    if(session.current && (!forVoice || voiceBound.current))return session.current;
    if(!agentConfig || creating.current)throw new Error('Nexa Mode is not ready');
    creating.current=true;
    try{
      const id=await invoke<string>('create_fast_workspace_cmd',{connectionId:agentConfig.id,owner,epoch,
        voice:voice.choice ? {...voice.choice,fastModel:preferences.fastModel,
          instructions:preferences.instructions.trim(),observeForeground:!!preferences.observeForeground,
          useModelReasoning:!!preferences.useModelReasoning} : null});
      if(!id)throw new Error('Nexa Mode could not start');
      if(signal.aborted || !mounted.current || currentEpoch.current!==epoch){
        // No action has been submitted against this private allocation.
        await deleteConversation(id).catch(()=>{});
        throw new DOMException('Cancelled','AbortError');
      }
      session.current=id;voiceBound.current=!!voice.choice;setId(id);return id;
    }finally{creating.current=false;}
  },[agentConfig,owner,epoch,preferences,voice.choice]);

  const submit:PanelSubmit=async (message,instructions,launch)=>{
    if(!launch || !agentConfig || launch.signal.aborted || approval)return false;
    setError('');
    const id=await ensure(launch.signal);
    launch.signal.throwIfAborted();
    const active=streamStore.selectStream(id,s=>s);
    if(active?.isStreaming){
      // A spoken correction owns a fresh, revocable native handoff. It
      // cannot become steering for an older command that is winding down.
      if(launch.voiceTicket)return false;
      await agentSteer(id,message);
      return !launch.signal.aborted;
    }
    await stream.send({
      conversationId:id,message,agentConfigId:agentConfig.id,modelSelection:modelSelectionForConfig(agentConfig),
      executionMode:'normal',powerMode:'standard',collaborationMode:'direct',orchestrationProfile:'balanced',
      userArtifacts:{
        kind:'fastComputerUse',computerUseFast:true,skipPersonalMemory:true,
        ...(launch.voiceTicket && {computerUseTicket:launch.voiceTicket}),
        ...(launch.fastModel && {computerUseModel:launch.fastModel}),
        ...(launch.observeForeground && {computerUseObserveForeground:true}),
        ...(launch.useModelReasoning && {computerUseModelReasoning:true}),
        ...(instructions?.trim() && {computerUseInstructions:instructions.trim()}),
      },
    },{propagateErrors:true,signal:launch.signal});
    return !launch.signal.aborted;
  };
  // A completion can arrive as one terminal packet. The stream projection
  // moves that answer into the final round and clears its provisional text.
  const finalRound=stream.streamRounds[stream.streamRounds.length-1];
  const answer=stream.streamText || (!stream.isStreaming && !stream.error ? finalRound?.reply : '') || '';
  return {agentConfig,loading,activeId,ensure,submit,approval,epoch,voice,isStreaming:stream.isStreaming,
    toolCalls:stream.toolCalls,error:error||stream.error,streamText:answer,
    needsReview:!!approval||stream.taskRun?.status==='waiting_approval'||stream.toolCalls.some(call=>call.status==='approvalPending'),
    stop:()=>{if(activeId)stream.stop(activeId);}};
}
