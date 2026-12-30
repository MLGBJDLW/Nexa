import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { agentSteer, deleteConversation, listAgentConfigs, onAgentConfigsChanged } from '../../lib/api';
import { useAgentStream } from '../../lib/useAgentStream';
import { useStreamSelector } from '../../lib/useStreamSelector';
import { useApprovalQueue } from '../../lib/useApprovalQueue';
import { modelSelectionForConfig } from '../../lib/conversationModelSelection';
import { streamStore } from '../../lib/streamStore';
import type { AgentConfig } from '../../types/conversation';
import { controlSurface, supportsRapidReply, type ComputerPreferences, type PanelSubmit,
  type ControlWorkflow, type WorkflowCommand } from './panel';
import { firstControlSentence, visibleControlReply } from './fastReply';
import { useFastVoiceChoice } from './voiceRoute';

type WorkflowReply = ControlWorkflow & { ticket?: string };
type WorkflowRun = {
  id:string; workspace:string; generation:number; paused:boolean;
  timer?:ReturnType<typeof setTimeout>;
  unsubscribe?:()=>void;
  pendingChecks?:number;
  trackProgress?:boolean;
  controller:AbortController;
  command:(action:WorkflowCommand|'poll'|'progress')=>Promise<WorkflowReply>;
  send:(ticket:string,signal:AbortSignal)=>Promise<unknown>;
};

function disarmWakeup(run:WorkflowRun) {
  clearTimeout(run.timer);
  run.unsubscribe?.();
  run.unsubscribe=undefined;
}

// The stream's terminal edge wakes the scheduler. Only the native
// scheduler can decide whether progress warrants a new single-use ticket.
function useControlWorkflow(epoch:string, stop:(workspace:string)=>void, fail:(error:string)=>void) {
  const current=useRef<WorkflowRun|undefined>(undefined);
  const [workflow,setWorkflow]=useState<ControlWorkflow>();
  function retire(run:WorkflowRun) {
    if(current.current!==run)return;
    current.current=undefined;
    disarmWakeup(run);
    ++run.generation;
    run.controller.abort();
  }
  function cancel(run:WorkflowRun) {
    retire(run);
    void run.command('cancel').catch(()=>{});
  }
  useLayoutEffect(()=>{
    setWorkflow(undefined);
    return ()=>{const run=current.current;if(run)cancel(run);};
  },[epoch]);

  async function drive(run:WorkflowRun, action:WorkflowCommand|'poll', first?:WorkflowReply) {
    if(current.current!==run)return;
    const generation=++run.generation;
    disarmWakeup(run);
    const live=()=>current.current===run && run.generation===generation;
    const schedule=(justLaunched=false)=>{
      if(!live())return;
      // Wait until send resolves before subscribing. If the turn finished
      // during that await, the snapshot below delivers its edge once.
      let seenStreaming=justLaunched;
      let fired=false;
      const wake=()=>{
        if(fired||!live())return;
        fired=true;
        disarmWakeup(run);
        queueMicrotask(()=>{if(live())void drive(run,'poll');});
      };
      const check=()=>{
        const active=streamStore.selectStream(run.workspace,s=>s?.isStreaming);
        if(active)seenStreaming=true;
        else if(active===false&&seenStreaming)wake();
      };
      run.unsubscribe=streamStore.subscribe(id=>{if(id===run.workspace)check();});
      // A native run can be committing after the terminal packet. Do not
      // spin on the old idle snapshot or resubmit a queued ticket.
      const active=streamStore.selectStream(run.workspace,s=>s?.isStreaming);
      const delay=active ? 1500 : Math.min(1200,80*2**Math.min(4,run.pendingChecks??0));
      if(!active&&!justLaunched)run.pendingChecks=(run.pendingChecks??0)+1;
      run.timer=setTimeout(wake,delay);
      check();
    };
    if(action==='cancel'||action==='pause'){
      run.controller.abort();
      stop(run.workspace);
    }
    if(action==='poll'&&!first&&streamStore.selectStream(run.workspace,s=>s)?.isStreaming){
      schedule();
      // The ticket budget is independent of checklist progress. Refresh
      // only the counters while the current run still owns the stream.
      if (run.trackProgress) {
        const status=await run.command('progress').catch(()=>undefined);
        if (live() && status?.id===run.id && status.state==='running') {
          setWorkflow(previous=>previous?.id===run.id && previous.matchedSteps!==status.matchedSteps
            ? {...previous,matchedSteps:status.matchedSteps,totalSteps:status.totalSteps} : previous);
        }
      }
      return;
    }
    try{
      const {ticket,...status}=first??await run.command(action);
      if(!live()||status.id!==run.id)return;
      run.trackProgress=typeof status.totalSteps==='number';
      setWorkflow(status);
      if(['cancelled','blocked','expired','done'].includes(status.state)){retire(run);return;}
      run.paused=status.state==='paused';
      if(run.paused)return;
      if(ticket){
        if(streamStore.selectStream(run.workspace,s=>s)?.isStreaming)throw new Error('Another turn is active.');
        if(run.controller.signal.aborted)run.controller=new AbortController();
        await run.send(ticket,run.controller.signal);
        if(!live())return;
        run.pendingChecks=0;
        if(live())setWorkflow({...status,state:'running'});
      }
      schedule(!!ticket);
    }catch(cause){
      if(!live())return;
      cancel(run);
      setWorkflow({id:run.id,state:'blocked',remaining:0});
      fail(String(cause));
      if(first)throw cause;
    }
  }
  async function start(run:WorkflowRun,status:WorkflowReply){
    if(current.current)cancel(current.current);
    current.current=run;
    await drive(run,'poll',status);
  }
  async function workflowAction(action:WorkflowCommand, expectedId?:string) {
    const run=current.current;
    if(!run||(expectedId&&expectedId!==run.id))return;
    if((action==='resume'||action==='retry')&&!run.paused)return;
    await drive(run,action);
  }
  return {workflow,start,workflowAction,current,clearOutcome:()=>{if(!current.current)setWorkflow(undefined);}};
}

// A panel owns a private run stream. Opening it does not write anything,
// navigate, bind a chat draft, or gain access to a chat's files and tools.
export function useFastWorkspace(owner:string, preferences:ComputerPreferences) {
  const [agentConfig,setAgent]=useState<AgentConfig|null>(null);
  const [loading,setLoading]=useState(true);
  const [error,setError]=useState('');
  const [activeId,setId]=useState<string>();
  const session=useRef<string|undefined>(undefined);
  const voiceBound=useRef(false);
  const creating=useRef<{signal:AbortSignal;finished:Promise<void>}|null>(null);
  const mounted=useRef(false);
  const stream=useAgentStream(activeId??null);
  const voice=useFastVoiceChoice(preferences,agentConfig?.id);
  const surface=controlSurface(preferences);
  const rapid=preferences.rapidReply!==false && supportsRapidReply(agentConfig,preferences);
  // Rotate the host-issued workspace on a route change. No previous
  // microphone ticket, conversation or pending allocation crosses accounts.
  const scope=JSON.stringify([owner,agentConfig?.id,agentConfig?.provider,agentConfig?.baseUrl,
    modelSelectionForConfig(agentConfig),voice.revision,preferences.voiceMode,preferences.realtime,preferences.fastModel,preferences.instructions,
    preferences.useModelReasoning,preferences.adaptive,rapid,
    preferences.surfaceMode ?? 'auto',preferences.surfaceProjectId]);
  const actor=preferences.fastModel?.connectionId??agentConfig?.id;
  const model=preferences.fastModel?.model??agentConfig?.model;
  // Do not offer a previous project's request after changing the control
  // boundary. The unbound automatic mode keeps the legacy recovery slot.
  const slot=JSON.stringify(['nexa.control.previous',actor,model,...(surface ? [surface] : [])]);
  const previous=useMemo(()=>{
    try{return localStorage.getItem(slot);}catch{return null;}
  },[slot]);
  const canRecall=!!previous && !activeId && !!actor && !!model;
  const recall=async()=>{
    if(!canRecall || session.current || !previous || !actor || !model)return null;
    return invoke<{request:string;views?:number;delivered:number;uncertain:boolean;remaining?:number;
      workflowId?:string;recoveryKey?:string;
      lastBatch?:{verified:number;unverified:number;withheld:number;notStarted:number}|null}|null>(
      'fast_bar_checkpoint_cmd',{workspace:previous,connectionId:actor,model});
  };
  const epoch=useMemo(()=>crypto.randomUUID(),[scope]);
  const {workflow,start:startWorkflow,workflowAction,current:currentWorkflow,clearOutcome}=
    useControlWorkflow(epoch,stream.stop,setError);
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
    // An explicit retry can race the final cleanup of a cancelled
    // allocation. Do not drop it, borrow that allocation, or create two
    // voice bindings at once. Only the current scope may start again.
    const previous=creating.current;
    if(previous?.signal.aborted){
      await previous.finished;
      signal.throwIfAborted();
      if(!mounted.current || currentEpoch.current!==epoch)throw new DOMException('Cancelled','AbortError');
    }
    if(!agentConfig || creating.current)throw new Error('Nexa Mode is not ready');
    let release!:()=>void;
    const allocation={signal,finished:new Promise<void>(done=>{release=done;})};
    creating.current=allocation;
    try{
      const id=await invoke<string>('create_fast_workspace_cmd',{connectionId:agentConfig.id,owner,epoch,
        voice:voice.choice ? {...voice.choice,fastModel:preferences.fastModel,...(rapid && {rapidReply:true}),
          instructions:preferences.instructions.trim(),
          ...(preferences.adaptive && {adaptive:true}),useModelReasoning:!!preferences.useModelReasoning} : null});
      if(!id)throw new Error('Nexa Mode could not start');
      if(signal.aborted || !mounted.current || currentEpoch.current!==epoch){
        // No action has been submitted against this private allocation.
        await deleteConversation(id).catch(()=>{});
        throw new DOMException('Cancelled','AbortError');
      }
      session.current=id;voiceBound.current=!!voice.choice;setId(id);return id;
    }finally{
      if(creating.current===allocation)creating.current=null;
      release();
    }
  },[agentConfig,owner,epoch,preferences,voice.choice,rapid]);

  const submit:PanelSubmit=async (message,instructions,launch)=>{
    if(!launch || !agentConfig || launch.signal.aborted || approval)return false;
    clearOutcome();
    setError('');
    const rebind=launch.rebind;
    if(rebind&&(!launch.workflowApproved||!canRecall||creating.current||session.current))return false;
    const id=rebind?previous:await ensure(launch.signal);
    if(!id)return false;
    launch.signal.throwIfAborted();
    if (!mounted.current || currentEpoch.current !== epoch || (launch.voiceTicket && !voice.choice)) return false;
    if(currentWorkflow.current){
      await workflowAction('cancel',currentWorkflow.current.id);
      launch.signal.throwIfAborted();
      return false;
    }
    const active=streamStore.selectStream(id,s=>s);
    if(active?.isStreaming){
      // A spoken correction owns a fresh, revocable native handoff. It
      // cannot become steering for an older command that is winding down.
      if(launch.voiceTicket||launch.workflowApproved)return false;
      await agentSteer(id,message);
      return !launch.signal.aborted;
    }
    const send=(text:string,signal:AbortSignal,ticket?:string)=>stream.send({
      conversationId:id,message:text,agentConfigId:agentConfig.id,modelSelection:modelSelectionForConfig(agentConfig),
      executionMode:'normal',powerMode:'standard',collaborationMode:'direct',orchestrationProfile:'balanced',
      userArtifacts:{
        kind:'fastComputerUse',computerUseFast:true,skipPersonalMemory:true,
        ...(ticket && {computerUseWorkflowTicket:ticket}),
        ...(!launch.voiceTicket && surface && {computerUseSurface:surface}),
        ...(launch.voiceTicket && {computerUseTicket:launch.voiceTicket}),
        ...(launch.fastModel && {computerUseModel:launch.fastModel}),
        ...(launch.useModelReasoning && {computerUseModelReasoning:true}),
        ...(launch.adaptive && {computerUseAdaptive:true}),
        ...(rapid && !ticket && {computerUseRapidReply:true}),
        ...(instructions?.trim() && {computerUseInstructions:instructions.trim()}),
      },
    },{propagateErrors:true,signal});
    if(launch.workflowApproved){
      if(!actor||!model||surface||launch.voiceTicket)return false;
      const scope={workspace:id,connectionId:actor,model,owner,epoch};
      const grant=await invoke<WorkflowReply>('fast_control_workflow_cmd',{
        command:rebind?{...scope,id:rebind.id,action:'rebind',approved:true,message:rebind.key}
          :{...scope,action:'approve',approved:true,message},
      });
      const command=(action:WorkflowCommand|'poll'|'progress')=>invoke<WorkflowReply>('fast_control_workflow_cmd',{
        command:{...scope,id:grant.id,action,approved:action==='resume'||action==='retry'},
      });
      if(!grant.ticket||!mounted.current||currentEpoch.current!==epoch||launch.signal.aborted||
          (rebind&&(grant.id!==rebind.id||creating.current||session.current))){
        await command('cancel').catch(()=>{});
        return false;
      }
      if(rebind){
        session.current=id;
        voiceBound.current=false;
        setId(id);
      }
      const controller=new AbortController();
      const onAbort=()=>{controller.abort();void workflowAction('cancel',grant.id);};
      launch.signal.addEventListener('abort',onAbort,{once:true});
      try{
        const first=grant.ticket;
        await startWorkflow({id:grant.id,workspace:id,generation:0,paused:false,controller,command,
          send:(ticket,signal)=>send(!rebind&&ticket===first?message:message.match(/[\u3400-\u9fff]/)?'继续':'continue',signal,ticket)},grant);
      }finally{
        launch.signal.removeEventListener('abort',onAbort);
      }
    }else await send(message,launch.signal);
    if(!launch.signal.aborted && currentEpoch.current===epoch && id.startsWith('fast-control-')){
      try{localStorage.setItem(slot,id);}catch{/* Recovery is optional. */}
    }
    return !launch.signal.aborted;
  };
  // The transcript persists provisional text even on a background pause or
  // cancellation. Only a completed reply belongs in the pointer caption.
  const completed=useStreamSelector(activeId??'', state=>state?.controlReply);
  const interrupted=!!stream.taskRun && ['paused','awaiting_user_input','waiting_approval','cancelling','cancelled','failed','timed_out'].includes(stream.taskRun.status);
  const answer=!stream.isStreaming && !stream.error && !interrupted && completed
    ? visibleControlReply(completed)
    : '';
  const preview=stream.isStreaming && !interrupted && stream.fastAnswerOnly && !stream.toolCalls.length && !approval
    ? firstControlSentence(stream.streamText) : undefined;
  return {preview,agentConfig,loading,activeId,canRecall,recall,ensure,submit,approval,epoch,voice,isStreaming:stream.isStreaming,
    toolCalls:stream.toolCalls,error:error||stream.error,streamText:answer,
    needsReview:!!approval||stream.taskRun?.status==='waiting_approval'||stream.toolCalls.some(call=>call.status==='approvalPending'),
    workflow,workflowAction,
    stop:()=>{if(currentWorkflow.current)void workflowAction('cancel');else if(activeId)stream.stop(activeId);}};
}
