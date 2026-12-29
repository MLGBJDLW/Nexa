import { useEffect, useRef, useState } from 'react';
import { ArrowUp, AudioLines, Mic, Settings2, Square, Volume2, VolumeX } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { MobileDialog, type MobileChatPresentation } from './MobileChatShell';
import type { NativeVoiceCall, RemoteChatClient } from './remoteClient';
import type { AgentRunEvent } from '../../types/conversation';
import { NativeError, nativeErrorDetail } from './nativeError';
import { useMobileControlVoice } from './useMobileControlVoice';
import { useFastTarget } from './useFastTarget';
import { isControlNoise, isControlStop, isPlaybackTail } from '../computerUse/controlSpeech';
import { afterVisibleText, measureCommand, uncertainInput, type CommandTiming, type SpeechTiming } from '../computerUse/fastTiming';
import { DesktopReview } from '../computerUse/DesktopReview';
import { FastDiagnostics } from '../computerUse/FastDiagnostics';
import { canPreviewLocalAnswer, compactControlReply, MobileControlReply, visibleControlReply } from '../computerUse/fastReply';
import { previewLabel, type VoicePreview } from '../computerUse/voicePreview';
import './mobileFastPanel.css';

type Target = NonNullable<MobileChatPresentation['fastControl']>;

function ControlAnswer({ text }: {text: string}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const brief = compactControlReply(text);
  if (!brief || brief === text) return <p>{text}</p>;
  return <div className="min-w-0 flex-1">
    <p>{expanded ? text : brief}</p>
    <button type="button" aria-expanded={expanded} onClick={() => setExpanded(value => !value)}>
      {t(expanded ? 'chat.collapseMessage' : 'chat.expandMessage')}
    </button>
  </div>;
}

interface Props {
  client: RemoteChatClient;
  target: Target;
  connectionId?: string | null;
  modelSelection?: unknown;
  model?: string | null;
  approvalMode?: string;
  micBusy: boolean;
  settings?: () => void;
  configure: () => void;
}
interface Approval {
  runId: string;
  request: {
    id: string;
    toolName: string;
    reason: string;
    targetValue: string;
    argumentsPreview: string;
    targetKind?: string;
    expiresAt?: string | null;
    choices?: string[];
  };
}

function ApprovalScope({ request, local }: { request: Approval['request']; local: boolean }) {
  const { t } = useTranslation();
  const details = (
    <>
      <p>{request.reason}</p>
      {request.targetValue && request.targetValue !== '*' && <p>{request.targetValue}</p>}
      <pre>{request.argumentsPreview}</pre>
    </>
  );
  if (local && request.toolName === 'phone_control' && !request.choices?.length) {
    try {
      const args = JSON.parse(request.argumentsPreview);
      // Summarize only a single explicit launch. Other actions, extra
      // operands, truncated requests and unrecognized warnings stay visible.
      if (
        args?.action === 'open_app' &&
        args.deviceId === 'local' &&
        typeof args.packageName === 'string' &&
        /^[A-Za-z0-9_]+(?:\.[A-Za-z0-9_]+)+$/.test(args.packageName) &&
        Object.keys(args).length === 3 &&
        request.targetValue === '*' &&
        request.reason === 'Phone action: open_app on local in ' + args.packageName
      ) {
        return (
          <>
            <h3>{t('settings.fastOpenAppCheck')}</h3>
            <p className="mf-package" dir="ltr">
              {args.packageName}
            </p>
            <details>
              <summary>{t('settings.fastOperationDetails')}</summary>
              {details}
            </details>
          </>
        );
      }
    } catch {
      /* Keep the original permission request intact. */
    }
  }
  return (
    <>
      <h3>{request.toolName}</h3>
      {details}
    </>
  );
}
interface Page {
  run: { id: string; status: string; finalMessageId?: string; errorMessage?: string } | null;
  events: AgentRunEvent[];
  hasMore: boolean;
  nextSequence?: number;
  durableHighWater?: number;
}
interface Command {
  timing: CommandTiming;
  text: string;
  key: string;
  spoken: boolean;
  voiceCallId?: string;
  reasoning: boolean;
  adaptive: boolean;
}
interface Attempt {
  command: Command;
  chat?: string;
  run?: string;
  revoked: boolean;
  stopping: boolean;
  cursor: number;
  reading: boolean;
  again: boolean;
  initialReadRetried?: boolean;
  uncertain?: boolean;
  preview: MobileControlReply;
  missingSince?: number;
}
interface VoiceCall {
  id: string;
  api: NativeVoiceCall;
  active: boolean;
  realtime: boolean;
  busyRetries: number;
  pendingTranscript?: symbol;
}
type Stage = 'ready' | 'accepted' | 'review' | 'stopping' | 'done' | 'failed';
const endStates = ['failed', 'cancelled', 'completed', 'paused', 'awaiting_user_input', 'stopped'];

// One conversation per open surface. Voice and keyboard share the same
// single-flight queue. A late receipt may release only its own attempt.
export function MobileFastPanel({
  client,
  target,
  connectionId,
  modelSelection,
  model,
  approvalMode,
  micBusy,
  settings,
  configure,
}: Props) {
  const { t, locale } = useTranslation();
  const supported = client.paired.manifest.capabilities?.includes('chat-fast-v1');
  const destination = useFastTarget(client, target.local);
  const routes = useRef(target.destinations);
  routes.current = target.destinations;
  const transfer = useRef<string | null>(null);
  const [switching, setSwitching] = useState(false);
  const canLaunch = target.enabled && !!connectionId && !!supported && !micBusy && destination.ready && !switching;
  const [stage, setStage] = useState<Stage>('ready');
  const [input, setInput] = useState('');
  const [heard, setHeard] = useState('');
  const [request, setRequest] = useState('');
  const [answer, setAnswer] = useState('');
  const [preview, setPreview] = useState('');
  const [recognizing, setRecognizing] = useState(false);
  const [discarded, setDiscarded] = useState(false);
  const replyTimer = useRef<CommandTiming | undefined>(undefined);
  const replyBox = useRef<HTMLDivElement>(null);
  const [error, setError] = useState('');
  const [listening, setListening] = useState(false);
  const [requestingMic, setRequestingMic] = useState(false);
  const [startingCall, setStartingCall] = useState(false);
  const access = useRef<AbortController | null>(null);
  const [speaking, setSpeaking] = useState(false);
  const [autoRead, setAutoRead] = useState(false);
  const autoReadEnabled = useRef(false);
  autoReadEnabled.current = autoRead;
  const [meter, setMeter] = useState(0);
  const [continuous, setContinuous] = useState(true);
  const backgroundKey = 'nexa.mobile.voiceCall.' + JSON.stringify([client.paired.manifest.serverId, client.paired.device.id]);
  const [background, setBackground] = useState(() => localStorage.getItem(backgroundKey) === 'true');
  const call = useRef<VoiceCall | null>(null);
  const [reasoning, setReasoning] = useState(false);
  const [adaptive, setAdaptive] = useState(false);
  const [approval, setApproval] = useState<Approval>();
  const [responding, setResponding] = useState(false);
  const alive = useRef(true);
  const mic = useRef<{ id: string; ending: boolean; speaking: boolean } | null>(null);
  const retryMic = useRef<number | undefined>(undefined);
  const playback = useRef<{ cancelled: boolean } | null>(null);
  const lastPlayback = useRef<{ text: string; ended: number } | null>(null);
  const current = useRef<Attempt | null>(null);
  const queued = useRef<Command | null>(null);
  const chat = useRef('');
  const timer = useRef<number | undefined>(undefined);
  const speech = client.nativeSpeech;
  const useBackground = !!speech?.voiceCall && target.taskNotifications === true && continuous && background;
  const [hint, setHint] = useState<{source:string; value:VoicePreview}>();
  useEffect(()=>{
    const local=speech?.previewControl;
    if(!local || !listening || !heard || heard.length>200 || document.hidden) {
      setHint(undefined);
      return;
    }
    let retired=false;
    // Only the Android-side parser can see an uncommitted syllable. A
    // correction, final transcript or background transition retires it.
    const timer=window.setTimeout(()=>{
      void local(heard).then(value=>{
        if(!retired && !document.hidden)setHint({source:heard,value});
      }).catch(()=>{if(!retired)setHint(undefined);});
    },55);
    return ()=>{retired=true;window.clearTimeout(timer);};
  },[heard,listening,speech]);
  const hintText=listening && heard && hint?.source===heard ? previewLabel(t,hint.value) : undefined;
  const realtime = useMobileControlVoice({
    begin: () => {
      // An acoustic onset may be a chime. Only a final command or an
      // explicit Stop may replace the current task or its queued correction.
      setHeard('');
      setRecognizing(false);
      setDiscarded(false);
    },
    recognizing: () => setRecognizing(true),
    discarded: () => {
      setHeard('');
      setRecognizing(false);
      setDiscarded(!current.current);
      if (!continuous) endMic();
    },
    partial: (text) => isControlStop(text, true) ? stop() : setHeard(text),
    final: (text, timing) => {
      setRecognizing(false);
      setHeard('');
      if (!continuous) endMic();
      const owner = call.current;
      if (!owner) send(text, true, timing);
      else {
        const ticket = Symbol();
        owner.pendingTranscript = ticket;
        void verifyCall(owner).then(ok => {
          if (owner.pendingTranscript !== ticket) return;
          owner.pendingTranscript = undefined;
          if (ok && owner === call.current && !playback.current) latest.current.send(text, true, timing);
        });
      }
    },
    error: (cause) => {
      endMic();
      setError(nativeErrorDetail(cause));
    },
    stop,
    level: setMeter,
  });
  const active = !!current.current;
  const valid = (a: Attempt) => alive.current && current.current === a;
  const dispatch = useRef<() => void>(() => {});
  const microphoneStatus = requestingMic ? t('remote.mobilePermissions')
    : startingCall ? t('settings.fastConnecting')
    : discarded ? t('settings.fastDiscarded')
    : listening ? t('live.listening') : undefined;
  async function cancelDictation() {
    window.clearTimeout(retryMic.current);
    retryMic.current = undefined;
    const old = mic.current;
    mic.current = null;
    setHeard('');
    setMeter(0);
    setRecognizing(false);
    if (old) await speech?.cancel(old.id);
  }
  function endMic() {
    const owner = call.current;
    call.current = null;
    if (owner) void owner.api.stop(owner.id).catch(() => {});
    access.current?.abort();
    access.current = null;
    setRequestingMic(false);
    setStartingCall(false);
    realtime.stop();
    void cancelDictation().catch(() => {});
    setListening(false);
  }
  function quiet(resumeCall = false) {
    if (playback.current) {
      playback.current.cancelled = true;
      void speech?.stop().catch(() => {});
      if (resumeCall && call.current?.active) return;
    }
    playback.current = null;
    setSpeaking(false);
  }
  function finishSwitch() {
    const next = transfer.current;
    if (!next || !alive.current) return;
    transfer.current = null;
    setSwitching(false);
    chat.current = '';
    if (!routes.current?.select(next)) setError(t('remote.fastTargetUnavailable'));
  }
  function switchTarget(key: string) {
    if (!alive.current || transfer.current || key === routes.current?.selected ||
        !routes.current?.choices.some(choice => choice.key === key && !choice.disabled)) return;
    // Do not carry the old target's prompt, approval, playback or preview
    // into another host. The current run keeps its original client until
    // its authoritative terminal result arrives.
    transfer.current = key;
    setSwitching(true);
    setInput('');
    setHint(undefined);
    setApproval(undefined);
    setAnswer('');
    setRequest('');
    setError('');
    stop();
    if (!current.current) finishSwitch();
  }
  function retire(a: Attempt) {
    if (!valid(a)) return;
    current.current = null;
    window.clearTimeout(timer.current);
    setApproval(undefined);
    setResponding(false);
    setStage('ready');
    if (transfer.current) finishSwitch();
    else dispatch.current();
  }
  async function interrupt(a: Attempt) {
    a.revoked = true;
    a.command.timing.end('interrupted');
    if (valid(a)) {
      setStage('stopping');
      setApproval(undefined);
      setPreview('');
    }
    if (!a.chat || !a.run || a.stopping) return;
    a.stopping = true;
    try {
      await client.rpc('chat.stop', { conversationId: a.chat, runId: a.run });
    } catch (cause) {
      if (valid(a)) {
        a.stopping = false;
        transfer.current = null;
        setSwitching(false);
        queued.current = null;
        setError(nativeErrorDetail(cause));
      }
    }
    if (valid(a)) void refresh(a);
  }
  function stop() {
    queued.current?.timing.end('interrupted');
    queued.current = null;
    endMic();
    quiet();
    setPreview('');
    setDiscarded(false);
    if (current.current) void interrupt(current.current);
    else setStage('ready');
  }
  // A saved preference never starts capture. Only the foreground mic
  // gesture may create this owner, and every terminal signal revokes it.
  async function startCall(sessionId?: string) {
    const api = speech?.voiceCall;
    if (!api || !alive.current || document.hidden || call.current ||
        !latest.current.canLaunch || !latest.current.useBackground) return false;
    const owner: VoiceCall = { id: crypto.randomUUID(), api, active: false, realtime: !!sessionId, busyRetries: 0 };
    call.current = owner;
    try {
      await api.start(owner.id, sessionId, error => {
        if (call.current !== owner) return;
        stop();
        if (error) setError(error);
      });
      if (call.current !== owner) {
        // Stop may have raced native startup before the service existed.
        await api.stop(owner.id).catch(() => {});
        return false;
      }
      owner.active = true;
      setStartingCall(false);
      return true;
    } catch (cause) {
      if (call.current === owner) {
        endMic();
        setError(nativeErrorDetail(cause));
      }
      return false;
    }
  }
  async function verifyCall(owner: VoiceCall) {
    if (!owner.active || call.current !== owner) return false;
    const allowed = await owner.api.active(owner.id).catch(cause => {
      if (call.current === owner) setError(nativeErrorDetail(cause));
      return false;
    });
    if (call.current !== owner) return false;
    if (!allowed || !latest.current.canLaunch || !latest.current.useBackground) {
      stop();
      return false;
    }
    return true;
  }
  function canListen() {
    return alive.current && latest.current.canLaunch && (!document.hidden ||
      (latest.current.useBackground && call.current?.active === true));
  }
  function project(a: Attempt, event: AgentRunEvent) {
    if (!valid(a) || a.revoked || event.runId !== a.run) return;
    const sentence = a.preview.push(event);
    if (sentence !== undefined) setPreview(sentence);
    if (event.kind === 'toolStarted' || event.kind === 'toolPreparing') a.command.timing.mark('firstTool');
    if (event.kind === 'toolCompleted') {
      const payload = event.payload as {
        run?: {
          callId?: string;
          toolName?: string;
          providerExecuted?: boolean;
          isError?: boolean;
          artifacts?: unknown;
        };
      };
      if (payload?.run) {
        a.command.timing.pointer(payload.run);
        a.command.timing.receipt(payload.run);
        a.uncertain ||= uncertainInput(payload.run.artifacts, payload.run.isError);
      }
    }
  }
  async function refresh(a: Attempt) {
    if (!valid(a) || !a.chat || !a.run) return;
    if (a.reading) {
      a.again = true;
      return;
    }
    window.clearTimeout(timer.current);
    a.reading = true;
    try {
      const page = await client.rpc<Page>('chat.resume', {
        conversationId: a.chat,
        runId: a.run,
        afterSequence: a.cursor,
      });
      if (!valid(a)) return;
      if (!page.run || page.run.id !== a.run) {
        a.missingSince ??= performance.now();
        if (performance.now() - a.missingSince > 5000) {
          setError(t('settings.fastConnectionLost'));
          endMic();
          queued.current?.timing.end('interrupted');
          queued.current = null;
        }
        return;
      }
      const events = (page.events ?? []).filter((e) => e.runId === a.run && e.eventSeq > a.cursor);
      const cursor = Math.max(a.cursor, page.nextSequence ?? 0, ...events.map((e) => e.eventSeq));
      if (page.hasMore && !(cursor > a.cursor)) throw new Error(t('settings.fastConnectionLost'));
      if (a.missingSince !== undefined) {
        a.missingSince = undefined;
        setError('');
      }
      const run = page.run;
      a.cursor = cursor;
      for (const event of events) project(a, event);
      // The run snapshot can already be terminal while the last input
      // receipt and Stop decision are still on the next event page.
      if (page.hasMore) { a.again = true; return; }
      if (endStates.includes(run.status)) {
        a.command.timing.end(
          a.uncertain ? 'uncertain' : run.status === 'completed' ? 'completed' : run.status === 'cancelled' ? 'interrupted' : 'failed',
        );
        if (a.revoked) {
          retire(a);
          return;
        }
        if (a.uncertain) {
          endMic();
          setStage('failed');
          setError(t('settings.fastCheckPrevious'));
        } else if (run.status === 'completed') {
          // A complete answer in the matching terminal event can be shown
          // without another RPC. Never substitute a previous round's answer.
          const event = events.find((e) => e.kind === 'done')?.payload as
            | { message?: { id?: string; content?: string }; messageTruncated?: boolean }
            | undefined;
          let reply =
            event?.messageTruncated !== true &&
            event?.message?.id === run.finalMessageId &&
            typeof event?.message?.content === 'string'
              ? event.message.content
              : '';
          if (!reply) {
            const history = await client.rpc<{
              messages: Array<{ id: string; role: string; content: string }>;
            }>('chat.read', { conversationId: a.chat });
            if (!valid(a)) return;
            if (a.revoked) {
              retire(a);
              return;
            }
            reply =
              history.messages.find((item) => item.id === run.finalMessageId && item.role === 'assistant')
                ?.content || '';
          }
          reply = visibleControlReply(reply);
          setAnswer(reply);
          // A correction can still be awaiting its final transcript when the
          // previous run finishes. Starting playback would cancel that mic.
          if (reply && a.command.spoken && autoReadEnabled.current && canListen()
              && a.command.voiceCallId === call.current?.id
              && !call.current?.pendingTranscript
              && !mic.current?.speaking && !realtime.hearing()) {
            const restart = latest.current.continuous && (!!mic.current || retryMic.current !== undefined || realtime.active());
            void speak(compactControlReply(reply) || reply, restart, a.command.timing);
          }
          setStage('done');
        } else if (run.status === 'cancelled') setStage('ready');
        else {
          setStage('failed');
          // The Android executor's generic run label may hide a specific
          // recovery instruction, e.g. a missing local model context limit.
          const failure = target.local && events.find(e => e.kind === 'error' && e.visibility === 'user');
          const detail = failure && !Array.isArray(failure.payload) && failure.payload?.error;
          setError(typeof detail === 'string' && detail.trim() ? detail : run.errorMessage || t('settings.fastFailed'));
        }
        setPreview('');
        current.current = null;
        setApproval(undefined);
        setResponding(false);
        return;
      }
      if (a.revoked) return;
      if (run.status === 'waiting_approval' || events.some((e) => e.kind === 'approvalRequested')) {
        const items = await (client.approvalsFor?.<Approval[]>(a.chat) ??
          client.rpc<Approval[]>('approvals.list'));
        if (!valid(a) || a.revoked) return;
        const pending = items.find((x) => x.runId === a.run);
        setApproval(pending);
        if (pending) {
          endMic();
          setStage('review');
          return;
        }
      } else setApproval(undefined);
    } catch (cause) {
      if (valid(a)) {
        a.missingSince ??= performance.now();
        if (performance.now() - a.missingSince > 5000) {
          endMic();
          queued.current?.timing.end('interrupted');
          queued.current = null;
          setError(t('settings.fastConnectionLost'));
        } else setError(nativeErrorDetail(cause));
      }
    } finally {
      a.reading = false;
      if (valid(a)) {
        // Events remain primary. One early fallback covers a local answer
        // committed in the gap between fastStart and subscription delivery.
        const initial=!a.initialReadRetried && !a.cursor && !a.missingSince && target.local;
        const retry=a.again ? 16 : initial ? 170 : 900;
        if(initial)a.initialReadRetried=true;
        timer.current = window.setTimeout(() => void refresh(a), retry);
        a.again = false;
      }
    }
  }

  async function launch(a: Attempt) {
    const { command } = a;
    // Only run on this phone, for a complete request in minimum mode.
    // Writing history, read-aloud and approvals still use the normal run.
    if (target.local && !command.reasoning && !command.adaptive && canPreviewLocalAnswer(command.text)) {
      void speech?.exactControlAnswer?.(command.text).then((text) => {
        if (text && valid(a) && !a.revoked && !document.hidden && a.preview.acceptsLocalAnswer) {
          setPreview(text);
        }
      }).catch(() => {});
    }
    try {
      if (!chat.current) {
        const created = await client.rpc<{ id: string }>('chat.create', { connectionId, modelSelection });
        if (!valid(a)) return;
        if (!created.id) throw new Error(t('settings.fastFailed'));
        chat.current = created.id;
      }
      if (a.revoked) {
        retire(a);
        return;
      }
      a.chat = chat.current;
      // A correction may have waited for the previous run to stop or for
      // chat creation. Native Stop can arrive before its JS notification.
      // Recheck this exact call at dispatch and never transfer a queued
      // transcript to a later call, even on the same device.
      if (command.voiceCallId) {
        const owner = call.current;
        if (!owner || owner.id !== command.voiceCallId || !(await verifyCall(owner)) ||
            owner !== call.current || !valid(a) || a.revoked) {
          if (!a.revoked) command.timing.end('interrupted');
          retire(a);
          return;
        }
      }
      const verified = await destination.verify();
      if (!valid(a)) return;
      if (a.revoked || transfer.current) { retire(a); return; }
      if (!['local','legacy','verified'].includes(verified.status) ||
          !client.paired.manifest.capabilities?.includes('chat-fast-v1') ||
          (!target.local && client.state.phase !== 'connected')) {
        throw new Error(t('remote.fastTargetUnavailable'));
      }
      a.command.timing.mark('queue');
      const result = await client.rpc<{ runId: string }>('chat.fastStart', {
        ...(verified.status === 'verified' && { targetId: verified.target!.targetId }),
        conversationId: a.chat,
        connectionId,
        modelSelection,
        message: a.command.text,
        idempotencyKey: a.command.key,
        // Older paired clients require this field. The user's current
        // wording still determines which device actions are appropriate.
        readOnly: false,
        reasoning: a.command.reasoning,
        adaptive: a.command.adaptive,
        spoken: a.command.spoken,
        ...(target.local && { toolApprovalMode: approvalMode ?? 'ask' }),
      });
      if (!result.runId) throw new Error(t('settings.fastFailed'));
      a.run = result.runId;
      a.command.timing.mark('launch');
      if (!valid(a) || a.revoked) {
        await interrupt(a);
        return;
      }
      void refresh(a);
    } catch (cause) {
      if (valid(a)) {
        current.current = null;
        transfer.current = null;
        setSwitching(false);
        queued.current = null;
        endMic();
        setPreview('');
        a.command.timing.end('failed');
        setStage('failed');
        setError(
          nativeErrorDetail(cause).includes('Enable Nexa Mode on the paired')
            ? t('settings.fastHostDisabled')
            : nativeErrorDetail(cause),
        );
      }
    }
  }
  dispatch.current = () => {
    if (current.current || !queued.current || !alive.current || !canLaunch || transfer.current) return;
    const command = queued.current;
    queued.current = null;
    const a: Attempt = {
      command,
      preview: new MobileControlReply(),
      revoked: false,
      stopping: false,
      cursor: 0,
      reading: false,
      again: false,
    };
    replyTimer.current = command.timing;
    setPreview('');
    setDiscarded(false);
    current.current = a;
    setStage('accepted');
    setError('');
    setAnswer('');
    setRequest(command.text);
    void launch(a);
  };
  function send(raw: string, spoken = false, timing?: SpeechTiming) {
    const text = raw.trim();
    if (!alive.current || !canLaunch || !text || approval || transfer.current) return false;
    if (isControlStop(text)) {
      stop();
      return false;
    }
    if (spoken && ignoredSpeech(text)) {
      setDiscarded(!current.current);
      return false;
    }
    if (!spoken) {
      setInput('');
      endMic();
    }
    quiet();
    queued.current?.timing.end('interrupted');
    queued.current = {
      key: crypto.randomUUID(),
      text,
      spoken,
      voiceCallId: spoken ? call.current?.id : undefined,
      reasoning,
      adaptive,
      timing: measureCommand(target.local ? 'phone' : 'paired', timing),
    };
    if (current.current) void interrupt(current.current);
    else dispatch.current();
    return true;
  }
  const latest = useRef({ send, canLaunch, continuous, useBackground });
  latest.current = { send, canLaunch, continuous, useBackground };
  function ignoredSpeech(text: string) {
    const echo = lastPlayback.current;
    return isControlNoise(text) || !!(echo && performance.now() - echo.ended < 2000 && isPlaybackTail(text, echo.text));
  }
  function waitForDictation(ticket: { ending: boolean }, busyDelay?: number) {
    mic.current = null;
    setHeard('');
    setMeter(0);
    setRecognizing(false);
    setDiscarded(!busyDelay && !current.current);
    if (ticket.ending || !latest.current.continuous || !canListen()) {
      endMic();
      return;
    }
    // A system recognizer can end an utterance with NO_MATCH on silence.
    // Give it time to release the mic. Stop cancels this retry.
    retryMic.current = window.setTimeout(() => {
      retryMic.current = undefined;
      if (!latest.current.continuous || !canListen() || playback.current) {
        endMic();
        return;
      }
      void listen();
    }, busyDelay ?? 300);
  }
  async function listen() {
    if (!speech || mic.current || !canListen()) return;
    quiet();
    setListening(true);
    setError('');
    setHeard('');
    setDiscarded(false);
    const ticket = { id: crypto.randomUUID(), ending: false, speaking: false };
    mic.current = ticket;
    const owner = call.current;
    try {
      await speech.prepare?.(ticket.id, owner?.id);
      if (mic.current !== ticket || owner !== call.current || !canListen()) {
        await speech.cancel(ticket.id);
        return;
      }
      const text = await speech.listen(locale, ticket.id, (event) => {
        if (mic.current !== ticket) return;
        if (event.level !== undefined) setMeter(Math.min(1, Math.max(0, event.level)));
        if (event.text?.trim()) {
          ticket.speaking = !isControlNoise(event.text);
          if (isControlStop(event.text, true)) stop();
          else setHeard(event.text);
        }
      }, 'control', owner?.id);
      if (mic.current !== ticket) return;
      if (owner) {
        ticket.speaking = !!text.trim() && !isControlNoise(text);
        if (!(await verifyCall(owner))) return;
        owner.busyRetries = 0;
      }
      if (!alive.current || mic.current !== ticket) return;
      if (!latest.current.send(text, true)) {
        if (mic.current === ticket) waitForDictation(ticket);
        return;
      }
      mic.current = null;
      setHeard('');
      setMeter(0);
      setRecognizing(false);
      if (latest.current.continuous && !ticket.ending && canListen()) void listen();
      else endMic();
    } catch (cause) {
      if (mic.current === ticket) {
        const detail = nativeErrorDetail(cause);
        if (owner && /\bspeech_cancelled\b/.test(detail)) {
          // The user stopped from Android's notification. The cancelled
          // speech request can settle before the call's terminal event.
          stop();
          return;
        }
        if (owner && /\bspeech_interrupted\b/.test(detail)) {
          // Stop can also race the gap between preparing and listening.
          // A missing native owner revokes the pending task immediately.
          if (!(await verifyCall(owner)) || mic.current !== ticket) return;
        }
        if (/\bspeech_no_match\b/.test(detail)) {
          if (owner) owner.busyRetries = 0;
          waitForDictation(ticket);
          return;
        }
        // Some Android recognizers briefly keep the audio device after
        // silence or read-aloud. Never retry a partial utterance or a
        // timeout, permission denial or permanent provider failure.
        if (owner?.active && !ticket.speaking && /\bspeech_busy\b/.test(detail) && owner.busyRetries < 2) {
          waitForDictation(ticket, 500 * ++owner.busyRetries);
          return;
        }
        if (owner) stop();
        else endMic();
        setError(detail);
      }
    }
  }
  async function toggleMic() {
    if (call.current || realtime.active() || retryMic.current !== undefined) {
      endMic();
      quiet();
      return;
    }
    if (!mic.current && speech?.requestMicrophone) {
      if (access.current || document.hidden || !latest.current.canLaunch) return;
      quiet();
      setError('');
      const prompt = new AbortController();
      access.current = prompt;
      setRequestingMic(true);
      try {
        if (!(await speech.requestMicrophone())) throw new Error('speech_permission');
        if (prompt.signal.aborted) return;
        const grantedAt = Date.now();
        // Some Android versions resolve the native permission callback
        // before the activity or WebView becomes visible again.
        if (document.hidden)
          await new Promise<void>((resolve) => {
            const done = () => {
              clearTimeout(timeout);
              document.removeEventListener('visibilitychange', shown);
              prompt.signal.removeEventListener('abort', done);
              resolve();
            };
            const shown = () => {
              if (!document.hidden) done();
            };
            const timeout = window.setTimeout(done, 2400);
            prompt.signal.addEventListener('abort', done, { once: true });
            document.addEventListener('visibilitychange', shown);
          });
        if (prompt.signal.aborted || !alive.current || !latest.current.canLaunch) return;
        if (document.hidden || Date.now() - grantedAt > 2400) throw new Error('speech_interrupted');
      } catch (cause) {
        if (!prompt.signal.aborted && alive.current) setError(nativeErrorDetail(cause));
        return;
      } finally {
        if (access.current === prompt) {
          access.current = null;
          setRequestingMic(false);
        }
      }
    }
    if (realtime.available && !mic.current) {
      quiet();
      setListening(true);
      setHeard('');
      setError('');
      setStartingCall(latest.current.useBackground);
      await realtime.start(latest.current.useBackground ? startCall : undefined);
      return;
    }
    if (!mic.current) {
      if (latest.current.useBackground) {
        setListening(true);
        setStartingCall(true);
        if (!(await startCall())) return;
      }
      void listen();
      return;
    }
    const ticket = mic.current;
    if (ticket.ending || !speech?.finish) {
      endMic();
      return;
    }
    ticket.ending = true;
    setRecognizing(true);
    try {
      await speech.finish(ticket.id);
    } catch (cause) {
      if (mic.current === ticket) {
        endMic();
        setError(nativeErrorDetail(cause));
      }
    }
  }
  async function speak(text = answer, restart = false, timing?: CommandTiming) {
    if (!speech) return;
    if (playback.current) {
      quiet(true);
      return;
    }
    const owner = call.current;
    if (owner && !owner.active) return;
    if (!owner) endMic();
    setSpeaking(true);
    const entry = { cancelled: false };
    playback.current = entry;
    try {
      if (owner) {
        // Keep the native service and transcription socket alive across
        // read-aloud. The speaker must never become an input source.
        if (owner.realtime) {
          realtime.mute(true);
          await owner.api.mute(owner.id, true);
        } else await cancelDictation();
        if (!(await verifyCall(owner)) || entry.cancelled || playback.current !== entry) return;
      }
      const recordPlayback = timing?.playback();
      const receipt = await speech.speak(text, locale, owner?.id);
      if (playback.current === entry && !entry.cancelled) recordPlayback?.(receipt);
    } catch (cause) {
      if (alive.current && playback.current === entry && !entry.cancelled) {
        if (owner) endMic();
        setError(nativeErrorDetail(cause));
      }
    } finally {
      if (owner?.realtime && playback.current === entry && await verifyCall(owner)) {
        try {
          await owner.api.mute(owner.id, false);
          if (owner === call.current) realtime.mute(false);
        } catch (cause) {
          if (owner === call.current) {
            endMic();
            setError(nativeErrorDetail(cause));
          }
        }
      }
      if (alive.current && playback.current === entry) {
        lastPlayback.current = { text: text.slice(-512), ended: performance.now() };
        setSpeaking(false);
        playback.current = null;
        if (owner) {
          if (!owner.realtime && owner === call.current) void listen();
        } else if (
          restart &&
          autoReadEnabled.current &&
          latest.current.canLaunch &&
          latest.current.continuous &&
          !document.hidden &&
          !current.current
        ) {
          if (realtime.available) {
            setListening(true);
            void realtime.start();
          } else void listen();
        }
      }
    }
  }
  async function respond(item: Approval, decision: string) {
    const a = current.current;
    if (!a || a.run !== item.runId || a.revoked || responding) return;
    setResponding(true);
    try {
      await client.rpc('approvals.respond', { requestId: item.request.id, decision });
    } catch (cause) {
      if (valid(a)) setError(nativeErrorDetail(cause));
    } finally {
      if (valid(a)) {
        setResponding(false);
        setApproval(undefined);
        setStage('accepted');
        void refresh(a);
      }
    }
  }
  useEffect(() => {
    const timing = replyTimer.current;
    const node = replyBox.current?.querySelector('p');
    if (timing && node) return afterVisibleText(node, () => timing.mark('replyPaint'));
  }, [answer, preview, approval, error]);
  useEffect(() => {
    alive.current = true;
    const offConnection = client.subscribeConnection(({phase}) => {
      if (phase === 'revoked' || phase === 'closed') stop();
    });
    const off = client.subscribe((event) => {
      const a = current.current;
      if (event.event === 'connections:changed' && (target.local
        ? event.payload?.unchanged === true
        : event.payload?.manifestOnly === true && client.paired.manifest.capabilities?.includes('chat-fast-v1'))) return;
      if (event.event === 'privacy:revoked' || event.event === 'connections:changed') {
        stop();
        chat.current = '';
        setAnswer('');
        setRequest('');
        return;
      }
      if (!a) return;
      if (event.event === 'connection:resync') {
        void refresh(a);
        return;
      }
      if (
        event.event === 'agent://run-event' &&
        event.payload?.conversationId === a.chat &&
        event.payload?.runEvent?.runId === a.run
      ) {
        const update = event.payload.runEvent as AgentRunEvent;
        project(a, update);
        // Text arrives incrementally. Avoid a separate history request for every token.
        if (!['outputDelta', 'outputSnapshot', 'thinking', 'usageUpdated'].includes(update.kind))
          void refresh(a);
      }
    });
    const hide = () => {
      setHint(undefined);
      if (call.current?.active && latest.current.useBackground && latest.current.canLaunch) return;
      // The OS permission sheet obscures the WebView before it answers.
      // Only an already active service may retain capture on another app.
      if (!access.current || mic.current || realtime.active()) endMic();
      quiet();
      queued.current?.timing.end('interrupted');
      queued.current = null;
    };
    const visibility = () => {
      if (document.hidden) hide();
      else {
        const owner = call.current;
        if (owner?.active) void verifyCall(owner);
        if (current.current) void refresh(current.current);
      }
    };
    document.addEventListener('visibilitychange', visibility);
    window.addEventListener('nexa:activityStopped', hide);
    window.addEventListener('pagehide', stop);
    return () => {
      alive.current = false;
      off();
      offConnection();
      document.removeEventListener('visibilitychange', visibility);
      window.removeEventListener('nexa:activityStopped', hide);
      window.removeEventListener('pagehide', stop);
      window.clearTimeout(timer.current);
      stop();
    };
  }, [client]);
  useEffect(() => {
    if (!canLaunch || (call.current && !useBackground)) stop();
  }, [canLaunch, useBackground]);
  const close = () => {
    transfer.current = null;
    stop();
    target.close();
  };
  return (
    <MobileDialog title={t('settings.computerUseFast')} onClose={close}>
      <section className="mobile-fast" data-testid="mobile-fast-panel">
        <div className="mf-target">
          {target.destinations && target.destinations.choices.length > 1 ? (
            <select data-testid="fast-destination" aria-label={t('remote.mobileTarget')}
              disabled={switching || responding}
              value={target.destinations.selected}
              onChange={event => switchTarget(event.target.value)}>
              {target.destinations.choices.map(choice => (
                <option key={choice.key} value={choice.key} disabled={choice.disabled}>
                  {choice.label}
                </option>
              ))}
            </select>
          ) : <span>{target.label}</span>}
          <small>{model}</small>
          <button
            type="button"
            aria-label={t('settings.computerUse')}
            onClick={() => {
              close();
              settings?.();
            }}
          >
            <Settings2 size={18} />
          </button>
        </div>
        {supported && <div data-testid="fast-capabilities" className="mf-capabilities" role="status">
          {switching ? t('settings.fastDraining') :
            destination.status === 'checking' ? t('remote.route_connecting') :
            destination.status === 'legacy' ? t('remote.fastLegacyTarget') :
            destination.status === 'offline' ? t('remote.reconnecting') :
            destination.status === 'invalid' ? t('remote.fastTargetUnavailable') : <>
              <strong>{target.local ? t('remote.mobilePhone') : t(destination.status === 'verified' ? 'remote.route_ready' : 'remote.disabled')}</strong>
              {[
                {label:t('settings.fastSourceDesktop'), active:target.local ? !!target.screenCapture : !!destination.target?.view},
                {label:t('settings.fastSourceControls'), active:target.local ? target.accessible : !!destination.target?.input},
                ...(!target.local ? [{label:'Live', active:!!destination.target?.live}] : []),
              ].map(({label,active}) => <span key={label} data-active={active}>
                {label}{!active && <span className="sr-only"> · {t('remote.disabled')}</span>}
              </span>)}
            </>}
        </div>}
        {!supported ? (
          <p role="alert">{t('settings.computerUsePhoneUpdate')}</p>
        ) : !destination.ready && !switching ? (
          destination.status === 'checking' ? null : <div className="mf-target-retry">
            {destination.status === 'disabled' && <span>{destination.target?.enabled
              ? t(!destination.target.view ? 'remote.screenUnavailable' : 'settings.fastReadOnly')
              : t('settings.fastHostDisabled')}</span>}
            <button type="button" onClick={() => { setError(''); void destination.verify(); }}>{t('common.retry')}</button>
          </div>
        ) : !connectionId ? (
          <button
            type="button"
            onClick={() => {
              close();
              configure();
            }}
          >
            {t('live.selectConnection')}
          </button>
        ) : target.local && (!target.accessible || target.taskNotifications === false) ? (
          <button
            type="button"
            onClick={() => {
              close();
              (target.permissions ?? settings)?.();
            }}
          >
            <span>
              {!target.accessible && (
                <span className="block">
                  {t(target.accessibilityEnabled ? 'remote.mobileAccessDisconnected' : 'settings.fastPhoneAccess')}
                </span>
              )}
              {target.taskNotifications === false && (
                <span className="block">{t('remote.mobileNotifications')} · {t('remote.disabled')}</span>
              )}
            </span>
          </button>
        ) : (
          <p className="mobile-section-hint">{t('settings.computerUseSafety')}</p>
        )}
        <div className={microphoneStatus ? 'mf-activity' : 'sr-only'} role="status" aria-live="polite">
          {microphoneStatus && <AudioLines aria-hidden size={22} style={{ transform: 'scaleY(' + (0.65 + meter) + ')' }} />}
          {microphoneStatus && <strong>{microphoneStatus}</strong>}
          <span className="sr-only">{recognizing ? t('settings.fastRecognizing')
            : stage === 'accepted' ? t('settings.fastAccepted')
            : stage === 'done' ? t('settings.computerUseReplyReady') : ''}</span>
        </div>
        {request && <p className="mf-request">{request}</p>}
        {heard && <p className="mf-partial">{heard}</p>}
        {hintText && !error && !approval && <span role="status" className="mf-hint">{hintText}</span>}
        {/* Hold one response row before observation. On a short screen the
            sheet can hit its height limit and move a marked control when
            the acknowledgement and its speaker button are inserted. */}
        {active && !answer && !preview && !approval && !error && (
          <div className="mf-reply-pending" aria-hidden="true"><i /><i /><i /></div>
        )}
        {preview && !answer && !approval && !error && (
          <div ref={replyBox} className="mf-answer">
            <p>{preview}</p>
          </div>
        )}
        {answer && (
          <div ref={replyBox} className="mf-answer">
            <ControlAnswer key={answer} text={answer}/>
            {speech && (
              <button
                type="button"
                onClick={() => void speak()}
                aria-label={t(speaking ? 'remote.stop' : 'settings.fastReadAnswer')}
              >
                {speaking ? <VolumeX size={19} /> : <Volume2 size={19} />}
              </button>
            )}
          </div>
        )}
        {error && (
          <div role="alert" className="mf-error">
            {[
              t('settings.fastHostDisabled'),
              t('settings.fastFailed'),
              t('settings.computerUseNoTranscript'),
            ].includes(error) ? (
              error
            ) : (
              <NativeError detail={error} />
            )}
            {error.includes('speech_permission') && speech?.openMicrophoneSettings && (
              <button
                type="button"
                onClick={() =>
                  void speech.openMicrophoneSettings?.().catch((cause) => setError(nativeErrorDetail(cause)))
                }
              >
                {t('remote.mobileAppInfo')}
              </button>
            )}
          </div>
        )}
        {approval && (
          <section className="mf-approval">
            {approval.request.toolName === 'desktop_review' ?
              <DesktopReview key={approval.request.id} request={approval.request} disabled={responding}
                onDecide={decision => void respond(approval,decision)}/> : <>
            <ApprovalScope request={approval.request} local={target.local} />
            {approval.request.choices?.length ? (
              approval.request.choices.map((label, i) => (
                <button
                  type="button"
                  disabled={responding}
                  key={i}
                  onClick={() => void respond(approval, 'select_option:' + i)}
                >
                  {label}
                </button>
              ))
            ) : (
              <button type="button" disabled={responding} onClick={() => void respond(approval, 'allow_once')}>
                {t('remote.allowOnce')}
              </button>
            )}
            <button type="button" disabled={responding} onClick={() => void respond(approval, 'deny')}>
              {t('remote.deny')}
            </button>
            </>}
          </section>
        )}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            send(input);
          }}
        >
          <textarea
            rows={2}
            disabled={switching}
            maxLength={4000}
            autoCapitalize="sentences"
            aria-label={t('settings.computerUsePrompt')}
            placeholder={t('settings.computerUsePrompt')}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.nativeEvent.isComposing && !e.shiftKey) {
                e.preventDefault();
                send(input);
              }
            }}
          />
          <div className="mf-controls">
            {speech && (
              <button
                type="button"
                aria-pressed={listening}
                aria-busy={requestingMic}
                className="mf-mic"
                aria-label={t(listening ? 'voice.stopRecording' : 'remote.voiceInput')}
                disabled={!canLaunch || !!approval || requestingMic}
                onClick={() => void toggleMic()}
              >
                <Mic size={20} />
                {t(listening ? 'voice.stopRecording' : 'remote.voiceInput')}
              </button>
            )}
            {(active || listening || requestingMic) && (
              <button
                className="mf-stop"
                type="button"
                onClick={stop}
                aria-label={t('settings.computerUseStopPanel')}
              >
                <Square size={17} fill="currentColor" />
              </button>
            )}
            <button
              type="submit"
              disabled={!input.trim() || !canLaunch || !!approval}
              className="mf-send"
              aria-label={t('remote.send')}
            >
              <ArrowUp size={21} />
            </button>
          </div>
        </form>
        {!!realtime.routes.length && (
          <label className="mf-selector">
            {t('settings.computerUseRealtime')}
            <select
              aria-label={t('settings.computerUseRealtime')}
              disabled={listening || requestingMic}
              value={realtime.selected}
              onChange={(e) => realtime.setSelected(e.target.value)}
            >
              <option value="">{t('settings.computerUseDictation')}</option>
              {realtime.routes.map((v) => (
                <option key={v.connectionId + v.model} value={v.key}>
                  {v.label}
                </option>
              ))}
            </select>
          </label>
        )}
        {speech && (
          <label>
            <input type="checkbox" checked={continuous} onChange={(e) => {
              if (call.current && !e.target.checked) stop();
              setContinuous(e.target.checked);
            }} />
            {t('settings.computerUseContinuous')}
          </label>
        )}
        {speech?.voiceCall && continuous && (
          <div>
            <label>
              <input
                type="checkbox"
                aria-describedby="mf-background-hint"
                checked={background && target.taskNotifications === true}
                disabled={target.taskNotifications !== true || requestingMic || (listening && !background)}
                onChange={(event) => {
                  const enabled = event.target.checked;
                  if (!enabled && call.current) stop();
                  setBackground(enabled);
                  localStorage.setItem(backgroundKey, String(enabled));
                }}
              />
              {t('settings.fastBackgroundVoice')}
            </label>
            <p id="mf-background-hint" className="mobile-section-hint">
              {t(target.taskNotifications === true ? 'settings.fastBackgroundVoiceHint' : 'nativeError.notifications')}
            </p>
          </div>
        )}
        {speech && (
          <label>
            <input
              type="checkbox"
              checked={autoRead}
              onChange={(e) => {
                setAutoRead(e.target.checked);
                if (!e.target.checked) quiet(true);
              }}
            />
            {t('settings.fastAutoRead')}
          </label>
        )}
        <label>
          <input
            type="checkbox"
            checked={!reasoning && !adaptive}
            onChange={(e) => {
              setAdaptive(false);
              setReasoning(!e.target.checked);
            }}
          />
          {t('settings.computerUseMinReasoning')}
        </label>
        <label>
          <input
            type="checkbox"
            checked={adaptive}
            onChange={(e) => {
              setAdaptive(e.target.checked);
              setReasoning(false);
            }}
          />
          {t('settings.fastAdaptive')}
        </label>
        {(speech || realtime.routes.length > 0) && <details className="mobile-section-hint">
          <summary>{t('settings.noiseProtection')}</summary>
          <p>{t('settings.noiseProtectionHint')}</p>
        </details>}
        <FastDiagnostics />
      </section>
    </MobileDialog>
  );
}
