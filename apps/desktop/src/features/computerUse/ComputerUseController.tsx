import { measureCommand, uncertainInput, type CommandTiming } from './fastTiming';
import { canPreviewLocalAnswer } from './fastReply';
import { isPanelNoise, isPanelStop } from './controlSpeech';
import { usePointerReply } from './FastPointerReply';
import { overlayEdit } from './replyAppearance';
import { useFastVoice, type VoiceCommand } from './useFastVoice';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from '../../i18n';
import { useFastWorkspace } from './useFastWorkspace';
import { streamStore } from '../../lib/streamStore';
import { ComputerUsePanel } from './ComputerUsePanel';
import { readComputerPreferences, type AnnotationCommand, type ComputerPanelAction, type ComputerPanelData } from './panel';
import { usePanelDictation } from './usePanelDictation';
import { usePanelWindow } from './usePanelWindow';
import { panelErrorKey } from './panel';
import { desktopDrawing, displayOverview, operationSource } from './operationSource';
import { recentGestures } from './GestureTrail';

interface Props {
  owner: string;
  collapsed: boolean;
  onCollapse: (value: boolean) => void;
  onClose: () => void;
  composerDictating: boolean;
  onDictationChange: (active: boolean) => void;
}

/** Only the control bar can arm the mic or submit a Fast command.
 * The native renderer gets a meter and action state, never a chat stream. */
export function ComputerUseController({owner, collapsed, onCollapse, onClose, composerDictating, onDictationChange}: Props) {
  const [preferences,setPreferences] = useState(readComputerPreferences);
  const workspace=useFastWorkspace(owner,preferences);
  const {submit,ensure:ensureConversation,needsReview}=workspace;
  const { t } = useTranslation();
  const [response, setResponse] = useState<ComputerPanelData['response']>();
  const [transcript, setTranscript] = useState<ComputerPanelData['transcript']>();
  const [notice, setNotice] = useState('');
  const [recovered,setRecovered]=useState<ComputerPanelData['recovered']>();
  const recovery=useRef(0);
  useLayoutEffect(()=>{
    const refresh=()=>setPreferences(readComputerPreferences());
    window.addEventListener('nexa:fast-preferences',refresh);
    return ()=>window.removeEventListener('nexa:fast-preferences',refresh);
  },[]);
  const launch = useRef<{id: string; controller: AbortController} | null>(null);
  const acceptedLaunch = useRef<typeof launch.current>(null);
  const automatic = useRef<{id: string; text: string; epoch: string; runId?:string} | null>(null);
  const recordingRun = useRef<string | undefined>(undefined);
  const alive = useRef(false);
  const measuring=useRef<CommandTiming|undefined>(undefined);
  const present=useRef(false);
  const [starting,setStarting]=useState(false);
  const [localReply,setLocalReply]=useState<{key:CommandTiming;scope:string;text:string}>();
  const retire=()=>{
    present.current=false;
    setLocalReply(undefined);
    measuring.current?.end('interrupted');
    setStarting(false);
  };
  const agent = workspace.agentConfig;
  const epoch=workspace.epoch;
  const [nativeUnavailable,setNativeUnavailable]=useState(false);
  const windows = isTauri() && !nativeUnavailable && navigator.platform.startsWith('Win');
  const workflowAvailable = windows && (preferences.surfaceMode ?? 'auto')==='auto' && !preferences.surfaceProjectId;
  const [canvas,setCanvas]=useState<{workspace:string; state:NonNullable<ComputerPanelData['annotations']>}>();
  const canvasRevision=useRef(0);
  useLayoutEffect(()=>{canvasRevision.current++;setCanvas(undefined);},[epoch,workspace.activeId]);
  // A tool round can contain an abandoned plan or a failed attempt. Keep it
  // private until the text turn has a final answer. Approval has its own UI.
  const workflow = workspace.workflow;
  const following = workflow && ['queued','ready','running'].includes(workflow.state);
  const holding = following || workflow?.state === 'paused';
  const uncertain=workspace.toolCalls.some(call=>uncertainInput(call.artifacts,call.isError));
  const finalAnswer = !present.current || starting || workspace.isStreaming || workspace.error || needsReview ||
    (workflow && workflow.state !== 'done') ? '' : workspace.streamText;
  const completedInput = !!finalAnswer && workspace.toolCalls.some(call =>
    call.toolName === 'computer_use' && call.status === 'done' && !call.isError && !call.capabilities?.readOnly);
  const exact=localReply && localReply.key===measuring.current && localReply.scope===epoch &&
    present.current && !needsReview && (starting || (!workspace.error && !workspace.toolCalls.length && workspace.isStreaming))
    ? localReply.text : undefined;
  const pointer=usePointerReply(owner,epoch,collapsed,finalAnswer,completedInput || uncertain,measuring.current,
    !workflow && !uncertain ? exact || (!starting && !workspace.error && present.current && !needsReview ? workspace.preview : undefined) : undefined);
  function beginReply(text:string,signal:AbortSignal,steering=false){
    pointer.begin();
    setLocalReply(undefined);
    const key=measuring.current;
    if (!key || !isTauri() || steering || preferences.instructions.trim() ||
        preferences.useModelReasoning || preferences.adaptive || !canPreviewLocalAnswer(text))return;
    // Only a settled input has a measurement key. This does not create
    // a run, grant tool authority, or acknowledge the pending submission.
    void invoke<string|null>('fast_local_answer_cmd',{owner,text}).then(value=>{
      if(value && !signal.aborted && alive.current && present.current && key===measuring.current && !key.finished){
        setLocalReply({key,scope:epoch,text:value});
      }
    }).catch(()=>{});
  }
  // A failed native panel cannot issue a real microphone gesture. Offer
  // the ordinary dictation button instead, with a fresh explicit click.
  const realtime=nativeUnavailable?undefined:workspace.voice.choice;
  const choosing=!nativeUnavailable && workspace.voice.pending;
  const stream = workspace.activeId ? streamStore.selectStream(workspace.activeId, state => state) : undefined;
  // Pending launches do not always have a run ID yet. Use the exact stream
  // instance so a late Stop can never target a replacement in this workspace.
  const streamId = useMemo(() => workspace.isStreaming && stream ? crypto.randomUUID() : undefined, [workspace.isStreaming, stream]);
  // A verified task owns all its constituent streams, including the gap
  // between a terminal packet and the next single-use continuation.
  const runId = following ? workflow.id : streamId;
  const activeCommand = useRef(false);
  const busy = !!following || (workspace.isStreaming && activeCommand.current);
  useLayoutEffect(() => {
    if (!workspace.isStreaming && !launch.current && !holding) activeCommand.current = false;
  }, [workspace.isStreaming,holding]);
  const canSend = !!agent && !workspace.loading && !needsReview && (!workspace.isStreaming || busy);
  // Audio and execution are separate lifetimes. Leave the microphone open
  // while an agent works or waits for review. Keep only the newest handoff.
  const [queued,setQueued]=useState<VoiceCommand>();
  const [guideVisible,setGuideVisible]=useState(false);
  const lastGuide=useRef('');
  const refreshCanvas=useCallback(async (action:AnnotationCommand,displayIndex:number)=>{
    const workspaceId=workspace.activeId;
    if(!windows || !workspaceId)return;
    const ticket=++canvasRevision.current;
    const state=await invoke<NonNullable<ComputerPanelData['annotations']>>('annotation_panel_cmd',{
      owner,epoch,workspace:workspaceId,displayIndex,action,
    });
    if(alive.current && ticket===canvasRevision.current) setCanvas({workspace:workspaceId,state});
  },[owner,epoch,windows,workspace.activeId]);
  const guide=workspace.toolCalls.slice().reverse().find(
    call=>call.status==='done' && !call.isError && recentGestures([call])[0]==='highlight');
  useLayoutEffect(()=>{
    if(!guide || lastGuide.current===guide.callId || !present.current)return;
    lastGuide.current=guide.callId;
    setGuideVisible(true);
    if(desktopDrawing(guide)==='annotate')void refreshCanvas('list',0).catch(()=>{});
  },[guide,refreshCanvas]);
  useLayoutEffect(()=>{
    if(!canvas?.state?.displays.length)return;
    // A pin expires even if the panel stays open and no more calls arrive.
    const expiry=window.setTimeout(()=>void refreshCanvas('list',0).catch(()=>{}),600_000);
    return ()=>window.clearTimeout(expiry);
  },[canvas,refreshCanvas]);
  useLayoutEffect(()=>{
    if(!guideVisible)return;
    const timer=window.setTimeout(()=>setGuideVisible(false),9000);
    return ()=>window.clearTimeout(timer);
  },[guideVisible,guide?.callId]);
  const dismissGuides=useCallback((drawings=false)=>{
    setGuideVisible(false);
    if(drawings){canvasRevision.current++;setCanvas(undefined);}
    if(isTauri())void invoke('dismiss_computer_use_guides_cmd',{owner,epoch,conversationId:workspace.activeId,drawings})
      .catch(()=>{if(drawings && alive.current)setNotice(t('settings.fastDrawingFailed'));});
  },[owner,epoch,workspace.activeId,t]);
  useLayoutEffect(()=>()=>{
    if(isTauri())void invoke('dismiss_computer_use_guides_cmd',{owner,conversationId:workspace.activeId}).catch(()=>{});
  },[owner,epoch,workspace.activeId]);
  function customize(words:string){
    if(collapsed || needsReview || workspace.isStreaming || launch.current)return false;
    const edit=overlayEdit(words);
    if(!edit)return false;
    if(edit.type==='clear' && edit.drawings)dismissGuides(true);
    pointer.customize(edit);
    setNotice('');
    return true;
  }
  const voiceLaunch=useRef<AbortController|null>(null);
  const voiceEnabled = !!agent && !composerDictating && !collapsed && !!realtime;
  const voice = useFastVoice({owner,scope:epoch,choice:realtime,ensureConversation:signal=>ensureConversation(signal,true),reply:pointer.show,
    instructions:preferences.instructions,
    onRefined:()=>{
      // The native agent already consumed this correction. Keep the
      // existing run and its Stop target. No new IPC launch or ticket.
      if(!busy || !alive.current)return;
      present.current=true;
      pointer.begin();
      setNotice('');
    },
    onInput:command=>{
      // A replacement ticket, explicit interrupt or session shutdown is
      // authoritative. Recognition and preview events never reach here.
      retire();
      if(command)measuring.current=measureCommand(command.timing?'voice':'keyboard',command.timing);
      voiceLaunch.current?.abort();
      voiceLaunch.current=null;
      pointer.hide();
      setQueued(command);
      setNotice('');
    },
    enabled:voiceEnabled,onError:setNotice});
  const micBlocked = choosing || (realtime ? !voiceEnabled || (!voice.active && (!canSend || busy))
    : composerDictating || !canSend || collapsed);
  useLayoutEffect(()=>{
    if(!queued || !voice.shared || !voiceEnabled || !voice.running() || !canSend ||
        workspace.isStreaming || launch.current || voiceLaunch.current)return;
    setQueued(undefined);
    if(customize(queued.text)){
      voice.dismissOffer(queued.ticket);
      measuring.current?.end('completed');
      return;
    }
    if(guideVisible)dismissGuides();
    const controller=new AbortController();
    voiceLaunch.current=controller;
    measuring.current?.mark('queue');
    present.current=true;setStarting(true);
    activeCommand.current=true;
    beginReply(queued.text,controller.signal);
    void submit(queued.text,preferences.instructions,{
      signal:controller.signal,voiceTicket:queued.ticket,fastModel:preferences.fastModel,
      useModelReasoning:preferences.useModelReasoning,adaptive:preferences.adaptive,
    }).then(accepted=>{
      if(!controller.signal.aborted){
        measuring.current?.mark('launch');setStarting(false);
        if(!accepted)throw new Error(t('common.retry'));
      }
    }).catch(error=>{
      if(!alive.current || controller.signal.aborted)return;
      pointer.clear();
      setStarting(false);measuring.current?.end('failed');
      setNotice(t(panelErrorKey(error)));
    }).finally(()=>{
      if(voiceLaunch.current===controller)voiceLaunch.current=null;
    });
  },[queued,voice.shared,voiceEnabled,canSend,workspace.isStreaming,preferences,submit,pointer,t,voice]);
  // One user gesture can arm more than one sentence only after an explicit
  // opt-in. Each next recording requires the receipt from its own last turn.
  const [handsFree,setHandsFree] = useState(false);
  const continuation = useRef<string | null>(null);
  const rearmed = useRef<string | null>(null);
  const disarm = useCallback(() => {
    automatic.current = null;
    continuation.current = null;
    rearmed.current = null;
    setHandsFree(false);
  }, []);
  useLayoutEffect(() => { disarm(); }, [epoch, micBlocked, disarm]);
  function stopByVoice(id:string) {
    if (continuation.current !== id || micBlocked || !alive.current) return;
    setTranscript({id,text:'',auto:false});
    // A recording cannot stop a replacement task, even in this workspace.
    void act({kind:'stop', epoch, runId:recordingRun.current, dictationId:id}).catch(error => setNotice(t(panelErrorKey(error))));
  }
  const dictation = usePanelDictation({
    enabled: !realtime && !micBlocked,
    scope: epoch,
    autoFinish: preferences.autoSend,
    continuous: handsFree,
    onAddressedStop: stopByVoice,
    onFinal: (id, text, interrupted, playback) => {
      const noise = !interrupted && isPanelNoise(text);
      const listeningDuringTask = recordingRun.current !== undefined || rearmed.current === id;
      if (noise || (playback && listeningDuringTask && continuation.current === id && !interrupted)) {
        // A noise caption or overlapping playback is neither a correction
        // nor a stop. Only an armed session can listen for another phrase.
        automatic.current = null;
        const listenAgain = continuation.current === id && !micBlocked &&
          (recordingRun.current === runId || (!runId && !workspace.isStreaming && !holding && !launch.current));
        if (!listenAgain) disarm();
        setTranscript({id,text:'',auto:false,listenAgain});
        return;
      }
      if (!playback && !interrupted && continuation.current === id && isPanelStop(text)) {
        stopByVoice(id);
        return;
      }
      const sameRun = recordingRun.current === runId;
      if (playback || interrupted || !text.trim() || !sameRun) disarm();
      const auto = !!text.trim() && preferences.autoSend && !interrupted && !playback && !micBlocked && sameRun;
      automatic.current = auto ? {id,text,epoch,runId} : null;
      setTranscript({id,text,auto});
    },
    onError: error => { if (error) disarm(); setNotice(error); },
  });
  useLayoutEffect(() => {
    onDictationChange(dictation.active || handsFree || voice.active);
    return () => onDictationChange(false);
  }, [dictation.active, handsFree, voice.active, onDictationChange]);

  const path = useMemo(() => busy ? recentGestures(workspace.toolCalls) : [], [busy,workspace.toolCalls]);
  const last=workspace.toolCalls[workspace.toolCalls.length-1];
  const takenOver = present.current && !queued && !starting && workspace.toolCalls.some(
    call => ['desktop_pace_interrupted','control_review_declined'].includes(
      (call.artifacts as {code?: string} | undefined)?.code ?? ''),
  );
  const afterClickStop = present.current && !queued && !starting && workspace.toolCalls.some(
    call => (call.artifacts as {data?: {afterClickReview?:string}} | undefined)?.data?.afterClickReview === 'taken_over',
  );
  const interrupted=takenOver || afterClickStop || workflow?.state==='cancelled';
  const failed=present.current && !queued && !starting && !workspace.isStreaming &&
    (!!workspace.error || workflow?.state==='expired' || workflow?.state==='blocked');
  const hostRun = workspace.activeId ? streamStore.getRunId(workspace.activeId) : undefined;
  useLayoutEffect(()=>{
    const timing=measuring.current;
    if(!timing || timing.finished || !present.current)return;
    if(!starting && !queued && (!workflow || hostRun)){
      timing.count(workspace.toolCalls.length,workspace.toolCalls.filter(call=>call.isError).length,hostRun);
      if(last)timing.mark('firstTool');
      for(const call of workspace.toolCalls){
        timing.pointer(call);
        if(call.status==='done')timing.receipt(call);
      }
    }
    if(!holding && !workspace.isStreaming && !starting && !queued && !needsReview){
      timing.end(uncertain?'uncertain':interrupted?'interrupted':failed?'failed':'completed');
    }
  },[workspace.isStreaming,workspace.toolCalls,queued,starting,failed,uncertain,interrupted,needsReview,finalAnswer,last,holding,workflow,hostRun]);
  const progress:ComputerPanelData['progress']=queued ? (workspace.isStreaming?'draining':'accepted')
    : voice.inputStage ?? (starting?'accepted':busy && present.current ?
      last?.status==='done'||last?.isError?'checking':last?.capabilities?.readOnly?'viewing':last?'operating':'accepted'
      :undefined);
  const data: ComputerPanelData = {
    workflowAvailable, workflow:workspace.workflow, annotationAvailable: windows,
    annotations:canvas?.workspace===workspace.activeId ? canvas?.state : undefined,
    progress,canRecall:workspace.canRecall,recovered,
    guideVisible,answered:!!finalAnswer&&!uncertain&&!interrupted&&!failed&&!queued,
    controlRunId:busy && workspace.isStreaming ? hostRun : undefined,
    epoch, workspaceId:workspace.activeId??null, runId: busy ? runId : undefined, plan:false, canSend:voice.shared || (canSend && (!voice.active || !!voice.status?.textInput)), busy, approval: needsReview && (busy || voice.active), path,
    displays: busy && present.current && !starting && !queued ? displayOverview(last) : undefined,
    operationSource: busy && present.current && !starting && !queued ? operationSource(last) : undefined,
    review:workspace.approval??undefined,
    notice: notice || (!workspace.loading && !agent ? t('chat.noConfigError') :
      needsReview && !workspace.approval ? t('settings.toolApproval') :
      afterClickStop ? t(uncertain ? 'settings.fastCheckPrevious' : 'settings.controlStoppedAfter') :
      takenOver ? t(uncertain ? 'settings.fastCheckPrevious' : 'settings.fastTakenOver') :
      uncertain && present.current && !busy && !starting && !queued ? t('settings.fastCheckPrevious') :
      failed && workspace.error ? t(panelErrorKey(workspace.error)) : ''),
    response, micBlocked, pet:preferences.pet, continuous: !realtime && !!preferences.continuous, handsFree, realtime:voice.status,
    transcript, dictation: voice.meter ?? (dictation.id ? {id:dictation.id, recording:dictation.recording,
      processing:dictation.processing, levels:dictation.levels} : undefined),
  };

  function cancelLaunch(id?: string) {
    if (id && acceptedLaunch.current?.id === id) {
      acceptedLaunch.current.controller.abort();
      acceptedLaunch.current = null;
    }
    const pending = launch.current;
    if (!pending || id !== pending.id) return;
    launch.current = null;
    retire();pending.controller.abort();
    setResponse({id:pending.id, accepted:false});
  }

  async function act(action: ComputerPanelAction) {
    if (!alive.current) return;
    if (action.kind === 'inline' || action.kind === 'rendererLost') {
      if(action.kind==='inline' && isTauri())setNativeUnavailable(true);
      disarm();
      voice.stop();
      dictation.cancel();
      if (workspace.workflow) void workspace.workflowAction('cancel',workspace.workflow.id);
      setTranscript(undefined);
      return;
    }
    if (action.kind === 'nativeClose') {
      if (workspace.workflow) void workspace.workflowAction('cancel',workspace.workflow.id);
      disarm();
      voice.stop();
      dictation.cancel();
      cancelLaunch(launch.current?.id);
      if (busy) onCollapse(true);
      else onClose();
      return;
    }
    if (!('epoch' in action)) return;
    if(action.kind==='workflow'){
      if(action.epoch!==epoch || !action.id || workspace.workflow?.id!==action.id) return;
      await workspace.workflowAction(action.action,action.id);
      return;
    }
    if(action.kind==='annotation'){
      if(action.epoch!==epoch || !windows || !workspace.activeId || workspace.activeId!==action.workspace) return;
      await refreshCanvas(action.action,action.displayIndex);
      return;
    }
    if(action.kind==='clear' && action.recoveryId){
      if(action.epoch===epoch && action.recoveryId===recovered?.id){
        setRecovered(undefined);
      }
      return;
    }
    if(action.kind==='recall'){
      if(action.epoch!==epoch||busy||collapsed||!canSend||voice.active||dictation.active||launch.current)return;
      const version=++recovery.current;
      const prior=await workspace.recall().catch(()=>null);
      if(!alive.current || recovery.current!==version || activeCommand.current || voice.running())return;
      if(!prior){setNotice(t('common.retry'));return;}
      // The history button only fills an editable draft. Keep the previous
      // request quoted, without a tool call, ticket or execution grant.
      const note=[
        ...(prior.views===undefined?[]:[t('settings.fastCheckpointSummary',{views:String(prior.views),actions:String(prior.delivered)})]),
        ...(prior.remaining ? [t('settings.fastCheckpointRemaining',{count:String(prior.remaining)})] : []),
        ...(prior.lastBatch ? [t('settings.fastCheckpointBatch',{
          verified:String(prior.lastBatch.verified),unverified:String(prior.lastBatch.unverified),
          skipped:String(prior.lastBatch.withheld+prior.lastBatch.notStarted),
        })] : []),
        ...(prior.uncertain ? [t('settings.fastCheckPrevious')] : []),
        JSON.stringify(prior.request),
      ].join('\n');
      setRecovered({id:crypto.randomUUID(),text:note,workflowId:prior.workflowId,recoveryKey:prior.recoveryKey});return;
    }
    if (action.kind==='liveText') {
      let accepted=false;
      if(action.epoch===epoch && !collapsed && (canSend || voice.shared) && voice.running()) {
        try { pointer.hide();setNotice('');accepted=await voice.sendText(action.captureId,action.text); }
        catch(error) { if(alive.current)setNotice(t(panelErrorKey(error))); }
      }
      if(alive.current)setResponse({id:action.id,accepted});
      return;
    }
    if (action.kind === 'submit') {
      const ticket = automatic.current;
      const dictated = action.recordingId !== undefined;
      const staleSpeech = dictated && (micBlocked || !ticket || ticket.epoch !== epoch || ticket.runId !== runId ||
        ticket.id !== action.recordingId || ticket.text !== action.text);
      const rebind=action.workflowApproved && action.recoveryKey && recovered?.workflowId &&
        recovered.text===action.text && recovered.recoveryKey===action.recoveryKey && workspace.canRecall
        ? {id:recovered.workflowId,key:action.recoveryKey} : undefined;
      if ((action.workflowApproved && (busy || dictated || !workflowAvailable)) ||
          (action.recoveryKey!==undefined&&!rebind) ||
          !canSend || collapsed || launch.current || action.epoch !== epoch || voice.running() || dictation.active || staleSpeech ||
          "voiceId" in action || "screenshotId" in action || !action.text.trim()) {
        setResponse({ id: action.id, accepted: false });
        if (action.recordingId && (continuation.current === action.recordingId || ticket?.id === action.recordingId)) disarm();
        setNotice(t('common.retry'));
        return;
      }
      const controller = new AbortController();
      // Consume the transcript before the first await. A delayed or repeated
      // auto-send must never become a normal typed request.
      automatic.current = null;
      if (!dictated) disarm();
      if(customize(action.text)){
        const listenAgain = !!dictated && continuation.current === action.recordingId;
        if(listenAgain)continuation.current=action.id;
        setResponse({id:action.id,accepted:true,listenAgain});
        return;
      }
      if(guideVisible)dismissGuides();
      launch.current = {id:action.id, controller};
      if(!busy) {
        measuring.current=measureCommand(dictated?'dictation':'keyboard');
        measuring.current.mark('queue');present.current=true;setStarting(true);
      }
      activeCommand.current = true;
      beginReply(action.text,controller.signal,busy);
      setNotice(''); setTranscript(undefined);
      try {
        const accepted = await submit(action.text, busy ? '' : preferences.instructions,
          {signal:controller.signal,useModelReasoning:preferences.useModelReasoning,adaptive:preferences.adaptive,
            ...(action.workflowApproved === true && {workflowApproved:true,rebind}),fastModel:preferences.fastModel});
        if (!accepted) throw new Error(t('common.retry'));
        if(!busy && !controller.signal.aborted)measuring.current?.mark('launch');
        if (alive.current && !controller.signal.aborted) {
          setRecovered(undefined);
          acceptedLaunch.current = {id:action.id, controller};
          const listenAgain = !!dictated && continuation.current === action.recordingId;
          if (listenAgain) continuation.current = action.id;
          setResponse({id:action.id, accepted:true, listenAgain});
        }
      } catch (error) {
        if (alive.current && !controller.signal.aborted) {
          pointer.clear();
          if (!busy) {activeCommand.current = false; measuring.current?.end('failed');}
          disarm();
          setResponse({ id: action.id, accepted:false });
          setNotice(t(panelErrorKey(error)));
        }
      } finally {
        if (launch.current?.id === action.id) {launch.current = null;setStarting(false);}
      }
      return;
    }
    if (action.epoch !== epoch) return;
    switch (action.kind) {
      case 'collapse': dismissGuides();disarm(); voice.stop(); dictation.cancel(); onCollapse(true); break;
      case 'expand': onCollapse(false); break;
      case 'close': if (!busy && !launch.current) { dismissGuides();voice.stop(); dictation.cancel(); onClose(); } break;
      case 'clear':
        pointer.clear();
        setNotice('');
        dismissGuides(true);
        break;
      case 'startDictation':
        if (realtime) {
          if (!action.after && !action.continuous && !micBlocked && !dictation.active && !launch.current && !voice.running()) {
            disarm(); pointer.clear();setTranscript(undefined);
            await voice.start(action.id,action.liveView===true);
          } else setTranscript({id:action.id,text:'',auto:false});
          break;
        }
        if (action.after && action.after !== continuation.current) {
          setTranscript({id:action.id, text:'', auto:false});
          return;
        }
        if (!micBlocked && !dictation.active && !launch.current) {
          pointer.clear();
          automatic.current = null;
          const repeat = !!action.continuous && !!data.continuous;
          recordingRun.current = runId;
          continuation.current = repeat ? action.id : null;
          rearmed.current = repeat && action.after ? action.id : null;
          setHandsFree(repeat);
          setTranscript(undefined);
          await dictation.record(action.id, false);
        } else {
          if (action.after) disarm();
          setTranscript({id:action.id, text:'', auto:false});
        }
        break;
      case 'finishDictation':
        if (voice.stop(action.id)) break;
        if (action.id === dictation.id) { disarm(); await dictation.record(action.id, true); }
        break;
      case 'cancelDictation':
        if (voice.stop(action.id)) break;
        if (dictation.cancel(action.id) || action.id === continuation.current || action.id === automatic.current?.id) disarm();
        break;
      case 'stop': {
        dismissGuides();
        pointer.clear();
        disarm();
        if (action.dictationId) { voice.stop(action.dictationId); dictation.cancel(action.dictationId); }
        const pending = !!action.launchId && launch.current?.id === action.launchId;
        cancelLaunch(action.launchId);
        // The desktop Stop button uses its own run-scoped command. This one
        // must only address the command represented by the clicked view.
        const actual = workspace.activeId ? streamStore.selectStream(workspace.activeId, state => state) : undefined;
        const stopRun = following ? action.runId === workflow.id || pending :
          busy && actual === stream && (pending || (action.runId && action.runId === runId));
        if (stopRun) {retire();workspace.stop();}
        break;
      }
    }
  }

  useLayoutEffect(() => {
    alive.current = true;
    return () => { alive.current = false; launch.current?.controller.abort(); voiceLaunch.current?.abort(); };
  }, []);
  useLayoutEffect(() => {
    launch.current?.controller.abort();
    launch.current = null;
    acceptedLaunch.current = null;
    voiceLaunch.current?.abort();
    voiceLaunch.current = null;
    setQueued(undefined);
    ++recovery.current;setRecovered(undefined);retire();setTranscript(undefined); setNotice('');
  }, [epoch]);
  const inline = usePanelWindow(owner, collapsed, data, act, error=>setNotice(t(panelErrorKey(error))));
  // The composer animates with a CSS transform. Mount the fallback at the
  // document root so the bar stays at the top of the actual viewport.
  return <>
    {!collapsed && pointer.element}
    {inline && createPortal(
      <ComputerUsePanel view={{owner, revision:0, collapsed, data}} dispatch={act} inline/>,
      document.body,
    )}
  </>;
}
