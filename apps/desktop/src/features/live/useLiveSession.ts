import { liveModelInfo, supportsLiveText } from './duplexPreference';
import { captureVideoFrame, liveFrameSender } from './captureVideoFrame';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from '../../i18n';
import { useVoiceRecorder } from '../voice/useVoiceRecorder';
import { LiveAudioQueue } from './liveAudioQueue';
import { MeetingAudioRecorder, type RecordingProgress } from './meetingAudio';
import { LivePlayback } from './livePlayback';
import { DuplexDelegations } from './duplexDelegations';
import { captureNativeJpeg, openScreenCapture, type ScreenCapture } from '../../lib/screenCapture';
import { applyLiveEvent, liveEnded, type DuplexDelegate, type LiveScreenSender, type LiveSnapshot, type LiveTransport, type PlaybackPosition, type StartLiveRequest } from './liveTransport';

export type LiveVideoSource = 'none' | 'camera' | 'screen' | 'phone-screen' | `monitor:${string}` | `window:${string}`;
const message = (error: unknown) => error instanceof Error ? error.message : String(error);
const frameByteLimit = 190 * 1024;
const nativeFrameEdgeLimit = 1280;
const idleAudio = { enabled: false, seconds: 0, gaps: 0, captionGaps: 0, saving: false, error: null as string | null };

// Audio/transcript events and user edits have independent clocks. A newer
// transcript can still carry an older copy of the user's corrections.
function mergeSnapshot(current: LiveSnapshot | null, incoming: LiveSnapshot) {
  if (!current || current.id !== incoming.id) return current;
  const next = current.sequence > incoming.sequence ? current : incoming;
  const meeting = (current.meeting?.notes.revision ?? -1) > (incoming.meeting?.notes.revision ?? -1)
    ? current.meeting : incoming.meeting;
  return next.meeting === meeting ? next : { ...next, meeting };
}

async function captureFrame(video: HTMLVideoElement | HTMLImageElement): Promise<string | null> {
  const blob = await captureVideoFrame(video, 960, frameByteLimit, [0.65, 0.4, 0.2]);
  if (!blob) return null;
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error('Unable to encode Live frame'));
    reader.onload = () => resolve(String(reader.result).split(',')[1]);
    reader.readAsDataURL(blob);
  });
}

export function useLiveSession(
  transport: LiveTransport, onDelegate?: DuplexDelegate, prepareConversation?: (signal: AbortSignal) => Promise<string>,
  onFinish?: (conversationId: string) => void,
) {
  const { t } = useTranslation();
  // Changing the UI language must not tear down the capture effect.
  const deliveryTimeout = useRef('');
  deliveryTimeout.current = t('live.deliveryTimedOut');
  const delegateRef = useRef(onDelegate); delegateRef.current = onDelegate;
  const prepareRef = useRef(prepareConversation); prepareRef.current = prepareConversation;
  const finishRef = useRef(onFinish); finishRef.current = onFinish;
  const preparing = useRef<AbortController | null>(null);
  const delegations = useRef<DuplexDelegations | null>(null);
  const conversations = useRef(new Map<string, string>());
  const stopping = useRef(new Map<string, Promise<LiveSnapshot>>());
  const [snapshot, setSnapshot] = useState<LiveSnapshot | null>(null);
  const viewedId = useRef(snapshot?.id);
  viewedId.current = snapshot?.id;
  const [busy, setBusy] = useState(false);
  const [finalizing, setFinalizing] = useState<string>();
  const [error, setError] = useState('');
  const [preview, setPreview] = useState<MediaStream | null>(null);
  const [previewImage, setPreviewImage] = useState<string | null>(null);
  const [reconnecting, setReconnecting] = useState(false);
  const [speaking, setSpeaking] = useState(false);
  const [muted, setMuted] = useState(false);
  const muteRequested = useRef(false);
  const [playbackOverrun, setPlaybackOverrun] = useState(false);
  const playback = useRef<LivePlayback | null>(null);
  const playbackProtocol = useRef<StartLiveRequest['protocol']>(null);
  const continuousPlayback = useRef(false);
  const deferredTruncations = useRef<PlaybackPosition[]>([]);
  const eventSequence = useRef(0);
  const connected = useRef(true);
  const providerReady = useRef(true);
  const frameEpoch = useRef(0);
  const captureTransition = useRef<Promise<void>>(Promise.resolve());
  const reconnectDeadline = useRef<ReturnType<typeof setTimeout> | null>(null);
  const voice = useVoiceRecorder();
  const voiceRef = useRef(voice); voiceRef.current = voice;
  const active = useRef<string | null>(null);
  const meetingId = useRef<string | null>(null);
  // Only provider session IDs belong in active. Local capture must never
  // participate in transport heartbeats, reconnects or stop commands.
  const localId = useRef<string | null>(null);
  const [localOnly, setLocalOnly] = useState(false);
  const opening = useRef<Promise<void> | null>(null);
  const starting = useRef(false);
  const generation = useRef(0);
  // A failed hang-up keeps the session ID available for another Stop. Only
  // the generation that completed startup may send new text to that ID.
  const [inputGeneration, setInputGeneration] = useState<number | null>(null);
  const media = useRef<MediaStream | null>(null);
  const screenCapture = useRef<ScreenCapture | null>(null);
  const video = useRef<HTMLVideoElement | null>(null);
  const audioQueue = useRef<LiveAudioQueue | null>(null);
  const [audioState, setAudioState] = useState(idleAudio);
  const recording = useRef<MeetingAudioRecorder | null>(null);
  const microphoneOpening = useRef(false);
  const finishingAudio = useRef<Promise<void> | null>(null);
  const timer = useRef<ReturnType<typeof setInterval> | null>(null);
  const screenSender = useRef<LiveScreenSender | null>(null);
  const mounted = useRef(true);
  const refreshing = useRef(false);
  const closeMicrophone = useCallback((interrupted: boolean) => {
    if (finishingAudio.current) return finishingAudio.current;
    const archive = recording.current;
    const queue = audioQueue.current;
    audioQueue.current = null;
    if (!archive && (!queue || interrupted || !meetingId.current)) {
      voiceRef.current.cancelRecording();
      queue?.close();
      return;
    }
    // Cancel a pending permission prompt. Once running, let the same worklet
    // deliver its partial frame before sealing the final local chunk.
    if (microphoneOpening.current) {
      voiceRef.current.cancelRecording();
      microphoneOpening.current = false;
    }
    const sendTail = !interrupted && connected.current && providerReady.current && !muteRequested.current;
    if (!sendTail) queue?.close();
    const pending = voiceRef.current.stopRecording().then(async () => {
      const saved = archive?.finish(interrupted);
      if (queue && sendTail) {
        let timer: ReturnType<typeof setTimeout> | undefined;
        try {
          await Promise.race([queue.finish(), new Promise<void>((_, reject) => {
            timer = setTimeout(() => reject(new Error(deliveryTimeout.current)), 3_000);
          })]);
        } catch (error) { if (mounted.current) setError(message(error)); }
        finally { clearTimeout(timer); queue.close(); }
      }
      await saved;
    }).catch(async error => {
      if (mounted.current) setError(message(error));
      voiceRef.current.cancelRecording();
      await archive?.finish(true);
    }).finally(() => {
      queue?.close();
      recording.current = null;
      finishingAudio.current = null;
    });
    finishingAudio.current = pending;
    return pending;
  }, []);
  const clearCapture = useCallback((interrupted = true, finishPlayback = false) => {
    preparing.current?.abort(); preparing.current = null;
    delegations.current?.close(); delegations.current = null;
    const draining = finishPlayback && playback.current?.playing;
    if (draining) playback.current?.finish();
    else { playback.current?.close(); playback.current = null; }
    deferredTruncations.current = [];
    if (reconnectDeadline.current) clearTimeout(reconnectDeadline.current); reconnectDeadline.current = null;
    const pending = closeMicrophone(interrupted);
    if (timer.current) clearInterval(timer.current); timer.current = null;
    screenSender.current?.close();
    screenSender.current = null;
    media.current?.getTracks().forEach(track => { track.onended = null; track.stop(); }); media.current = null;
    screenCapture.current?.stop(); screenCapture.current = null;
    if (video.current) { video.current.srcObject = null; video.current = null; }
    muteRequested.current = false;
    providerReady.current = true;
    if (mounted.current) {
      setInputGeneration(null);
      setPreview(null); setPreviewImage(null); setMuted(false); if (!draining) setSpeaking(false);
    }
    return pending;
  }, [closeMicrophone]);
  const stopSession = useCallback((id: string, tail?: Promise<void>) => {
    const pending = stopping.current.get(id);
    if (pending) return pending;
    // Reserve the stop operation before the tail drains, including double taps.
    const closing = (tail ? tail.then(() => transport.stop(id)) : transport.stop(id)).then(ended => {
      const conversationId = conversations.current.get(id);
      if (conversationId && liveEnded(ended.phase)) {
        conversations.current.delete(id);
        finishRef.current?.(conversationId);
      }
      return ended;
    }).finally(() => { stopping.current.delete(id); });
    stopping.current.set(id, closing);
    return closing;
  }, [transport]);
  const finishChat = useCallback((id: string) => {
    if (conversations.current.has(id)) void stopSession(id).catch(err => {
      if (mounted.current) setError(message(err));
    });
  }, [stopSession]);
  const endedByHost = useCallback((id: string, error: string | null, fromRefresh: boolean) => {
    if (active.current !== id) return;
    const mine = ++generation.current;
    active.current = null;
    starting.current = false;
    clearCapture(true, !error);
    setFinalizing(current => current === id ? undefined : current);
    setBusy(false);
    finishChat(id);
    if (error) setError(error);
    if (meetingId.current !== id || stopping.current.has(id)) return;
    // Forwarded terminal events follow the archive commit. A polled snapshot
    // may arrive earlier, so use the host's idempotent stop barrier in that case.
    const full = fromRefresh ? stopSession(id) : transport.load(id).then(record => record.snapshot);
    void full.then(ended => {
      if (mounted.current && mine === generation.current && ended.id === id && liveEnded(ended.phase)) {
        setSnapshot(current => mergeSnapshot(current, ended));
      }
    }).catch(reason => {
      if (mounted.current && mine === generation.current && viewedId.current === id && !error) setError(message(reason));
    });
  }, [clearCapture, finishChat, stopSession, transport]);
  const stop = useCallback(async () => {
    generation.current++;
    const local = localId.current;
    const pending = clearCapture(false);
    starting.current = false;
    const id = active.current;
    if (mounted.current) {
      setBusy(false);
      if (local || (id && id === meetingId.current)) setFinalizing(local ?? id ?? undefined);
    }
    if (local) {
      await pending;
      if (localId.current === local) {
        localId.current = null;
        if (mounted.current) { setLocalOnly(false); setFinalizing(undefined); }
      }
      return;
    }
    if (id) {
      try {
        const ended = await stopSession(id, pending);
        if (active.current === id && liveEnded(ended.phase)) active.current = null;
        if (mounted.current && ended.id === id) setSnapshot(current => mergeSnapshot(current, ended));
        return ended;
      }
      catch (err) { if (mounted.current && active.current === id) setError(message(err)); }
      finally { if (mounted.current) setFinalizing(current => current === id ? undefined : current); }
    } else if (opening.current) {
      await opening.current;
    }
  }, [stopSession, clearCapture]);
  const fail = useCallback((err: unknown) => { if (mounted.current) setError(message(err)); void stop(); }, [stop]);
  const syncMicrophone = useCallback(() => {
    const id = localId.current ?? active.current;
    if (!id || finishingAudio.current) return;
    if (!localId.current) recording.current?.setSending(connected.current && providerReady.current);
    recording.current?.pause('muted', muteRequested.current);
    const sending = connected.current && providerReady.current && !muteRequested.current;
    if (sending) audioQueue.current?.resume(); else audioQueue.current?.pause();
    captureTransition.current = captureTransition.current.then(async () => {
      if ((localId.current ?? active.current) !== id || finishingAudio.current) return;
      const capture = recording.current?.available || (connected.current && providerReady.current);
      if (capture && !muteRequested.current) await voiceRef.current.resumeRecording();
      else await voiceRef.current.pauseRecording();
    }).catch(err => { if ((localId.current ?? active.current) === id) fail(err); });
  }, [fail]);
  const setMicrophoneMuted = useCallback((value: boolean) => {
    if ((!active.current && !localId.current) || finishingAudio.current) return;
    muteRequested.current = value;
    setMuted(value);
    syncMicrophone();
  }, [syncMicrophone]);
  useEffect(() => {
    if (!snapshot || snapshot.id !== active.current || liveEnded(snapshot.phase)) return;
    const ready = snapshot.phase === 'listening' || snapshot.phase === 'analyzing';
    if (providerReady.current === ready) return;
    frameEpoch.current++;
    screenSender.current?.reset();
    providerReady.current = ready;
    if (audioQueue.current) syncMicrophone();
  }, [snapshot?.id, snapshot?.phase, syncMicrophone]);
  const sendingCutoffs = useRef<string | null>(null);
  const reportPlayback = useCallback(async (id: string, positions: PlaybackPosition[]) => {
    if (!transport.truncatePlayback) return;
    deferredTruncations.current.push(...positions);
    if (sendingCutoffs.current === id) return;
    sendingCutoffs.current = id;
    try {
      // The host shares a bounded command channel with microphone frames.
      // A late or rejected cutoff must not hang up the caller.
      while (active.current === id && connected.current && deferredTruncations.current.length) {
        const position = deferredTruncations.current.shift()!;
        try { await transport.truncatePlayback(id, position); }
        catch (err) {
          if (active.current !== id) return;
          if (!connected.current && transport.isTransientError?.(err)) {
            deferredTruncations.current.unshift(position);
            return;
          }
          setError(message(err));
        }
      }
    } finally {
      if (sendingCutoffs.current === id) sendingCutoffs.current = null;
    }
  }, [transport]);
  const interruptPlayback = useCallback((id: string) => {
    const positions = playback.current?.interrupt() ?? [];
    if (playbackProtocol.current === 'openAiRealtime' || playbackProtocol.current === 'openRouterRealtime'
        || playbackProtocol.current === 'grokVoice' || continuousPlayback.current) void reportPlayback(id, positions);
  }, [reportPlayback]);
  const refresh = useCallback(async (id: string) => {
    if (refreshing.current) return;
    refreshing.current = true;
    try {
      const next = await transport.snapshot(id);
      if (active.current !== id || !mounted.current || next.id !== id) return;
      setSnapshot(current => mergeSnapshot(current, next));
      if (liveEnded(next.phase)) endedByHost(id, next.error, true);
    } catch (err) { if (active.current === id && !transport.isTransientError?.(err)) fail(err); }
    finally { refreshing.current = false; }
  }, [transport, endedByHost, fail]);
  useEffect(() => transport.connection?.(state => {
    if (connected.current !== (state === 'connected')) {
      frameEpoch.current++;
      screenSender.current?.reset();
    }
    connected.current = state === 'connected'; setReconnecting(state === 'reconnecting');
    if (localId.current) return;
    if (state === 'closed') {
      if (active.current || starting.current) fail(new Error('The remote device was disconnected. Pair again to start a new Live session.'));
      return;
    }
    if (!active.current) return;
    if (!connected.current && continuousPlayback.current) playback.current?.interrupt(false);
    else if (!connected.current || deferredTruncations.current.length) interruptPlayback(active.current);
    for (const track of media.current?.getTracks() ?? []) track.enabled = connected.current;
    if (reconnectDeadline.current) clearTimeout(reconnectDeadline.current); reconnectDeadline.current = null;
    if (connected.current) void refresh(active.current);
    else reconnectDeadline.current = setTimeout(() => { if (!connected.current && active.current) fail(new Error('Live reconnection expired. Reconnect and start capture again.')); }, 30_000);
    syncMicrophone();
  }), [transport, refresh, fail, interruptPlayback, syncMicrophone]);
  useEffect(() => {
    mounted.current = true; let disposed = false; let unlisten: (() => void) | undefined;
    void transport.subscribe(event => {
      if (active.current !== event.sessionId || event.sequence <= eventSequence.current) return;
      if (event.sequence > eventSequence.current + 1) {
        // A missing metric or caption is not evidence of a user interruption.
        // Explicit barge-in and connection changes still flush the audio.
        void refresh(event.sessionId);
      }
      eventSequence.current = event.sequence;
      if (event.type === 'outputAudio' && connected.current) {
        try {
          const cutoffs = playback.current?.play(event.itemId, event.contentIndex, event.data);
          if (cutoffs) {
            setPlaybackOverrun(true);
            void reportPlayback(event.sessionId, cutoffs.map(position => ({ ...position, playbackOverrun: true })));
          }
        }
        catch (err) { fail(err); }
      }
      if (event.type === 'playbackInterrupted') interruptPlayback(event.sessionId);
      if (event.type === 'outputAudio' || event.type === 'playbackInterrupted') return;
      setSnapshot(current => {
        if (!current) return current;
        return applyLiveEvent(current, event);
      });
      if (event.type === 'state' && liveEnded(event.phase)) endedByHost(event.sessionId, event.error, false);
    }).then(dispose => { if (disposed) dispose(); else unlisten = dispose; }).catch(err => { if (!disposed) setError(message(err)); });
    const heartbeat = setInterval(() => { if (active.current && connected.current) void refresh(active.current); }, 10_000);
    const leave = () => { void stop(); };
    window.addEventListener('pagehide', leave);
    return () => { mounted.current = false; disposed = true; unlisten?.(); clearInterval(heartbeat); window.removeEventListener('pagehide', leave); void stop(); };
  }, [transport, refresh, endedByHost, stop, fail, interruptPlayback, reportPlayback]);
  useEffect(() => {
    if (snapshot?.id === active.current && snapshot && !liveEnded(snapshot.phase)) {
      delegations.current?.reconcile(snapshot.pendingDelegations ?? [], connected.current);
    }
  }, [snapshot, reconnecting]);
  const trackRecording = useCallback((mine: number, local: boolean) => (progress: RecordingProgress) => {
    if (!mounted.current || (mine !== generation.current && !finishingAudio.current)) return;
    setAudioState({ enabled: true, seconds: progress.seconds, gaps: progress.gaps, captionGaps: progress.captionGaps,
      saving: progress.saving, error: progress.failed ? t('live.audioSaveFailed') : null });
    if (progress.failed && mine === generation.current) {
      if (local) void stop();
      else syncMicrophone();
    }
  }, [stop, syncMicrophone, t]);
  const startLocalRecording = useCallback(async (): Promise<void> => {
    if (active.current || localId.current || starting.current || opening.current || finishingAudio.current) return;
    const mine = ++generation.current;
    meetingId.current = null;
    starting.current = true;
    setBusy(true); setError(''); setSnapshot(null); setAudioState(idleAudio);
    try {
      if (!window.isSecureContext || !navigator.mediaDevices) throw new Error(t('live.allowMicrophone'));
      const id = 'local:' + crypto.randomUUID();
      localId.current = id;
      setLocalOnly(true);
      const sampleRate = 16_000;
      const archive = new MeetingAudioRecorder(transport.preferenceKey ?? 'preview',
        { id, startedAt: new Date().toISOString(), sampleRate }, performance.now(), trackRecording(mine, true));
      recording.current = archive;
      microphoneOpening.current = true;
      await voiceRef.current.startRecording({
        targetSampleRate: sampleRate,
        maxBatchFrames: sampleRate / 10,
        onPcmChunk: frame => archive.append(frame),
        onCaptureStateChange: state => archive.pause('interrupted', state === 'interrupted'),
        onCaptureIssue: () => {
          archive.pause('interrupted', true);
          if (mine === generation.current) fail(new Error(t('live.audioInterrupted')));
        },
      });
      if (mine !== generation.current) return;
      microphoneOpening.current = false;
      if (muteRequested.current) syncMicrophone();
      starting.current = false;
      setBusy(false);
    } catch (error) {
      if (mine !== generation.current) return;
      setError(error instanceof DOMException && error.name === 'NotAllowedError' ? t('live.allowMicrophone') : message(error));
      await stop();
    }
  }, [fail, stop, syncMicrophone, t, trackRecording, transport.preferenceKey]);
  const start = useCallback(async (request: StartLiveRequest, source: LiveVideoSource, clientSessionDelegation = false, keepAudio = false) => {
    if (active.current || localId.current || starting.current || opening.current) return;
    starting.current = true;
    meetingId.current = null;
    const mine = ++generation.current;
    setBusy(true); setError(''); setSnapshot(null); setPlaybackOverrun(false); setAudioState(idleAudio);
    const nativeSource = source !== 'none' && source !== 'camera' && source !== 'screen' && source !== 'phone-screen' ? source : null;
    const readNative = async () => {
      if (!nativeSource) return null;
      const jpeg = await captureNativeJpeg(nativeSource);
      if (mine !== generation.current) return null;
      const url = `data:image/jpeg;base64,${jpeg}`;
      setPreviewImage(url);
      const image = new Image();
      image.src = url;
      await image.decode();
      if (mine !== generation.current) return null;
      if (Math.max(image.naturalWidth, image.naturalHeight) <= nativeFrameEdgeLimit &&
          jpeg.length <= Math.floor(frameByteLimit / 3) * 4) return jpeg;
      return captureFrame(image);
    };
    let pendingMedia: MediaStream | null = null;
    let pendingScreen: ScreenCapture | null = null;
    let openingMicrophone = false;
    try {
      if (source === 'phone-screen') {
        if (!transport.startPhoneScreen || !request.images || request.meeting || request.microphone || request.chatTools || request.conversationId || request.voiceConversation) {
          throw new Error('Android screen sharing needs a local screen-only observation.');
        }
      } else if (!window.isSecureContext || !navigator.mediaDevices) throw new Error('Microphone and camera require a trusted HTTPS connection or localhost. Open the HTTPS pairing address to use Live.');
      // Unlock output in the Start gesture, before the provider handshake or device prompt.
      let outputReady: Promise<void> | undefined;
      if (request.voiceConversation) {
        const context = new AudioContext();
        playbackProtocol.current = request.protocol;
        continuousPlayback.current = !!(request.protocol && request.nativeModel &&
          liveModelInfo(request.protocol,request.nativeModel)?.capabilities?.continuous);
        playback.current = new LivePlayback(context, active => { if (mounted.current) setSpeaking(active); }, continuousPlayback.current, fail);
        outputReady = context.resume();
        // Surface a rejection below even if it arrives while the source picker is open.
        void outputReady.catch(() => {});
      }
      // Display capture must be requested within the original click's activation.
      if (nativeSource) {
        const jpeg = await captureNativeJpeg(nativeSource);
        if (generation.current === mine) setPreviewImage(`data:image/jpeg;base64,${jpeg}`);
      } else if (source === 'screen') {
        if (!request.images) throw new Error('Live display sharing is disabled');
        pendingScreen = await openScreenCapture();
        pendingMedia = pendingScreen.stream;
      } else if (source === 'camera') {
        pendingMedia = await navigator.mediaDevices.getUserMedia({ video: { width: { ideal: 960 }, facingMode: { ideal: 'environment' } }, audio: false });
      }
      await outputReady;
      if (generation.current !== mine) { pendingScreen?.stop(); pendingMedia?.getTracks().forEach(track => track.stop()); return; }
      screenCapture.current = pendingScreen;
      media.current = pendingMedia; setPreview(pendingMedia);
      let conversationId = request.conversationId;
      const delegate = delegateRef.current;
      if (request.voiceConversation && prepareRef.current) {
        const controller = new AbortController();
        preparing.current = controller;
        conversationId = await prepareRef.current(controller.signal);
        if (generation.current !== mine) return;
      }
      const boundChat = conversationId;
      const startBoundTask = boundChat ? transport.startBoundTask : undefined;
      const clientHandlesTasks = (clientSessionDelegation || request.chatTools === undefined) && (delegate || startBoundTask) && transport.resolveDelegation;
      const chatTools = Boolean(request.voiceConversation && (request.chatTools ?? clientHandlesTasks));
      const sessionClock = performance.now();
      const handshake = source === 'phone-screen' ? transport.startPhoneScreen!(request)
        : transport.start(conversationId ? { ...request, conversationId, chatTools } : request);
      const finalizeOpening = handshake.then(async opened => {
        if (conversationId) conversations.current.set(opened.id, conversationId);
        if (generation.current === mine) return;
        // A hang-up can race the provider handshake. Keep the session reachable for
        // another hang-up if the host has not confirmed closure. Capture stays off.
        let remaining = opened;
        try { remaining = await stopSession(opened.id); }
        catch (err) { if (mounted.current) setError(message(err)); }
        if (mounted.current && !liveEnded(remaining.phase)) {
          active.current = remaining.id;
          eventSequence.current = remaining.sequence;
          setSnapshot(remaining);
        }
      });
      opening.current = finalizeOpening.catch(() => {});
      let opened: LiveSnapshot;
      try { opened = await handshake; await finalizeOpening; }
      finally { opening.current = null; }
      if (generation.current !== mine) return;
      const dispatch: DuplexDelegate | undefined = delegate
        ? (prompt, signal, id) => (delegateRef.current ?? delegate)(prompt, signal, id)
        : boundChat && startBoundTask
          ? (prompt, signal, id) => startBoundTask(boundChat, opened.id, id, prompt, signal)
          : undefined;
      if (chatTools && clientHandlesTasks && dispatch) {
        delegations.current = new DuplexDelegations(dispatch, (id, result) => transport.resolveDelegation!(opened.id, id, result),
          err => Boolean(transport.isTransientError?.(err)), err => setError(message(err)));
      }
      meetingId.current = request.meeting && !request.voiceConversation ? opened.id : null;
      active.current = opened.id; eventSequence.current = opened.sequence; setSnapshot(opened);
      const startMicrophone = async (session: LiveSnapshot) => {
        if (finishingAudio.current) await finishingAudio.current;
        if (mine !== generation.current) return;
        const packetFrames = Math.round(session.sampleRate / 10);
        const archive = keepAudio && !request.voiceConversation
          ? new MeetingAudioRecorder(transport.preferenceKey ?? 'preview', session, sessionClock, trackRecording(mine, false)) : null;
        recording.current = archive;
        // Allow a short IPC stall to catch up in order. Remote peers have
        // their own replay window and duplex calls prioritize low latency.
        const queue = new LiveAudioQueue(packetFrames * 2, bytes => transport.audio(opened.id, bytes),
          err => { if (mine === generation.current) fail(err); }, transport.audioWindow, transport.recoverAudio,
          request.meeting && !transport.recoverAudio ? 64 : undefined);
        audioQueue.current = queue;
        archive?.pause('muted', muteRequested.current);
        archive?.setSending(connected.current && providerReady.current);
        if (!connected.current || !providerReady.current || muteRequested.current) queue.pause();
        microphoneOpening.current = openingMicrophone = true;
        await voiceRef.current.startRecording({
          targetSampleRate: session.sampleRate,
          maxBatchFrames: packetFrames,
          echoCancellation: request.voiceConversation,
          onPcmChunk: chunk => {
            archive?.append(chunk);
            const sent = queue.append(playback.current?.filterMicrophone(chunk, session.sampleRate) ?? chunk);
            return Boolean(archive) || sent;
          },
          onCaptureStateChange: state => archive?.pause('interrupted', state === 'interrupted'),
          onCaptureIssue: () => {
            archive?.pause('interrupted', true);
            if (mine === generation.current) fail(new Error(t('live.microphoneLost')));
          },
        });
        if (mine !== generation.current) return;
        microphoneOpening.current = openingMicrophone = false;
        if (!connected.current || !providerReady.current || muteRequested.current) syncMicrophone();
      };
      // The host has assigned the ID and negotiated the PCM rate. Only an
      // explicitly saved meeting can capture during the model's ready wait.
      // A paused queue drops those frames and never sends them on resume.
      const early = opened.phase === 'connecting' && request.microphone && keepAudio && !!meetingId.current;
      if (early) {
        providerReady.current = false;
        await startMicrophone(opened);
      }
      let ready = opened;
      const deadline = Date.now() + 25_000;
      while (ready.phase === 'connecting') {
        if (generation.current !== mine) return;
        if (Date.now() > deadline) throw new Error('The Live model did not become ready. Reconnect to continue.');
        await new Promise(resolve => setTimeout(resolve, 200));
        if (generation.current !== mine) return;
        ready = await transport.snapshot(opened.id);
      }
      if (generation.current !== mine) return;
      if (liveEnded(ready.phase) || ready.phase === 'stopping') throw new Error(ready.error || 'Live session ended before capture started');
      setSnapshot(current => mergeSnapshot(current, ready));
      if (request.microphone && !early) {
        await startMicrophone(ready);
      }
      if (generation.current !== mine) return;
      let sample: (() => Promise<string | null>) | undefined;
      if (nativeSource) {
        sample = readNative;
      } else if (pendingMedia) {
        const element = document.createElement('video'); element.muted = true; element.playsInline = true; element.srcObject = pendingMedia;
        video.current = element; await element.play();
        if (generation.current !== mine) return;
        for (const track of pendingMedia.getTracks()) track.onended = () => { void stop(); };
        sample = () => captureFrame(element);
      }
      if (sample) {
        const intervalMs = Math.max(1, request.intervalSeconds) * 1000;
        const input = {
          read: sample,
          send: (data: string) => transport.frame(opened.id, 'image/jpeg', data),
          epoch: () => generation.current === mine && active.current === opened.id
            && connected.current && providerReady.current ? frameEpoch.current : null,
          screen: !request.meeting && source !== 'camera',
          onError: fail,
        };
        if (source === 'screen' && request.images && !request.meeting && transport.foregroundScreenSender) {
          const track = pendingScreen?.stream.getVideoTracks()[0];
          if (!track || track.readyState !== 'live') throw new Error('Live display sharing ended');
          screenSender.current = transport.foregroundScreenSender({ ...input, intervalMs, track });
        }
        const tick = screenSender.current?.tick ?? liveFrameSender(input);
        timer.current = setInterval(tick, intervalMs);
        void tick();
      }
      if (generation.current !== mine) return;
      starting.current = false;
      if (mounted.current) { setInputGeneration(mine); setBusy(false); }
    } catch (err) {
      pendingScreen?.stop(); pendingMedia?.getTracks().forEach(track => track.stop());
      if (generation.current === mine) {
        const denied = request.voiceConversation && openingMicrophone && err instanceof DOMException && err.name === 'NotAllowedError';
        fail(denied ? t('live.allowMicrophone') : err);
      }
    }
  }, [transport, fail, stop, stopSession, syncMicrophone, t, trackRecording]);
  const acceptsText = inputGeneration === generation.current && !!transport.text && !!snapshot && supportsLiveText(snapshot)
    && snapshot.id === active.current && connected.current && !reconnecting
    && (snapshot.phase === 'listening' || snapshot.phase === 'analyzing');
  const submitText = useCallback(async (text: string) => {
    const id = active.current;
    // Stop advances the generation synchronously, before React can disable
    // the editor or the transport acknowledges the outstanding request.
    if (inputGeneration !== generation.current || !id || id !== snapshot?.id || !acceptsText || !transport.text || !connected.current || !text.trim()) {
      throw new Error(t('live.textUnavailable'));
    }
    const mine = generation.current;
    await transport.text(id, text);
    if (mine === generation.current && active.current === id) void refresh(id);
  }, [acceptsText, inputGeneration, refresh, snapshot?.id, t, transport]);
  return { snapshot, setSnapshot, busy, error, setError, preview, previewImage, start, stop, startLocalRecording,
    acceptsText, submitText,
    localOnly, finalizing: !!finalizing, reconnecting: !localOnly && reconnecting, speaking, muted, audioState, analyser: voice.analyser,
    outputAnalyser: playback.current?.analyser ?? null, setMicrophoneMuted, playbackOverrun,
    active: localOnly || busy || speaking || Boolean(snapshot && !liveEnded(snapshot.phase)) };
}
