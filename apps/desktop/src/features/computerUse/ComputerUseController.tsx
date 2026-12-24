import { invoke, isTauri } from '@tauri-apps/api/core';
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useNavigate } from 'react-router';
import { useTranslation } from '../../i18n';
import type { UseChatSessionReturn } from '../../lib/useChatSession';
import { useStreamTranscript } from '../../lib/useAgentStream';
import { streamStore } from '../../lib/streamStore';
import { useComputerVoice } from '../live/ChatDuplexControl';
import type { LiveEntry } from '../live/liveTransport';
import { ComputerUsePanel } from './ComputerUsePanel';
import { PanelCapture } from './PanelCapture';
import { readComputerPreferences, type ComputerPanelAction, type ComputerPanelData, type PanelScreenshot, type PanelSubmit } from './panel';
import { usePanelDictation } from './usePanelDictation';
import { usePanelWindow } from './usePanelWindow';
import { recentGestures } from './GestureTrail';

interface Props {
  owner: string;
  route: string;
  promoted: boolean;
  collapsed: boolean;
  onCollapse: (value: boolean) => void;
  onClose: () => void;
  onBrowser: () => void;
  chat: UseChatSessionReturn;
  fast: boolean;
  plan: boolean;
  planUnavailable: boolean;
  submit: PanelSubmit;
  needsReview: boolean;
  composerDictating: boolean;
  onDictationChange: (active: boolean) => void;
}

function latestAnswer(chat: UseChatSessionReturn) {
  for (let i = chat.messages.length - 1; i >= 0; i--) {
    const message = chat.messages[i];
    if (message.role === 'assistant' && message.content.trim() && !message.toolCalls?.length) return message;
  }
}

function lastUtterance(entries: LiveEntry[]) {
  for (let i = entries.length - 1; i >= 0; i--) {
    if (entries[i].role === 'user' || entries[i].role === 'assistant') return entries[i];
  }
}

function excerpt(text: string) {
  return text.length > 3500 ? `…${text.slice(-3500)}` : text;
}

// An interim transcript may only cancel. Require an explicit wake name so
// the beginning of "stop when..." is still editable. Ordinary dictation,
// typed text and page contents never pass through this command.
function handsFreeStop(text: string, interim: boolean) {
  if (text.length > 64) return false;
  const phrase = text.normalize('NFKC').trim().toLowerCase().replace(/[.?!。…]+$/u, '').trim();
  const addressed = /^nexa[\s,.!:、。]*(.+)$/u.exec(phrase);
  return (!interim || !!addressed) &&
    /^(stop|stopp|停止|停下|ストップ|멈춰|정지|стоп|detente|para|pare|arrête)$/u.test(addressed?.[1] ?? phrase);
}

/** The main window owns chat, Live, recording and screenshots. Only the
 * display excerpt and explicit user gestures cross the window boundary. */
export function ComputerUseController({owner, route, promoted, collapsed, onCollapse, onClose, onBrowser,
  chat, fast, plan, planUnavailable, submit, needsReview, composerDictating, onDictationChange}: Props) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const voice = useComputerVoice();
  const [response, setResponse] = useState<ComputerPanelData['response']>();
  const [transcript, setTranscript] = useState<ComputerPanelData['transcript']>();
  const [sourceFor, setSourceFor] = useState<string>();
  const [shot, setShot] = useState<PanelScreenshot>();
  const [notice, setNotice] = useState('');
  const [preferences] = useState(readComputerPreferences);
  const [dismissed, setDismissed] = useState('');
  const launch = useRef<{id: string; controller: AbortController} | null>(null);
  const acceptedLaunch = useRef<typeof launch.current>(null);
  const automatic = useRef<{id: string; text: string; epoch: string; runId?:string} | null>(null);
  const recordingRun = useRef<string | undefined>(undefined);
  const alive = useRef(false);
  const boundRoute = useRef(route);
  const ownsRoute = boundRoute.current === route || promoted;
  const saved = useMemo(() => latestAnswer(chat), [chat.messages]);
  const answerAfter = useRef<{id?: string} | null>(null);
  const {streamText} = useStreamTranscript(chat.livePreviewId);
  const latest = useRef('');
  const voiceId = voice?.active ? voice.snapshot?.id : undefined;
  const agent = chat.agentConfig;
  const epoch = useMemo(() => crypto.randomUUID(), [
    agent?.id, agent?.provider, agent?.model, agent?.baseUrl, plan, planUnavailable, voice?.active, voice?.generation,
  ]);
  const stream = chat.activeId ? streamStore.selectStream(chat.activeId, state => state) : undefined;
  // Pending launches do not always have a run ID yet. Use the exact stream
  // instance so a late Stop can never target a replacement in this chat.
  const runId = useMemo(() => chat.isStreaming && stream ? crypto.randomUUID() : undefined, [chat.isStreaming, stream]);
  const canSend = ownsRoute && !planUnavailable && (voice?.active ? voice.acceptsText :
    !sourceFor && (!shot || !chat.isStreaming) && !!agent && !chat.loadingMsgs &&
    !chat.loadingConfig && !chat.hasNewerMessages && !needsReview);
  const micBlocked = !!voice?.active || composerDictating || !canSend || collapsed;
  // One user gesture can arm more than one sentence only after an explicit
  // opt-in. Each next recording requires the receipt from its own last turn.
  const [handsFree,setHandsFree] = useState(false);
  const continuation = useRef<string | null>(null);
  const disarm = useCallback(() => {
    automatic.current = null;
    continuation.current = null;
    setHandsFree(false);
  }, []);
  useLayoutEffect(() => { disarm(); }, [epoch, micBlocked, disarm]);
  function stopByVoice(id:string) {
    if (continuation.current !== id || micBlocked || !ownsRoute || !alive.current) return;
    setTranscript({id,text:'',auto:false});
    // A recording cannot stop a replacement task, even in this same chat.
    void act({kind:'stop', epoch, runId:recordingRun.current, dictationId:id}).catch(error => setNotice(String(error)));
  }
  const dictation = usePanelDictation({
    enabled: !micBlocked,
    scope: epoch,
    autoFinish: preferences.autoSend,
    onFinal: (id, text, interrupted) => {
      if (!interrupted && continuation.current === id && handsFreeStop(text, false)) {
        stopByVoice(id);
        return;
      }
      const sameRun = recordingRun.current === runId;
      if (interrupted || !text.trim() || !sameRun) disarm();
      const auto = !!text.trim() && preferences.autoSend && !interrupted && !shot && !micBlocked && sameRun;
      automatic.current = auto ? {id,text,epoch,runId} : null;
      setTranscript({id,text,auto});
    },
    onError: error => { if (error) disarm(); setNotice(error); },
  });
  useLayoutEffect(() => {
    if (handsFree && dictation.recording && dictation.id && handsFreeStop(dictation.partial, true)) {
      stopByVoice(dictation.id);
    }
  }, [handsFree, dictation.recording, dictation.id, dictation.partial]);
  useLayoutEffect(() => {
    onDictationChange(dictation.active || handsFree);
    return () => onDictationChange(false);
  }, [dictation.active, handsFree, onDictationChange]);

  const entries = voice?.snapshot?.entries;
  // A user entry starts a new exchange. Updating an older assistant entry
  // or receiving metrics while the text acknowledgement is pending cannot
  // make that previous reply current again.
  const [retiredCaption, setRetiredCaption] = useState<string>();
  const spoken = voiceId && entries ? lastUtterance(entries) : undefined;
  const captionKey = spoken && JSON.stringify([voice?.generation,voiceId,spoken.id]);
  const caption = spoken?.role === 'assistant' && captionKey !== retiredCaption ? spoken.text : '';
  // Do not project an old answer when opening the panel while chat history
  // is loading. Only show a new response or the stream that is already active.
  if (voice?.active) {
    latest.current = '';
    answerAfter.current = null;
  } else if (chat.isStreaming && !answerAfter.current) answerAfter.current = {id: saved?.id};
  const completed = answerAfter.current && saved && saved.id !== answerAfter.current.id ? saved.content : '';
  const text = (chat.isStreaming && streamText) || completed;
  if (!voice?.active && text) latest.current = excerpt(text);
  const replyKey = voice?.active ? captionKey : latest.current;
  const reply = replyKey === dismissed ? '' : voice?.active ? excerpt(caption) : latest.current;
  const path = useMemo(() => chat.isStreaming ? recentGestures(chat.toolCalls) : [], [chat.isStreaming,chat.toolCalls]);
  const data: ComputerPanelData = {
    epoch, runId, fast, plan, model: (voiceId ? voice?.snapshot?.model : agent?.model) ?? '',
    canSend, busy: chat.isStreaming, approval: needsReview, path,
    muted: !!voice?.muted,
    voiceAvailability: composerDictating || planUnavailable ? 'blocked' : voice?.availability ?? 'blocked',
    voiceBusy: !!voice?.busy, voiceStatus: voice?.active ? voice.status : undefined,
    heard: !collapsed && !voice?.muted && spoken?.role === 'user' && !spoken.complete ? spoken.text.slice(-160) : undefined,
    runTokens: !collapsed && !voice?.active && chat.isStreaming && stream?.lastUsage?.totalTokens
      ? stream.lastUsage.totalTokens : undefined,
    voiceId, sharing: !!voice?.sharing && !!voiceId,
    frames: voice?.snapshot?.metrics.framesSubmitted ?? 0, pet:preferences.pet,
    reply: ownsRoute && !collapsed ? reply : '', replyReady: ownsRoute && !!reply,
    notice: notice || voice?.error || (planUnavailable ? t('settings.computerUsePlanUnavailable')
      : needsReview ? t('settings.computerUseReview') : chat.error ?? ''),
    response, screenshotId: voice?.active ? undefined : shot?.id, micBlocked,
    continuous: !!preferences.continuous && !shot, handsFree,
    transcript, dictation: dictation.id ? {id:dictation.id, recording:dictation.recording,
      processing:dictation.processing, partial:dictation.partial.slice(-240)} : undefined,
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
    if (!alive.current || !ownsRoute) return;
    if (action.kind === 'inline' || action.kind === 'rendererLost') {
      disarm();
      dictation.cancel();
      setTranscript(undefined);
      return;
    }
    if (action.kind === 'nativeClose') {
      disarm();
      dictation.cancel();
      cancelLaunch(launch.current?.id);
      if (voice?.active) await voice.end();
      if (chat.isStreaming) onCollapse(true);
      else onClose();
      return;
    }
    if (!('epoch' in action)) return;
    if (action.kind === 'submit') {
      // Never reroute a stale Live instruction or previous screenshot into
      // another request, even if the window is still waiting for a receipt.
      const ticket = automatic.current;
      const dictated = action.recordingId !== undefined;
      const staleSpeech = dictated && (micBlocked || !ticket || ticket.epoch !== epoch || ticket.runId !== runId ||
        ticket.id !== action.recordingId || ticket.text !== action.text);
      if (!canSend || collapsed || launch.current || action.epoch !== epoch || dictation.active || staleSpeech ||
          voiceId !== action.voiceId || data.screenshotId !== action.screenshotId || !action.text.trim()) {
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
      answerAfter.current = {id:saved?.id};
      latest.current = '';
      setDismissed(''); setNotice(''); setTranscript(undefined);
      try {
        if (voiceId && voice?.active) {
          setRetiredCaption(captionKey);
          await voice.submit(action.text);
        }
        else {
          const accepted = await submit(action.text, chat.isStreaming ? '' : preferences.instructions, shot, {signal:controller.signal});
          if (!accepted) throw new Error(t('common.retry'));
          if (alive.current && shot) setShot(previous => previous?.id === shot.id ? undefined : previous);
        }
        if (alive.current && !controller.signal.aborted) {
          acceptedLaunch.current = {id:action.id, controller};
          const listenAgain = !!dictated && continuation.current === action.recordingId;
          if (listenAgain) continuation.current = action.id;
          setResponse({id:action.id, accepted:true, listenAgain});
        }
      } catch (error) {
        if (alive.current && !controller.signal.aborted) {
          if (voiceId) setRetiredCaption(current => current === captionKey ? undefined : current);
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
      case 'collapse': disarm(); dictation.cancel(); onCollapse(true); break;
      case 'expand': onCollapse(false); break;
      case 'close': if (!chat.isStreaming && !voice?.active && !launch.current) { dictation.cancel(); onClose(); } break;
      case 'clear':
        setDismissed(replyKey ?? ''); setNotice('');
        if (isTauri()) await invoke('dismiss_computer_use_guides_cmd', {owner, conversationId:chat.activeId}).catch(() => {});
        break;
      case 'chat': disarm(); dictation.cancel(); onCollapse(true); break;
      case 'settings':
        if (action.section === 'voice' && (data.voiceAvailability !== 'setup' || shot)) break;
        if (!data.busy && !voice?.active && !dictation.active && !launch.current) {
          const url = action.section === 'voice' ? '/settings?tab=providers&duplex=setup'
            : action.section === 'dictation' ? '/settings?tab=providers&surface=speech-to-text'
            : '/settings?tab=computer_use';
          navigate(url,{state:{computerUseChatId:chat.activeId,duplexChatId:chat.activeId}});
        }
        break;
      case 'source':
        if (!voice?.active && !data.busy && !launch.current && !dictation.active && agent && !planUnavailable) {
          onCollapse(true); setSourceFor(agent.id);
        }
        break;
      case 'detach':
        if (!launch.current && shot?.id === action.screenshotId) setShot(undefined);
        break;
      case 'startVoice':
        if (voice && data.voiceAvailability === 'ready' && !data.busy && !dictation.active && !shot && !launch.current) {
          voice.start({ executionMode: plan ? 'plan' : 'normal' });
        }
        break;
      case 'endVoice': if (voice?.active && action.voiceId === voiceId) await voice.end(); break;
      case 'setMute':
        if (voice?.active && action.voiceId === voiceId && !voice.busy && voice.status !== 'voiceOff') voice.setMuted(action.muted);
        break;
      case 'startDictation':
        if (action.after && action.after !== continuation.current) {
          setTranscript({id:action.id, text:'', auto:false});
          return;
        }
        if (!micBlocked && !dictation.active && !launch.current) {
          automatic.current = null;
          const repeat = !!action.continuous && !!data.continuous;
          recordingRun.current = runId;
          continuation.current = repeat ? action.id : null;
          setHandsFree(repeat);
          setTranscript(undefined);
          await dictation.record(action.id, false);
        } else {
          if (action.after) disarm();
          setTranscript({id:action.id, text:'', auto:false});
        }
        break;
      case 'finishDictation':
        if (action.id === dictation.id) { disarm(); await dictation.record(action.id, true); }
        break;
      case 'cancelDictation':
        if (dictation.cancel(action.id) || action.id === continuation.current || action.id === automatic.current?.id) disarm();
        break;
      case 'stop': {
        disarm();
        if (action.dictationId) dictation.cancel(action.dictationId);
        const pending = !!action.launchId && launch.current?.id === action.launchId;
        cancelLaunch(action.launchId);
        // The desktop Stop button uses its own run-scoped command. This one
        // must only address the chat or call represented by the clicked view.
        const actual = chat.activeId ? streamStore.selectStream(chat.activeId, state => state) : undefined;
        const stopChat = chat.isStreaming && actual === stream && (pending || (action.runId && action.runId === runId));
        const stopCall = voice?.active && (!action.voiceId || action.voiceId === voiceId);
        await Promise.all([stopCall && voice.end(), stopChat && chat.stop()]);
        break;
      }
    }
  }

  useLayoutEffect(() => {
    alive.current = true;
    return () => { alive.current = false; launch.current?.controller.abort(); };
  }, []);
  useLayoutEffect(() => {
    if (promoted) boundRoute.current = route;
    if (boundRoute.current !== route) { alive.current = false; dictation.cancel(); onClose(); }
  }, [route, promoted, dictation.cancel, onClose]);
  useLayoutEffect(() => {
    setSourceFor(undefined); setShot(undefined); setTranscript(undefined); setNotice('');
  }, [epoch]);
  useLayoutEffect(() => {
    if (sourceFor && (voice?.active || chat.isStreaming)) setSourceFor(undefined);
  }, [sourceFor, voice?.active, chat.isStreaming]);

  const inline = usePanelWindow(owner, collapsed, data, act, setNotice);
  if (!ownsRoute) return null;
  // The composer animates with a CSS transform. Mount the fallback at the
  // document root so the bar stays at the top of the actual viewport.
  return <>
    {sourceFor && sourceFor === agent?.id && <PanelCapture agentId={sourceFor} initial={shot} dictating={composerDictating}
      plan={plan} onDone={result => {
        setSourceFor(undefined);
        if (result === 'browser') { onBrowser(); return; }
        if (result === 'live') { setShot(undefined); return; }
        if (result) setShot(result);
        onCollapse(false);
      }}/>}
    {inline && createPortal(
      <ComputerUsePanel view={{owner, revision:0, collapsed, data}} dispatch={act} inline/>,
      document.body,
    )}
  </>;
}
