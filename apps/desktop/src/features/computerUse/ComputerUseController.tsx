import { usePointerReply } from './FastPointerReply';
import { useFastVoice, type VoiceCommand } from './useFastVoice';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from '../../i18n';
import { useFastWorkspace } from './useFastWorkspace';
import { streamStore } from '../../lib/streamStore';
import { ComputerUsePanel } from './ComputerUsePanel';
import { readComputerPreferences, type ComputerPanelAction, type ComputerPanelData } from './panel';
import { usePanelDictation } from './usePanelDictation';
import { usePanelWindow } from './usePanelWindow';
import { recentGestures } from './GestureTrail';

interface Props {
  owner: string;
  collapsed: boolean;
  onCollapse: (value: boolean) => void;
  onClose: () => void;
  composerDictating: boolean;
  onDictationChange: (active: boolean) => void;
}

// An interim transcript may only cancel. Require an explicit wake name so
// the beginning of "stop when..." is still editable. Ordinary dictation,
// typed text and page contents never pass through this command.
function handsFreeStop(text: string, interim: boolean) {
  if (text.length > 64) return false;
  const phrase = text.normalize('NFKC').trim().toLowerCase().replace(/[.?!。…]+$/u, '').trim();
  const addressed = /^nexa[\s,.!:、。]*(.+)$/u.exec(phrase)?.[1];
  return (!interim || !!addressed) &&
    /^(stop|stopp|停止|停下|ストップ|멈춰|정지|стоп|detente|para|pare|arrête)$/u.test(addressed ?? phrase);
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
  const agent = workspace.agentConfig;
  const epoch=workspace.epoch;
  // A tool round can contain an abandoned plan or a failed attempt. Keep it
  // private until the text turn has a final answer. Approval has its own UI.
  const finalAnswer = workspace.isStreaming || workspace.error || needsReview ? '' : workspace.streamText;
  const completedInput = !!finalAnswer && workspace.toolCalls.some(call =>
    call.toolName === 'computer_use' && call.status === 'done' && !call.isError && !call.capabilities?.readOnly);
  const pointer=usePointerReply(owner,epoch,collapsed,finalAnswer,completedInput);
  // A failed native panel cannot issue a real microphone gesture. Offer
  // the ordinary dictation button instead, with a fresh explicit click.
  const [nativeUnavailable,setNativeUnavailable]=useState(false);
  const realtime=nativeUnavailable?undefined:workspace.voice.choice;
  const choosing=!nativeUnavailable && workspace.voice.pending;
  const stream = workspace.activeId ? streamStore.selectStream(workspace.activeId, state => state) : undefined;
  // Pending launches do not always have a run ID yet. Use the exact stream
  // instance so a late Stop can never target a replacement in this workspace.
  const runId = useMemo(() => workspace.isStreaming && stream ? crypto.randomUUID() : undefined, [workspace.isStreaming, stream]);
  const activeCommand = useRef(false);
  const busy = workspace.isStreaming && activeCommand.current;
  useLayoutEffect(() => {
    if (!workspace.isStreaming && !launch.current) activeCommand.current = false;
  }, [workspace.isStreaming]);
  const canSend = !!agent && !workspace.loading && !needsReview && (!workspace.isStreaming || busy);
  // Audio and execution are separate lifetimes. Leave the microphone open
  // while an agent works or waits for review. Keep only the newest handoff.
  const [queued,setQueued]=useState<VoiceCommand>();
  const voiceLaunch=useRef<AbortController|null>(null);
  const lastTicket=useRef('');
  const voiceEnabled = !!agent && !composerDictating && !collapsed && !!realtime;
  const voice = useFastVoice({owner,scope:epoch,choice:realtime,ensureConversation:signal=>ensureConversation(signal,true),reply:pointer.show,
    instructions:preferences.instructions,
    onInput:command=>{
      if(command && lastTicket.current===command.ticket)return;
      if(command)lastTicket.current=command.ticket;
      // An accepted run is stopped at the host on speech onset, even
      // before this event arrives. A launch still crossing IPC needs abort.
      voiceLaunch.current?.abort();
      voiceLaunch.current=null;
      pointer.clear();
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
    const controller=new AbortController();
    voiceLaunch.current=controller;
    activeCommand.current=true;
    pointer.begin();
    void submit(queued.text,preferences.instructions,{
      signal:controller.signal,voiceTicket:queued.ticket,fastModel:preferences.fastModel,
      useModelReasoning:preferences.useModelReasoning,observeForeground:preferences.observeForeground,
    }).then(accepted=>{
      if(!accepted && !controller.signal.aborted)throw new Error(t('common.retry'));
    }).catch(error=>{
      if(!alive.current || controller.signal.aborted)return;
      pointer.clear();
      setNotice(error instanceof Error?error.message:String(error));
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
    void act({kind:'stop', epoch, runId:recordingRun.current, dictationId:id}).catch(error => setNotice(String(error)));
  }
  const dictation = usePanelDictation({
    enabled: !realtime && !micBlocked,
    scope: epoch,
    autoFinish: preferences.autoSend,
    onFinal: (id, text, interrupted, playback) => {
      if (playback && rearmed.current === id && continuation.current === id && !interrupted) {
        // Overlapping device playback must never steer or cancel a task.
        // Let the existing hands-free session listen for the next utterance.
        automatic.current = null;
        const listenAgain = !!text && recordingRun.current === runId && !micBlocked;
        if (!listenAgain) disarm();
        setTranscript({id,text:'',auto:false,listenAgain});
        return;
      }
      if (!playback && !interrupted && continuation.current === id && handsFreeStop(text, false)) {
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
    if (handsFree && !dictation.playback && dictation.recording && dictation.id && handsFreeStop(dictation.partial, true)) {
      stopByVoice(dictation.id);
    }
  }, [handsFree, dictation.playback, dictation.recording, dictation.id, dictation.partial]);
  useLayoutEffect(() => {
    onDictationChange(dictation.active || handsFree || voice.active);
    return () => onDictationChange(false);
  }, [dictation.active, handsFree, voice.active, onDictationChange]);

  const path = useMemo(() => busy ? recentGestures(workspace.toolCalls) : [], [busy,workspace.toolCalls]);
  const data: ComputerPanelData = {
    epoch, workspaceId:workspace.activeId??null, runId: busy ? runId : undefined, plan:false, canSend:voice.shared || (canSend && (!voice.active || !!voice.status?.textInput)), busy, approval: needsReview && (busy || voice.active), path,
    review:workspace.approval??undefined,
    notice: notice || (!workspace.loading && !agent ? workspace.error || t('chat.noConfigError') :
      needsReview && !workspace.approval ? t('settings.toolApproval') :
      voice.active || workspace.isStreaming ? '' : workspace.error??''),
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
    pending.controller.abort();
    setResponse({id:pending.id, accepted:false});
  }

  async function act(action: ComputerPanelAction) {
    if (!alive.current) return;
    if (action.kind === 'inline' || action.kind === 'rendererLost') {
      if(action.kind==='inline' && isTauri())setNativeUnavailable(true);
      disarm();
      voice.stop();
      dictation.cancel();
      setTranscript(undefined);
      return;
    }
    if (action.kind === 'nativeClose') {
      disarm();
      voice.stop();
      dictation.cancel();
      cancelLaunch(launch.current?.id);
      if (busy) onCollapse(true);
      else onClose();
      return;
    }
    if (!('epoch' in action)) return;
    if (action.kind==='liveText') {
      let accepted=false;
      if(action.epoch===epoch && !collapsed && (canSend || voice.shared) && voice.running()) {
        try { pointer.clear();setNotice('');accepted=await voice.sendText(action.captureId,action.text); }
        catch(error) { if(alive.current)setNotice(String(error)); }
      }
      if(alive.current)setResponse({id:action.id,accepted});
      return;
    }
    if (action.kind === 'submit') {
      const ticket = automatic.current;
      const dictated = action.recordingId !== undefined;
      const staleSpeech = dictated && (micBlocked || !ticket || ticket.epoch !== epoch || ticket.runId !== runId ||
        ticket.id !== action.recordingId || ticket.text !== action.text);
      if (!canSend || collapsed || launch.current || action.epoch !== epoch || voice.running() || dictation.active || staleSpeech ||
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
      launch.current = {id:action.id, controller};
      activeCommand.current = true;
      pointer.begin();
      setNotice(''); setTranscript(undefined);
      try {
        const accepted = await submit(action.text, busy ? '' : preferences.instructions,
          {signal:controller.signal, useModelReasoning:preferences.useModelReasoning,
            fastModel:preferences.fastModel, observeForeground:preferences.observeForeground});
        if (!accepted) throw new Error(t('common.retry'));
        if (alive.current && !controller.signal.aborted) {
          acceptedLaunch.current = {id:action.id, controller};
          const listenAgain = !!dictated && continuation.current === action.recordingId;
          if (listenAgain) continuation.current = action.id;
          setResponse({id:action.id, accepted:true, listenAgain});
        }
      } catch (error) {
        if (alive.current && !controller.signal.aborted) {
          pointer.clear();
          if (!busy) activeCommand.current = false;
          disarm();
          setResponse({ id: action.id, accepted:false });
          setNotice(error instanceof Error ? error.message : String(error));
        }
      } finally {
        if (launch.current?.id === action.id) launch.current = null;
      }
      return;
    }
    if (action.epoch !== epoch) return;
    switch (action.kind) {
      case 'collapse': disarm(); voice.stop(); dictation.cancel(); onCollapse(true); break;
      case 'expand': onCollapse(false); break;
      case 'close': if (!busy && !launch.current) { voice.stop(); dictation.cancel(); onClose(); } break;
      case 'clear':
        pointer.clear();
        setNotice('');
        if (isTauri()) await invoke('dismiss_computer_use_guides_cmd', {owner, conversationId:workspace.activeId}).catch(() => {});
        break;
      case 'startDictation':
        if (realtime) {
          if (!action.after && !action.continuous && !micBlocked && !dictation.active && !launch.current && !voice.running()) {
            disarm(); pointer.clear();setTranscript(undefined);
            await voice.start(action.id);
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
        pointer.clear();
        disarm();
        if (action.dictationId) { voice.stop(action.dictationId); dictation.cancel(action.dictationId); }
        const pending = !!action.launchId && launch.current?.id === action.launchId;
        cancelLaunch(action.launchId);
        // The desktop Stop button uses its own run-scoped command. This one
        // must only address the command represented by the clicked view.
        const actual = workspace.activeId ? streamStore.selectStream(workspace.activeId, state => state) : undefined;
        const stopRun = busy && actual === stream && (pending || (action.runId && action.runId === runId));
        if (stopRun) workspace.stop();
        break;
      }
    }
  }

  useLayoutEffect(() => {
    alive.current = true;
    return () => { alive.current = false; launch.current?.controller.abort(); voiceLaunch.current?.abort(); };
  }, []);
  useLayoutEffect(() => {
    setTranscript(undefined); setNotice('');
  }, [epoch]);
  const inline = usePanelWindow(owner, collapsed, data, act, setNotice);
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
